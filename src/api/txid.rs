//! `x-client-transaction-id` generation for the X web API.
//!
//! X signs every web API call with a short token derived from per-page
//! material: the base64 `twitter-site-verification` key and one of the
//! `loading-x-anim-N` SVG frames on the home page, plus four key-byte indices
//! baked into the lazily loaded generator chunk. Since the November 2026
//! `x-web` frontend the generator no longer lives in `ondemand.s.*.js`;
//! it is a hashed chunk under `abs.twimg.com/x-web/x-web/assets/` that is
//! dynamically imported right before the header is set. Discovery tries the
//! new layout first and falls back to the legacy one.
#![expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "animation maths works in f64 and is clamped to byte ranges before casting"
)]

use std::collections::hash_map::RandomState;
use std::hash::BuildHasher;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context as _, Result, anyhow};
use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use parking_lot::Mutex;
use regex::Regex;
use reqwest::blocking::Client;
use sha2::{Digest as _, Sha256};

const HOME_URL: &str = "https://x.com";
const X_WEB_BASE: &str = "https://abs.twimg.com/x-web/x-web/";
const LEGACY_BASE: &str = "https://abs.twimg.com/responsive-web/client-web/";
/// Seconds between the Unix epoch and X's transaction-id epoch.
const X_EPOCH_SECS: u64 = 1_682_924_400;
const KEYWORD: &str = "obfiowerehiring";
const TRAILER_BYTE: u8 = 3;
const TOTAL_ANIMATION_TIME: f64 = 4096.0;
const MATERIAL_TTL: Duration = Duration::from_hours(1);

/// Builds a regex from a literal pattern.
fn re(pattern: &str) -> Regex {
    #[expect(
        clippy::expect_used,
        reason = "patterns are compile-time literals covered by tests"
    )]
    Regex::new(pattern).expect("valid regex literal")
}

