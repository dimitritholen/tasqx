//! Cutting by cells.

use super::*;
use crate::render::test_support::*;
use crate::theme;
use crate::theme::Ctx;

/// Truncation has to cut on a GRAPHEME boundary and budget in cells. Half a
/// ZWJ sequence is not a shorter emoji — it is a different one, or a lone
/// joiner the terminal draws as tofu, and it still overflows the column.
///
/// Asserted through `cell` — the function the table actually builds its
/// columns with — rather than through the truncation helper underneath it,
/// so a correct helper called with the wrong budget still fails here.
#[test]
fn truncation_budgets_cells_and_never_splits_a_cluster() {
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f466}";
    for unicode in [true, false] {
        let ctx = Ctx::new(
            theme::default_theme(),
            theme::Caps {
                depth: theme::ColorDepth::None,
                ansi: false,
                unicode,
            },
        );
        // Long enough to force a cut, with the cut landing inside a cluster.
        let s = format!("ab{family}{family}cd");
        let got = cell(&ctx, None, &s, 7);
        assert_eq!(
            cells(&got),
            7,
            "cell budget blown (unicode={unicode}): {got:?}"
        );
        assert!(
            !got.ends_with('\u{200d}'),
            "cut left a dangling joiner (unicode={unicode}): {got:?}"
        );
        // A CJK string: 5 ideographs are 10 cells, so 6 cells must fit at
        // most 2 of them plus the ellipsis — a char-counting truncate keeps 5.
        let cjk = cell(&ctx, None, "漢字テスト", 6);
        assert_eq!(
            cells(&cjk),
            6,
            "CJK cell budget blown (unicode={unicode}): {cjk:?}"
        );
        // A string already inside its budget is padded, not cut.
        assert_eq!(
            cell(&ctx, None, "中文", 6),
            "中文  ",
            "short cell should be padded to 6 cells"
        );
    }
}

#[test]
fn truncate_uses_ascii_ellipsis_without_unicode() {
    let long = "a".repeat(50);
    let uni = truncate(&long, 10, true);
    assert!(uni.ends_with('…') && !uni.contains("..."));
    let ascii = truncate(&long, 10, false);
    assert!(ascii.ends_with("...") && !ascii.contains('…'));
    assert!(ascii.is_ascii(), "no non-ASCII in plain path");
    assert_eq!(ascii.chars().count(), 10);
}

/// `tail_fit` keeps the END of a string: whole, cut with the ellipsis standing
/// for the front, and never past the budget — wide characters included.
#[test]
fn tail_fit_keeps_the_end_within_the_budget() {
    assert_eq!(tail_fit("/a/b", 10, true), "/a/b");
    assert_eq!(tail_fit("/home/me/projects/tasqx", 8, true), "…s/tasqx");
    assert_eq!(tail_fit("/home/me/projects/tasqx", 8, false), "...tasqx");
    // A two-cell character that straddles the budget is dropped whole.
    assert_eq!(tail_fit("a中文b", 4, true), "…文b");
    assert_eq!(tail_fit("a中文b", 3, true), "…b");
    assert_eq!(tail_fit("abc", 0, true), "");
}

/// Both cuts clip their own mark to the cells there are: three ASCII dots in a
/// one- or two-cell window overflowed it (#36).
#[test]
fn a_cut_below_the_marks_width_clips_the_mark() {
    assert_eq!(truncate("window too small", 2, false), "..");
    assert_eq!(truncate("window too small", 0, false), "");
    assert_eq!(tail_fit("/a/b/c", 2, false), "..");
    assert_eq!(tail_fit("/a/b/c", 1, false), ".");
    assert_eq!(tail_fit("/a/b/c", 0, true), "");
}
