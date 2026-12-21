use super::*;

/// Reverse video swaps the two colours, a default included, and its off
/// swaps them back: the dashboard's bars are drawn with it.
#[test]
fn reverse_video_swaps_ink_and_ground() {
    let html = render("\x1b[7;38;2;1;2;3mA\x1b[48;2;4;5;6mB\x1b[27mC");
    assert!(
        html.contains("color:var(--term);background:#010203\">A<"),
        "{html}"
    );
    assert!(
        html.contains("color:#040506;background:#010203\">B<"),
        "{html}"
    );
    assert!(
        html.contains("color:#010203;background:#040506\">C<"),
        "{html}"
    );
}

#[test]
fn plain_text_is_escaped_and_carries_no_span() {
    assert_eq!(
        render("a <b> & 'c'"),
        "a &lt;b&gt; &amp; &#39;c&#39;",
        "text with no SGR is text, and markup in it is inert"
    );
}

/// The second defect the `freeze` path had: SGR 1 drawn at normal weight,
/// so a write echo lost the emphasis that says "this is what changed" and
/// `NO_COLOR` output lost its only emphasis.
#[test]
fn bold_is_emitted_as_a_weight() {
    assert_eq!(
        render("\x1b[1madded\x1b[0m"),
        "<span class=\"b\">added</span>"
    );
}

#[test]
fn dim_italic_and_underline_each_render_and_each_turn_off() {
    assert_eq!(
        render("\x1b[2mfaint\x1b[22mplain"),
        "<span class=\"dim\">faint</span>plain"
    );
    assert_eq!(render("\x1b[3mi\x1b[23mn"), "<span class=\"i\">i</span>n");
    assert_eq!(render("\x1b[4mu\x1b[24mn"), "<span class=\"u\">u</span>n");
    // 22 is "normal intensity": one code, both attributes.
    assert_eq!(render("\x1b[1;2mboth\x1b[22mneither"), {
        let open = "<span class=\"b dim\">both</span>";
        format!("{open}neither")
    });
}

#[test]
fn the_sixteen_basic_colours_come_from_the_nord_palette() {
    assert_eq!(
        render("\x1b[31mred\x1b[0m"),
        "<span style=\"color:#bf616a\">red</span>"
    );
    assert_eq!(
        render("\x1b[90mgrey\x1b[0m"),
        "<span style=\"color:#4c566a\">grey</span>"
    );
    assert_eq!(
        render("\x1b[42mon\x1b[0m"),
        "<span style=\"background:#a3be8c\">on</span>"
    );
    assert_eq!(
        render("\x1b[106mbright\x1b[0m"),
        "<span style=\"background:#8fbcbb\">bright</span>"
    );
}

#[test]
fn indexed_256_colour_covers_the_cube_and_the_grey_ramp() {
    // 196 = cube (5,0,0) = #ff0000.
    assert_eq!(
        render("\x1b[38;5;196mx\x1b[0m"),
        "<span style=\"color:#ff0000\">x</span>"
    );
    // 236 = grey 8 + 4*10 = 48 = #303030.
    assert_eq!(
        render("\x1b[48;5;236mx\x1b[0m"),
        "<span style=\"background:#303030\">x</span>"
    );
    // Below 16 an indexed colour is the basic palette, not a second table.
    assert_eq!(
        render("\x1b[38;5;4mx\x1b[0m"),
        "<span style=\"color:#81a1c1\">x</span>"
    );
}

#[test]
fn truecolor_is_carried_through_in_both_fg_and_bg() {
    assert_eq!(
        render("\x1b[38;2;136;192;208maccent\x1b[0m"),
        "<span style=\"color:#88c0d0\">accent</span>"
    );
    assert_eq!(
        render("\x1b[48;2;46;52;64;38;2;216;222;233mrow\x1b[0m"),
        "<span style=\"color:#d8dee9;background:#2e3440\">row</span>"
    );
}

/// The defect that made a `freeze` picture lie: `\x1b[39m` means "back to
/// the terminal's own foreground", and a renderer that ignores it paints
/// the rest of the line in the colour that happened to come before.
#[test]
fn thirty_nine_really_restores_the_default_foreground() {
    assert_eq!(
        render("\x1b[38;2;163;190;140mgreen\x1b[39mplain"),
        "<span style=\"color:#a3be8c\">green</span>plain",
        "the text after SGR 39 must carry no colour at all, so the page's \
         --tfg shows through"
    );
    assert_eq!(
        render("\x1b[41;1mhot\x1b[49mjust bold"),
        "<span class=\"b\" style=\"background:#bf616a\">hot</span>\
         <span class=\"b\">just bold</span>",
        "49 clears the background and leaves every other attribute standing"
    );
}

