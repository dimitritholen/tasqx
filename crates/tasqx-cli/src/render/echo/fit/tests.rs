//! What gives way on a narrow terminal, and what never does.

use serde_json::json;

use crate::render::echo::modified::modified;
use crate::render::echo::test_support::{now, plain, set, task, unicode};
use crate::render::width;

/// D126, amendment 6: the change leads and never drops; `list`'s context goes
/// whole, from the right, and a line never runs past the terminal.
#[test]
fn context_drops_whole_from_the_right_and_the_change_never_does() {
    let t = task();
    let wide = modified(&unicode(120), &t, &set(&[("due", json!("x"))]), &[], now());
    let narrow = modified(&unicode(44), &t, &set(&[("due", json!("x"))]), &[], now());
    let line = |out: &str| out.lines().nth(1).unwrap().to_string();
    assert!(line(&wide).contains("rev 3"), "{wide}");
    assert!(
        line(&narrow).contains("due tomorrow 17:00"),
        "the change went: {narrow}"
    );
    // `rev` stays: `--expected-rev` needs it (#188), so `list`'s context
    // gives way instead (review round 1; it used to be the first to go).
    assert!(line(&narrow).contains("rev 3"), "rev went: {narrow}");
    for l in narrow.lines() {
        assert!(width(l) <= 44, "{} cells: {l:?}", width(l));
    }
    // A change wider than the terminal: it continues on the rail and none of
    // it goes. (The one-field change above fits once the context has gone,
    // so it cannot tell a droppable change from a fixed one.)
    let all = set(&[
        ("priority", json!("H")),
        ("project", json!("mobile")),
        ("due", json!("x")),
        ("estimate", json!("PT4H")),
    ]);
    let wide_change = modified(&unicode(40), &t, &all, &[], now());
    for piece in ["H ▄▄▄▄ 17.2", "mobile", "due tomorrow 17:00", "est 4h"] {
        assert!(wide_change.contains(piece), "{piece} went: {wide_change}");
    }
    for l in wide_change.lines() {
        assert!(width(l) <= 40, "{} cells: {l:?}", width(l));
    }
    // Whole or not at all: nothing is cut to fit.
    for piece in ["mobile", "est 4h", "+bug +urgent"] {
        if line(&narrow).contains(&piece[..3]) {
            assert!(line(&narrow).contains(piece), "{piece} was cut: {narrow}");
        }
    }
    // The order `list` gives way in: est, then tags, project, urgency.
    let at = |cols: usize| {
        line(&modified(
            &unicode(cols),
            &t,
            &set(&[("due", json!("x"))]),
            &[],
            now(),
        ))
    };
    let mut seen_gone = Vec::new();
    for cols in (30..=120).rev() {
        let l = at(cols);
        for f in ["est 4h", "+bug", "mobile", "H ▄"] {
            if !l.contains(f) && !seen_gone.contains(&f) {
                seen_gone.push(f);
            }
        }
    }
    assert_eq!(seen_gone, ["est 4h", "+bug", "mobile", "H ▄"]);
}

/// A change longer than the terminal continues under itself on the rail; it
/// is not cut, and nothing runs past the edge.
#[test]
fn a_change_too_long_for_one_line_continues_on_the_rail() {
    let mut t = task();
    t["tags"] = json!(["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"]);
    let asked: Vec<String> = ["alpha", "bravo", "charlie", "delta", "echo", "foxtrot"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let out = modified(
        &unicode(40),
        &t,
        &set(&[("due", json!("x")), ("estimate", json!("PT4H"))]),
        &asked,
        now(),
    );
    for l in out.lines() {
        assert!(width(l) <= 40, "{} cells: {l:?}", width(l));
        assert!(l.starts_with('▌'), "off the rail: {l:?}");
    }
    for tag in &asked {
        assert!(out.contains(&format!("+{tag}")), "+{tag} went: {out}");
    }
    assert!(out.contains("est 4h"), "{out}");
}

/// The plain path is never fitted: a pipe has no width, and a script diffing
/// two runs must not see a fact vanish because a terminal was narrow.
#[test]
fn the_plain_card_is_never_fitted() {
    let out = modified(
        &plain(20),
        &task(),
        &set(&[("due", json!("x"))]),
        &[],
        now(),
    );
    let l: Vec<&str> = out.lines().collect();
    assert_eq!(l[0], "#50  Fix token refresh race on Android");
    assert!(l[1].starts_with("modified"), "{out}");
    for fact in ["H 17.2", "mobile", "+bug +urgent", "est 4h", "rev 3"] {
        assert!(
            l[1].contains(fact),
            "{fact} dropped on the plain path: {out}"
        );
    }
    assert!(out.is_ascii(), "{out}");
}
