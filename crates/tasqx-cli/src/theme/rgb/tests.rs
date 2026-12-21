//! Hex parsing.

use super::*;

use crate::theme::test_support::{contrast, hex};

#[test]
fn parse_hex_rejects_non_ascii_six_bytes() {
    // "1€45" is exactly 6 bytes but not 6 ASCII chars — must not panic.
    assert_eq!(Rgb::parse_hex("1€45"), None);
    assert_eq!(Rgb::parse_hex("#88c0d0"), Some(Rgb::new(0x88, 0xc0, 0xd0)));
}

#[test]
fn the_contrast_ratio_matches_the_wcag_reference_values() {
    assert!((contrast(hex("#000000"), hex("#ffffff")) - 21.0).abs() < 1e-9);
    assert!((contrast(hex("#777777"), hex("#ffffff")) - 4.48).abs() < 0.01);
    assert_eq!(contrast(hex("#123456"), hex("#123456")), 1.0);
}
