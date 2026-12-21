use super::finish;

#[test]
fn a_reference_goes_from_the_text_and_stays_in_a_terminal() {
    let html = "<p>held (D236).</p><pre><code>D12 stays</code></pre><p>now (D6)</p>";
    assert_eq!(
        finish(html),
        "<p>held.</p><pre><code>D12 stays</code></pre><p>now</p>"
    );
}

/// A name on one line is easier to read; a path that cannot break makes a phone
/// scroll sideways.
#[test]
fn only_long_code_may_wrap() {
    let long = "~/Library/Application Support/tasks.db";
    let html = format!("<code>tasqx add</code> <code>{long}</code>");
    let want = format!("<code>tasqx add</code> <code class=\"long\">{long}</code>");
    assert_eq!(finish(&html), want);
}

#[test]
fn a_link_keeps_its_address() {
    let html = "<a href=\"#D12\">x</a>";
    assert_eq!(finish(html), html);
}
