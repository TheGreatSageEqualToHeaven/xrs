//! Theme contract guard rails, checked without a window.
//!
//! "Toggling to light restyles everything" only holds if every surface reads
//! its colours from `theme::pal`. These tests fail when UI code names a colour
//! literal instead of a Pal role, and pin the light and dark palettes to the
//! values in x-web's stylesheet (x-web measurements).
#![expect(
    dead_code,
    reason = "the included palette module is only partly used here"
)]

use std::path::{Path, PathBuf};

use gpui::Rgba;

#[path = "../src/dev_aid.rs"]
mod dev_aid;

#[path = "../src/ui/theme.rs"]
mod theme;

/// Files allowed to name raw colours: the palette itself and the token layer
/// that holds the colours no theme changes (media viewer chrome, scrims).
const THEME_FILES: [&str; 2] = ["theme.rs", "tokens.rs"];

/// Every .rs file under src.
fn source_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            source_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Whether a line builds a colour from a literal: an rgb, rgba or hsla call,
/// or a 0xRRGGBB[AA] value.
fn names_a_colour(line: &str) -> bool {
    let lowered = line.to_ascii_lowercase();
    if lowered.contains("rgb(") || lowered.contains("rgba(") || lowered.contains("hsla(") {
        return true;
    }
    lowered.match_indices("0x").any(|(ix, _)| {
        lowered
            .get(ix + 2..)
            .unwrap_or_default()
            .chars()
            .take_while(|ch| ch.is_ascii_hexdigit() || *ch == '_')
            .filter(|ch| *ch != '_')
            .count()
            >= 6
    })
}

#[test]
fn ui_code_takes_colours_from_pal_only() {
    // Only the UI layers are scanned: api, auth and data never draw, and the
    // Win32 layer legitimately names flag constants like CREATE_NO_WINDOW.
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    for layer in ["ui", "shell"] {
        source_files(&src.join(layer), &mut files);
    }
    assert!(
        !files.is_empty(),
        "found no UI sources under {}",
        src.display()
    );
    let mut offenders = Vec::new();
    for path in &files {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        if THEME_FILES.contains(&name.as_str()) {
            continue;
        }
        let source = std::fs::read_to_string(path).unwrap_or_default();
        for (ix, line) in source.lines().enumerate() {
            let trimmed = line.trim_start();
            // Comments may cite the stylesheet's hex values; only code counts.
            if trimmed.starts_with("//") || !names_a_colour(line) {
                continue;
            }
            offenders.push(format!("{}:{}: {}", path.display(), ix + 1, trimmed));
        }
    }
    assert!(
        offenders.is_empty(),
        "colours must come from Pal or ui::tokens, found literals:\n{}",
        offenders.join("\n")
    );
}

/// Assert a palette colour equals the given 0xRRGGBBAA value up to 8-bit
/// rounding.
fn assert_rgba(actual: Rgba, expected: u32, role: &str) {
    let channels = [
        ((expected >> 24) & 0xff) as f32 / 255.0,
        ((expected >> 16) & 0xff) as f32 / 255.0,
        ((expected >> 8) & 0xff) as f32 / 255.0,
        (expected & 0xff) as f32 / 255.0,
    ];
    let actuals = [actual.r, actual.g, actual.b, actual.a];
    for (got, want) in actuals.iter().zip(channels) {
        assert!(
            (got - want).abs() < 0.005,
            "{role}: channel {got} differs from 0x{expected:08x}"
        );
    }
}