static ENTRY_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"https://abs\.twimg\.com/x-web/x-web/entry-client[\w.-]*\.js"));
static CHUNK_RE: LazyLock<Regex> = LazyLock::new(|| re(r"assets/[\w-]+\.js"));
static GENERATOR_IMPORT_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r"import\(`\./([\w-]+\.js)`\)\.then\(\w+=>\w+\.default\(\)\)"));
static LEGACY_ONDEMAND_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"['"]ondemand\.s['"]:\s*['"](\w*)['"]"#));
static INDEX_RE: LazyLock<Regex> = LazyLock::new(|| re(r"\(\w\[(\d{1,2})\],\s*16\)"));
static KEY_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"name="twitter-site-verification"\s+content="([^"]+)""#));
static FRAME_RE: LazyLock<Regex> =
    LazyLock::new(|| re(r#"(?s)<svg[^>]*id="loading-x-anim-\d+"[^>]*>(.*?)</svg>"#));
static PATH_D_RE: LazyLock<Regex> = LazyLock::new(|| re(r#"<path[^>]*\sd="([^"]+)""#));

/// Signing material extracted from one home page + generator chunk.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Material {
    key: Vec<u8>,
    animation_key: String,
}

impl Material {
    /// Derives the material from the home page HTML and the generator source.
    pub(crate) fn from_sources(home_html: &str, generator_js: &str) -> Result<Self> {
        let indices: Vec<usize> = INDEX_RE
            .captures_iter(generator_js)
            .filter_map(|c| c.get(1)?.as_str().parse().ok())
            .collect();
        let (&row_index, frame_indices) = indices
            .split_first()
            .context("no key-byte indices in generator chunk")?;
        let key_b64 = KEY_RE
            .captures(home_html)
            .and_then(|c| c.get(1))
            .context("twitter-site-verification key missing from home page")?;
        let key = STANDARD.decode(key_b64.as_str())?;
        let byte = |i: usize| -> Result<u8> {
            key.get(i)
                .copied()
                .ok_or_else(|| anyhow!("key too short for index {i}"))
        };

        let frames: Vec<&str> = FRAME_RE
            .captures_iter(home_html)
            .filter_map(|c| c.get(1).map(|m| m.as_str()))
            .collect();
        let frame = frames
            .get(usize::from(byte(5)? % 4))
            .context("loading-x-anim frame missing")?;
        let rows = frame_rows(frame)?;
        let row = rows
            .get(usize::from(byte(row_index)? % 16))
            .context("animation row index out of range")?;

        let mut frame_time = 1.0;
        for &i in frame_indices {
            frame_time *= f64::from(byte(i)? % 16);
        }
        let frame_time = js_round(frame_time / 10.0) * 10.0;
        let animation_key = animate(row, frame_time / TOTAL_ANIMATION_TIME)?;
        Ok(Self { key, animation_key })
    }

    /// Signs `method` + `path` at `unix_secs` with the obfuscation byte `random`.
    pub(crate) fn transaction_id(
        &self,
        method: &str,
        path: &str,
        unix_secs: u64,
        random: u8,
    ) -> String {
        let time = u32::try_from(unix_secs.saturating_sub(X_EPOCH_SECS)).unwrap_or(u32::MAX);
        let digest = Sha256::digest(
            format!("{method}!{path}!{time}{KEYWORD}{}", self.animation_key).as_bytes(),
        );
        let mut out = Vec::with_capacity(self.key.len() + 22);
        out.push(random);
        out.extend(
            self.key
                .iter()
                .chain(&time.to_le_bytes())
                .chain(&digest[..16])
                .chain(&[TRAILER_BYTE])
                .map(|b| b ^ random),
        );
        STANDARD_NO_PAD.encode(out)
    }
}

/// Parses the second `<path d>` of a frame into rows of integers split on `C`.
fn frame_rows(frame_svg: &str) -> Result<Vec<Vec<i32>>> {
    let d = PATH_D_RE
        .captures_iter(frame_svg)
        .nth(1)
        .and_then(|c| c.get(1))
        .context("animation frame has no data path")?
        .as_str();
    let body = d.get(9..).context("animation path too short")?;
    Ok(body
        .split('C')
        .map(|seg| {
            seg.split(|c: char| !c.is_ascii_digit() && c != '-')
                .filter_map(|n| n.parse().ok())
                .collect()
        })
        .collect())
}

/// Scales a byte `value` from 0..=255 into `min..=max`.
fn solve(value: f64, min: f64, max: f64, floor: bool) -> f64 {
    let scaled = value * (max - min) / 255.0 + min;
    if floor {
        scaled.floor()
    } else {
        (scaled * 100.0).round() / 100.0
    }
}

/// Rounds half towards positive infinity, like JavaScript's `Math.round`.
fn js_round(x: f64) -> f64 {
    (x + 0.5).floor()
}

/// Evaluates the CSS-style cubic bezier `curves` (x1, y1, x2, y2) at `time`.
fn cubic_value(c: [f64; 4], time: f64) -> f64 {
    let calc = |a: f64, b: f64, m: f64| {
        3.0 * a * (1.0 - m) * (1.0 - m) * m + 3.0 * b * (1.0 - m) * m * m + m * m * m
    };
    if time <= 0.0 {
        let gradient = if c[0] > 0.0 {
            c[1] / c[0]
        } else if c[1] == 0.0 && c[2] > 0.0 {
            c[3] / c[2]
        } else {
            0.0
        };
        return gradient * time;
    }
    if time >= 1.0 {
        let gradient = if c[2] < 1.0 {
            (c[3] - 1.0) / (c[2] - 1.0)
        } else if (c[2] - 1.0).abs() < f64::EPSILON && c[0] < 1.0 {
            (c[1] - 1.0) / (c[0] - 1.0)
        } else {
            0.0
        };
        return 1.0 + gradient * (time - 1.0);
    }
    let (mut lo, mut hi, mut mid) = (0.0, 1.0, 0.0);
    while lo < hi {
        mid = f64::midpoint(lo, hi);
        let x = calc(c[0], c[2], mid);
        if (time - x).abs() < 0.000_01 {
            break;
        }
        if x < time { lo = mid } else { hi = mid }
    }
    calc(c[1], c[3], mid)
}

/// Formats a non-negative float in base 16 the way the web client does.
fn float_to_hex(x: f64) -> String {
    let digit = |v: u32| char::from_digit(v, 16).map_or('0', |c| c.to_ascii_uppercase());
    let mut whole = x.floor() as u64;
    let mut fraction = x - x.floor();
    let mut out = String::new();
    if whole == 0 {
        out.push('0');
    }
    while whole > 0 {
        out.insert(0, digit((whole % 16) as u32));
        whole /= 16;
    }
    if fraction > 0.0 {
        out.push('.');
        while fraction > 0.0 && out.len() <= 20 {
            fraction *= 16.0;
            let d = fraction.floor();
            fraction -= d;
            out.push(digit(d as u32));
        }
    }
    out
}

/// Samples the animation row at `time` and serialises colour + rotation matrix.
fn animate(row: &[i32], time: f64) -> Result<String> {
    if row.len() < 11 {
        return Err(anyhow!("animation row has {} values, need 11", row.len()));
    }
    let v: Vec<f64> = row.iter().map(|&n| f64::from(n)).collect();
    let curves = [
        solve(v[7], 0.0, 1.0, false),
        solve(v[8], -1.0, 1.0, false),
        solve(v[9], 0.0, 1.0, false),
        solve(v[10], -1.0, 1.0, false),
    ];
    let t = cubic_value(curves, time);
    let mut parts: Vec<String> = (0..3)
        .map(|i| {
            let c = (v[i] * (1.0 - t) + v[i + 3] * t).clamp(0.0, 255.0);
            format!("{:x}", c.round() as u32)
        })
        .collect();
    let radians = (solve(v[6], 60.0, 360.0, true) * t).to_radians();
    for m in [radians.cos(), -radians.sin(), radians.sin(), radians.cos()] {
        let hex = float_to_hex(((m * 100.0).round() / 100.0).abs()).to_lowercase();
        parts.push(if hex.starts_with('.') {
            format!("0{hex}")
        } else {
            hex
        });
    }
    parts.extend(["0".to_owned(), "0".to_owned()]);
    Ok(parts.concat().replace(['.', '-'], ""))
}

/// Locates the generator chunk URL starting from the home page HTML.
fn generator_url(client: &Client, home_html: &str) -> Result<String> {
    if let Some(entry) = ENTRY_RE.find(home_html) {
        let entry_js = fetch(client, entry.as_str())?;
        for chunk in CHUNK_RE.find_iter(&entry_js) {
            let source = fetch(client, &format!("{X_WEB_BASE}{}", chunk.as_str()))?;
            let Some(at) = source.find("x-client-transaction-id") else {
                continue;
            };
            let window = &source[source.floor_char_boundary(at.saturating_sub(3000))..at];
            if let Some(name) = GENERATOR_IMPORT_RE
                .captures_iter(window)
                .last()
                .and_then(|c| c.get(1))
            {
                return Ok(format!("{X_WEB_BASE}assets/{}", name.as_str()));
            }
        }
    }
    LEGACY_ONDEMAND_RE
        .captures(home_html)
        .and_then(|c| c.get(1))
        .map(|hash| format!("{LEGACY_BASE}ondemand.s.{}a.js", hash.as_str()))
        .context("could not locate the transaction-id generator chunk")
}

fn fetch(client: &Client, url: &str) -> Result<String> {
    let resp = client.get(url).send()?.error_for_status()?;
    Ok(resp.text()?)
}

/// Fetches fresh material from x.com.
fn load_material(client: &Client) -> Result<Material> {
    let home = fetch(client, HOME_URL)?;
    let generator = fetch(client, &generator_url(client, &home)?)?;
    Material::from_sources(&home, &generator)
}

/// Cached transaction-id generator shared by all API calls.
pub(crate) struct TransactionIds {
    client: Client,
    material: Mutex<Option<(Instant, Arc<Material>)>>,
}

impl TransactionIds {
    /// Creates a generator that fetches material with `user_agent`.
    pub(crate) fn new(user_agent: &str) -> Result<Self> {
        Ok(Self {
            client: Client::builder().user_agent(user_agent).build()?,
            material: Mutex::new(None),
        })
    }

    /// Drops cached material, forcing a refetch on the next call.
    pub(crate) fn invalidate(&self) {
        *self.material.lock() = None;
    }

    /// Returns a transaction id for `method` `path`, refreshing material hourly.
    pub(crate) fn generate(&self, method: &str, path: &str) -> Result<String> {
        let material = self.current()?;
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
        let random = RandomState::new().hash_one((now, path)).to_le_bytes()[0];
        Ok(material.transaction_id(method, path, now, random))
    }

    fn current(&self) -> Result<Arc<Material>> {
        let mut slot = self.material.lock();
        if let Some((at, m)) = slot.as_ref()
            && at.elapsed() < MATERIAL_TTL
        {
            return Ok(Arc::clone(m));
        }
        let fresh = Arc::new(
            load_material(&self.client).context("unable to refresh X transaction material")?,
        );
        log::debug!("refreshed transaction material");
        *slot = Some((Instant::now(), Arc::clone(&fresh)));
        Ok(fresh)
    }
}

#[cfg(test)]
mod tests;
