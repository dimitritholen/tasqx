use super::*;

#[test]
fn the_wordmark_takes_both_its_colours_from_the_theme() {
    let svg = lockup();
    assert!(svg.contains("var(--logo-loop)") && svg.contains("var(--logo-ink)"));
    assert!(
        !svg.contains("=\"#"),
        "a fixed colour is left: {}",
        &svg[..200]
    );
    assert!(!svg.contains("<title>"));
}

#[test]
fn the_icon_is_a_data_address_that_fits_an_attribute() {
    assert!(FAVICON.starts_with("data:image/svg+xml,%3Csvg "));
    assert!(!FAVICON.contains(['"', '#', '<', '>']));
}