#[test]
fn light_palette_matches_the_served_x_web_dom() {
    // The logged-in page x.com serves this account renders the legacy light
    // palette: /dom/home.html sets color: rgb(15, 20, 25) on the body and on
    // every primary text node, rgb(83, 100, 113) on 99 secondary nodes
    // (handles, timestamps, glyphs), rgb(207, 217, 222) on its bordered
    // controls and #EFF3F4 on its hairlines. The screenshots agree, so those
    // values win over the newer stylesheet table in x-web measurements
    let pal = theme::Pal::light();
    assert_rgba(pal.bg, 0xffff_ffff, "light bg");
    // Surfaces come from the same ramp: gray0 #F7F9F9 for raised cards, gray50
    // #EFF3F4 for nested surfaces and filled fields.
    assert_rgba(pal.bg_secondary, 0xf7f9_f9ff, "light bg_secondary");
    assert_rgba(pal.bg_tertiary, 0xeff3_f4ff, "light bg_tertiary");
    assert_rgba(pal.input, 0xeff3_f4ff, "light input");
    assert_rgba(pal.fg, 0x0f14_19ff, "light fg");
    assert_rgba(pal.fg_secondary, 0x5364_71ff, "light fg_secondary");
    assert_rgba(pal.fg_tertiary, 0xb9ca_d3ff, "light fg_tertiary");
    // Placeholders are not the secondary gray: the inline sheet x.com serves
    // paints every placeholder rgb(117, 117, 117), and the Explore and
    // discovery pills render exactly that (explore.png, home.png).
    assert_rgba(pal.placeholder, 0x7575_75ff, "light placeholder");
    assert_rgba(pal.border, 0xcfd9_deff, "light border");
    assert_rgba(pal.divider, 0xeff3_f4ff, "light divider");
    // The live client tints a rail row, a tab and a button at 10% of the
    // foreground (pointer-event probe, 1280): rgba(15, 20, 25, 0.1).
    assert_rgba(pal.hover, 0x0f14_191a, "light hover");
    // A post row gets a lighter 3% wash, rgba(0, 0, 0, 0.03), and 7% while
    // held (a live pointer on the Top and Lists rows reads 0.03 and 0.07).
    assert_rgba(pal.row_hover, 0x0000_0008, "light row_hover");
    assert_rgba(pal.row_pressed, 0x0000_0012, "light row_pressed");
    // The inverted Follow pill is black, hovering to rgb(39, 44, 48).
    assert_rgba(pal.inverted, 0x0f14_19ff, "light inverted");
    assert_rgba(pal.inverted_hover, 0x272c_30ff, "light inverted_hover");
    // Held, the same pill takes the next step of x-web's 90/80 progression,
    // rgb(63, 67, 71) over white.
    assert_rgba(pal.inverted_pressed, 0x3f43_47ff, "light inverted_pressed");
    assert_rgba(pal.accent, 0x1d9b_f0ff, "light accent");
    assert_rgba(pal.accent_hover, 0x0083_ebff, "light accent_hover");
    // A profile without a banner paints the ramp's gray200 band; x.com serves
    // it inline as rgb(207, 217, 222) on a banner-less profile.
    assert_rgba(pal.default_banner, 0xcfd9_deff, "light default_banner");
    // The community identity block's tint: the served light sheet's
    // .r-x572qd{background-color:rgba(247,249,249,1.00)}.
    assert_rgba(pal.identity_tint, 0xf7f9_f9ff, "light identity_tint");
    // The modal mask rule the edit-profile page serves in light:
    // .r-11f8fnl{background-color:rgba(180,180,182,0.50)}.
    assert_rgba(pal.modal_scrim, 0xb4b4_b680, "light modal_scrim");
}

#[test]
fn dark_palette_matches_the_served_x_web_bundle() {
    // x.com's main bundle (main.b886f4ed06b9dde1a.js) ships a dark grey ramp
    // next to the light one: gray1100 #E7E9EA (text), gray700 #71767B
    // (secondary), gray200 #333639 (borders), gray50 #202327 (filled fields),
    // gray0 #16181C (raised cards). The page itself stays --x-black, which the
    // served CSS confirms for data-theme=dark. Hairlines are the classic
    // #2F3336, which the r26 Explore capture renders (a tab strip line and a
    // module divider both read rgb(47, 51, 54)).
    let pal = theme::Pal::dark();
    assert_rgba(pal.bg, 0x0000_00ff, "dark bg");
    assert_rgba(pal.bg_secondary, 0x1618_1cff, "dark bg_secondary");
    assert_rgba(pal.bg_tertiary, 0x2023_27ff, "dark bg_tertiary");
    assert_rgba(pal.input, 0x2023_27ff, "dark input");
    assert_rgba(pal.fg, 0xe7e9_eaff, "dark fg");
    assert_rgba(pal.fg_secondary, 0x7176_7bff, "dark fg_secondary");
    assert_rgba(pal.fg_tertiary, 0x3e41_44ff, "dark fg_tertiary");
    // Lights-out has no placeholder rule of its own: its fields keep the
    // secondary gray their filled pills draw.
    assert_rgba(pal.placeholder, 0x7176_7bff, "dark placeholder");
    assert_rgba(pal.border, 0x3336_39ff, "dark border");
    assert_rgba(pal.divider, 0x2f33_36ff, "dark divider");
    // The same wash in lights-out is the foreground at 10%: a real pointer
    // over the search tabs measures rgba(231, 233, 234, 0.1) (r65 CDP probe),
    // i.e. --x-fg-alpha-10, not --x-white-10.
    assert_rgba(pal.hover, 0xe7e9_ea1a, "dark hover");
    assert_rgba(pal.row_hover, 0xffff_ff08, "dark row_hover");
    assert_rgba(pal.row_pressed, 0xffff_ff12, "dark row_pressed");
    // The legacy inverted pill keeps x-web's #eff3f4 in lights-out and
    // hovers to rgb(215, 219, 220) (r66 pointer probe on the Follow pill).
    assert_rgba(pal.inverted, 0xeff3_f4ff, "dark inverted");
    assert_rgba(pal.inverted_hover, 0xd7db_dcff, "dark inverted_hover");
    assert_rgba(pal.accent, 0x1d9b_f0ff, "dark accent");
    assert_rgba(pal.accent_hover, 0x43b3_f6ff, "dark accent_hover");
    assert_rgba(pal.default_banner, 0x3336_39ff, "dark default_banner");
    // The same raised-surface role in lights-out is the ramp's gray0.
    assert_rgba(pal.identity_tint, 0x1618_1cff, "dark identity_tint");
    // The served dark theme's maskColor is gray700 at 40% (#53647166).
    assert_rgba(pal.modal_scrim, 0x5364_7166, "dark modal_scrim");
}

