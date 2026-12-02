//! Offline known-answer tests for the transaction-id port.
//! Expected values were produced by an independent JavaScript implementation.
use super::{Material, cubic_value, float_to_hex, js_round};

const FRAME_D: &str = "M 10,30 C 170,232 212,157 97,117 h 56 s 229,88 208,40 C 139,199 57,197 190,167 h 154 s 1,195 32,27 C 174,233 22,220 175,24 h 4 s 161,155 81,70 C 76,130 100,100 43,192 h 10 s 78,213 255,106 C 56,2 92,151 198,240 h 206 s 163,67 229,34";
const KEY_B64: &str = "AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8gISIjJCUmJygpKissLS4v";
const GENERATOR: &str = "x=(a[35],16),y=(b[12], 16);z=(c[46],16)+(d[40],16)";

fn home_html() -> String {
    let frame = |n: usize| {
        format!(
            r#"<svg viewBox="0 0 24 24" id="loading-x-anim-{n}"><g><path d="M1 1"></path><path d="{FRAME_D}" fill="none"></path></g></svg>"#
        )
    };
    format!(
        r#"<html><head><meta name="twitter-site-verification" content="{KEY_B64}"/><style id="loading-x-anim-css"></style></head><body><div id="loading-x-anim-svgs">{}</div></body></html>"#,
        (0..4).map(frame).collect::<String>()
    )
}

#[test]
fn material_matches_reference_implementation() {
    let material = Material::from_sources(&home_html(), GENERATOR).unwrap();
    assert_eq!(
        material.animation_key,
        "53697e0f0a3d70a3d70a0599999999999980599999999999980f0a3d70a3d70a00"
    );
    assert_eq!(
        material.transaction_id(
            "GET",
            "/i/api/graphql/abc/HomeTimeline",
            1_764_400_000,
            0x5a
        ),
        "WlpbWFleX1xdUlNQUVZXVFVKS0hJTk9MTUJDQEFGR0RFent4eX5/fH1yc3Bxdnd0dUpigV67+gyAy1NPRH68rRJ3Lhc8WQ"
    );
}

#[test]
fn missing_pieces_are_errors() {
    assert!(Material::from_sources("<html></html>", GENERATOR).is_err());
    assert!(Material::from_sources(&home_html(), "no indices here").is_err());
}

#[test]
fn helpers_match_javascript() {
    assert_eq!(float_to_hex(0.0), "0");
    assert_eq!(float_to_hex(10.0), "A");
    assert_eq!(float_to_hex(0.5), "0.8");
    assert!((js_round(134.4) - 134.0).abs() < f64::EPSILON);
    assert!((js_round(-0.5) - 0.0).abs() < f64::EPSILON);
    assert!((cubic_value([0.0, 0.0, 1.0, 1.0], 0.5) - 0.5).abs() < 0.001);
}
