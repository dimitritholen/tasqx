//! The lines of the rulings section (D332): its headers, its entries and the
//! footers that say what was left out.

use super::{SessionDoc, SessionRulings};

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The first paragraph of `body` on one line, at most 240 bytes.
fn gist_of(body: &str) -> String {
    let rest = crate::frontmatter::block(body).map_or(body, |(_, r)| r);
    let para: Vec<&str> = rest
        .lines()
        .skip_while(|l| l.trim().is_empty())
        .take_while(|l| !l.trim().is_empty())
        .collect();
    let mut gist = one_line(&para.join(" "));
    if gist.len() > 240 {
        let mut cut = 240;
        while !gist.is_char_boundary(cut) {
            cut -= 1;
        }
        gist.truncate(cut);
        gist.push('…');
    }
    gist
}

/// One standing or topical entry: `\n- title`, plus ` [stale_refs...]` and the
/// gist when `with_gist`. D235: cited code gone from this working tree is
/// named, so a ruling about it is not followed blind; a title alone counts it,
/// so the list stays inside the budget.
fn ruling_entry(d: &SessionDoc, refs: &[String], with_gist: bool) -> String {
    let title = one_line(&d.title);
    let stale = match (refs.len(), with_gist) {
        (0, _) => String::new(),
        (_, true) => format!(" [stale_refs: {}]", refs.join(", ")),
        (n, false) => format!(" [stale_refs: {n}]"),
    };
    let gist = if with_gist {
        gist_of(&d.body)
    } else {
        String::new()
    };
    match gist.as_str() {
        "" => format!("\n- {title}{stale}"),
        gist => format!("\n- {title}{stale}: {gist}"),
    }
}

/// The standing header; empty with nothing standing, so a topical-only section
/// never reads as though it carried rulings (PR #48 review).
pub(super) fn standing_header(r: &SessionRulings) -> String {
    const FOLLOW: &str = "Follow them: they were recorded by the user or an earlier \
        session and hold until cleared.";
    if r.standing.is_empty() {
        return String::new();
    }
    match &r.project {
        Some((name, source)) => {
            format!("Standing rulings for project {name} ({source}). {FOLLOW}\n")
        }
        None => format!("Standing rulings (no project inferred, unscoped only). {FOLLOW}\n"),
    }
}

/// The heading of the topical fill. When no standing header precedes it, it
/// opens the section and carries the inference source that header would (#686).
fn topical_header(r: &SessionRulings, name: &str) -> String {
    let basis = match &r.project {
        Some((_, source)) if r.standing.is_empty() => format!("{source}; "),
        _ => String::new(),
    };
    format!("\n\nRecent notes for project {name} ({basis}context, not rulings):")
}

/// Topical fill (D157), appended to `out` while `out` stays within `limit`
/// bytes. It sits under its own heading so it never reads as a ruling (PR #48
/// review), and a section where nothing fit gains nothing.
pub(super) fn push_topical(out: &mut String, r: &SessionRulings, limit: usize) {
    // Topical docs exist only when a project was inferred.
    let name = r.project.as_ref().map_or("", |(n, _)| n.as_str());
    let footer = |left: usize| match left {
        0 => String::new(),
        _ => format!("\n{left} more docs for project {name}; tasqx_search_memory reaches them."),
    };
    // Written with the first entry, and counted with it (PR #48 review), as
    // each entry counts the footer that would follow it.
    let mut heading = topical_header(r, name);
    let mut left = r.topical_total;
    for d in &r.topical {
        let e = ruling_entry(d, &[], true);
        if out.len() + heading.len() + e.len() + footer(left - 1).len() > limit {
            break;
        }
        out.push_str(&heading);
        heading.clear();
        out.push_str(&e);
        left -= 1;
    }
    // The previous entry reserved this footer's room; only when not even
    // the first topical entry fit can it overflow, and then it is left off.
    let f = footer(left);
    if out.len() + f.len() <= limit {
        out.push_str(&f);
    }
}

/// The closing line of a bounded section that left `n` rulings out: the call
/// that lists them.
pub(super) fn overflow_footer(r: &SessionRulings, n: usize) -> String {
    let filter = match &r.project {
        Some((p, _)) => format!(
            r#"{{"project":{},"standing":true,"include_unscoped":true,"include_preview":true}}"#,
            serde_json::to_string(p).unwrap_or_default()
        ),
        None => r#"{"standing":true,"unscoped_only":true,"include_preview":true}"#.into(),
    };
    format!(
        "\n{n} more standing rulings do not fit this handshake. List them with \
         tasqx_browse list_memory {filter} (page with next_offset), then get_memory for a body."
    )
}

/// The whole bounded section when the project's name is so long that the
/// header and [`overflow_footer`] cannot share the allowance: it names no
/// project, and every ruling counts as omitted.
pub(super) fn overflow_notice(total: usize) -> String {
    format!(
        "{total} standing rulings do not fit this handshake. List them with \
         tasqx_browse list_memory {{\"standing\":true,\"include_preview\":true}} (page with \
         next_offset, then get_memory for a body); it lists every scope, so keep \
         this project's rulings and the unscoped ones."
    )
}

/// Every standing ruling as its entry, in rank order.
pub(super) fn entries(
    r: &SessionRulings,
    stale_refs: &[Vec<String>],
    with_gist: bool,
) -> Vec<String> {
    r.standing
        .iter()
        .zip(stale_refs)
        .map(|(d, refs)| ruling_entry(d, refs, with_gist))
        .collect()
}