#[test]
fn dim_palette_matches_the_classic_dim_ramp() {
    // The web client serves only light and lights-out, so Dim comes from the
    // classic Dim ramp its own sheets still carry: #15202B page, #1E2732
    // cards, #38444D hairlines, #F7F9F9 text, #8B98A5 secondary.
    let pal = theme::Pal::dim();
    assert_rgba(pal.bg, 0x1520_2bff, "dim bg");
    assert_rgba(pal.bg_secondary, 0x1e27_32ff, "dim bg_secondary");
    assert_rgba(pal.fg, 0xf7f9_f9ff, "dim fg");
    assert_rgba(pal.fg_secondary, 0x8b98_a5ff, "dim fg_secondary");
    assert_rgba(pal.placeholder, 0x8b98_a5ff, "dim placeholder");
    assert_rgba(pal.border, 0x3844_4dff, "dim border");
    // Dim's foreground is #f7f9f9, so its 10% wash is that tint (x-web's
    // --x-fg-alpha-10).
    assert_rgba(pal.hover, 0xf7f9_f91a, "dim hover");
    assert_rgba(pal.row_hover, 0xffff_ff08, "dim row_hover");
    assert_rgba(pal.row_pressed, 0xffff_ff12, "dim row_pressed");
    assert_rgba(pal.inverted, 0xeff3_f4ff, "dim inverted");
    assert_rgba(pal.inverted_hover, 0xd7db_dcff, "dim inverted_hover");
    assert_rgba(pal.accent, 0x1d9b_f0ff, "dim accent");
    assert_rgba(pal.default_banner, 0x3844_4dff, "dim default_banner");
    assert_rgba(pal.identity_tint, 0x1e27_32ff, "dim identity_tint");
    // Dim shares the dark theme's maskColor in the served bundle.
    assert_rgba(pal.modal_scrim, 0x5364_7166, "dim modal_scrim");
}
#[test]
fn the_two_themes_restyle_every_surface_role() {
    let (light, dark) = (theme::Pal::light(), theme::Pal::dark());
    let dim = theme::Pal::dim();
    // The dim palette only has to differ from both others where a surface role
    // matters; its hover wash matches lights-out, as x-web's two dark themes
    // share one.
    for (role, value, other) in [
        ("bg", dim.bg, dark.bg),
        ("bg_secondary", dim.bg_secondary, dark.bg_secondary),
        ("fg", dim.fg, dark.fg),
        ("fg_secondary", dim.fg_secondary, dark.fg_secondary),
        ("border", dim.border, dark.border),
    ] {
        assert!(
            value != other,
            "dim {role} must differ from lights-out so switching restyles it"
        );
    }
    let surfaces = [
        ("bg", light.bg, dark.bg),
        ("bg_secondary", light.bg_secondary, dark.bg_secondary),
        ("bg_tertiary", light.bg_tertiary, dark.bg_tertiary),
        ("input", light.input, dark.input),
        ("fg", light.fg, dark.fg),
        ("fg_secondary", light.fg_secondary, dark.fg_secondary),
        ("fg_tertiary", light.fg_tertiary, dark.fg_tertiary),
        ("placeholder", light.placeholder, dark.placeholder),
        ("border", light.border, dark.border),
        ("divider", light.divider, dark.divider),
        ("hover", light.hover, dark.hover),
        ("row_hover", light.row_hover, dark.row_hover),
        ("accent_hover", light.accent_hover, dark.accent_hover),
        ("default_banner", light.default_banner, dark.default_banner),
        ("identity_tint", light.identity_tint, dark.identity_tint),
        ("modal_scrim", light.modal_scrim, dark.modal_scrim),
    ];
    for (role, light_value, dark_value) in surfaces {
        assert!(
            light_value != dark_value,
            "{role} is identical in both themes, so toggling would not restyle it"
        );
    }
}

#[test]
fn brand_and_semantic_colours_are_shared_by_both_themes() {
    let (light, dark) = (theme::Pal::light(), theme::Pal::dark());
    let shared = [
        ("accent", light.accent, dark.accent),
        ("like", light.like, dark.like),
        ("repost", light.repost, dark.repost),
        ("destructive", light.destructive, dark.destructive),
    ];
    for (role, light_value, dark_value) in shared {
        assert!(
            light_value == dark_value,
            "{role} must keep the same ramp anchor in both themes"
        );
    }
}