#[test]
fn a_reset_clears_everything_and_a_bare_m_is_a_reset() {
    assert_eq!(
        render("\x1b[1;4;38;5;196mloud\x1b[0mquiet"),
        "<span class=\"b u\" style=\"color:#ff0000\">loud</span>quiet"
    );
    assert_eq!(render("\x1b[2mfaint\x1b[mplain"), {
        format!("{}plain", "<span class=\"dim\">faint</span>")
    });
    // The compound form tmux's capture emits when it re-states a cell.
    assert_eq!(
        render("\x1b[1mb\x1b[0;2mf"),
        "<span class=\"b\">b</span><span class=\"dim\">f</span>"
    );
}

/// A field a terminal would ignore must not behave like `\x1b[0m`.
///
/// The colon sub-parameter form is real and common — `4:3` is a curly
/// underline, `58:2:…` an underline colour — and parsing it as "unreadable,
/// therefore zero" reset the run: one sequence tmux can hand over stripped
/// the colour and the weight off everything after it.
#[test]
fn an_unreadable_field_is_skipped_while_an_empty_one_is_a_reset() {
    assert_eq!(
        render("\x1b[1;31mred\x1b[4:3mstill red\x1b[32mgreen"),
        "<span class=\"b\" style=\"color:#bf616a\">redstill red</span>\
         <span class=\"b\" style=\"color:#a3be8c\">green</span>",
        "an unsupported underline style must leave bold red standing, and a \
         supported colour after it must still apply"
    );
    assert_eq!(
        render("\x1b[2mfaint\x1b[58:2::1:2:3mstill faint"),
        "<span class=\"dim\">faintstill faint</span>"
    );
    // An omitted field is a zero, which is what makes `\x1b[;m` a reset.
    assert_eq!(render("\x1b[1mb\x1b[;mplain"), {
        format!("{}plain", "<span class=\"b\">b</span>")
    });
    // A field that reads as a number this renderer does not model is still
    // ignored the way it always was — `53` (overline) changes nothing.
    assert_eq!(render("\x1b[1;53mbold"), "<span class=\"b\">bold</span>");
}

#[test]
fn every_other_sequence_is_dropped_rather_than_printed() {
    // Cursor addressing, erase, scroll region, cursor hide/show: what a
    // full-screen app emits to paint the screen the capture already holds.
    assert_eq!(render("\x1b[2J\x1b[H\x1b[?25lhi\x1b[K\x1b[?25h"), "hi");
    // An OSC title, terminated both ways.
    assert_eq!(render("\x1b]0;tasqx\x07hi"), "hi");
    assert_eq!(render("\x1b]0;tasqx\x1b\\hi"), "hi");
    // A charset selector eats its second byte rather than printing it.
    assert_eq!(render("\x1b(Bhi"), "hi");
    // Truncated input cannot panic or loop.
    assert_eq!(render("hi\x1b"), "hi");
    assert_eq!(render("hi\x1b["), "hi");
    assert_eq!(render("\x1b[38;2;1mx"), "x");
}

#[test]
fn adjacent_runs_with_one_style_become_one_span() {
    // The renderer re-states the same colour between cells; the page should
    // not carry a span per cell.
    let html = render("\x1b[31ma\x1b[31mb\x1b[31mc");
    assert_eq!(html, "<span style=\"color:#bf616a\">abc</span>");
    assert_eq!(html.matches("<span").count(), 1);
}

#[test]
fn a_real_captured_row_renders_as_the_terminal_drew_it() {
    // A `list` row as the binary emits it: dim rail, bold-red priority,
    // then a default-foreground title.
    let html = render(
        "\x1b[2;38;2;76;86;106m@working\x1b[0m   \x1b[1m14 tasks\x1b[0m \
         \x1b[1;38;2;191;97;106m1 overdue\x1b[0m",
    );
    assert_eq!(
        html,
        "<span class=\"dim\" style=\"color:#4c566a\">@working</span>   \
         <span class=\"b\">14 tasks</span> \
         <span class=\"b\" style=\"color:#bf616a\">1 overdue</span>"
    );
}

#[test]
fn a_fixture_carries_no_escape_into_the_page() {
    let html = render("\x1b[31mred\x1b[0m\x07\r\n");
    assert!(
        !html.contains('\x1b') && !html.contains('\x07') && !html.contains('\r'),
        "a control byte reached the rendered page: {html:?}"
    );
}

/// The default theme's colours are the page's own, so a screen is dark on a
/// dark page and light on a light one.
#[test]
fn the_default_themes_colours_are_classes() {
    assert_eq!(
        render("\x1b[1;38;2;128;227;206;48;2;29;44;55mkey"),
        "<span class=\"ta gk b\">key</span>"
    );
    assert_eq!(
        render("\x1b[38;2;235;239;240;48;2;16;27;34mplain ink on the plain ground"),
        "plain ink on the plain ground"
    );
    assert_eq!(
        render("\x1b[7;38;2;128;227;206mbar"),
        "<span style=\"color:var(--term);background:var(--ta)\">bar</span>"
    );
}
