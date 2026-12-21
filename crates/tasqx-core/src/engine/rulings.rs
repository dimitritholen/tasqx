//! `memory.rulings` (D332): the standing rulings of a directory's project,
//! packed into the text every client shows. The MCP handshake, `tasqx mcp
//! instructions` and `task.brief` read them through this method, so no surface
//! packs rulings of its own.

use super::*;

/// The byte budget of the rulings section packed without a `max_bytes` (#96,
/// D157): header, entries and footer or warning. The section is charged on
/// every prompt that carries it, so the budget is the design, not a safety
/// margin.
pub const STANDING_RULINGS_BUDGET: usize = 3_072;

/// A packed section and how it was made, so a caller reports the packer's own
/// counts and never estimates a second time.
#[derive(Default)]
struct Packed {
    /// The section; empty when there is nothing to show.
    text: String,
    /// Standing rulings listed (title at least).
    shown: usize,
    /// Of those, the ones that carry their gist.
    gist: usize,
    /// Standing rulings left out, named by the footer.
    omitted: usize,
}

impl Engine {
    /// `memory.rulings`: the standing rulings a session in `workdir` follows,
    /// as one text section with the packer's counts. All params optional:
    ///
    /// - `workdir`: the CALLER's directory, which names the project (D218) and
    ///   the checkout `stale_refs` are checked in (D235). A daemon's own
    ///   directory never stands in for it.
    /// - `ref`: a task whose pinned docs come first and whose relevance ranks
    ///   the rest (D246).
    /// - `max_bytes`: bound the whole section, leaving out and counting the
    ///   rulings that do not fit (D252). Without it every ruling is listed,
    ///   its gist dropped first past [`STANDING_RULINGS_BUDGET`] (D157).
    ///
    /// `section` is null when there is nothing to show, or when `max_bytes`
    /// holds not even the notice; `omitted` tells the two apart.
    pub fn memory_rulings(&self, p: &Value) -> Result<Value, ApiError> {
        let workdir = opt_str_nonempty(p, "workdir")?.map(std::path::PathBuf::from);
        let max_bytes = opt_u64(p, "max_bytes")?;
        let task = p.get("ref").filter(|r| !r.is_null());
        let (r, stale_refs, pinned) = self.session_rulings_with_refs(workdir.as_deref(), task)?;
        let budget = max_bytes.map_or(STANDING_RULINGS_BUDGET, |n| {
            usize::try_from(n).unwrap_or(usize::MAX)
        });
        let packed = if r.standing.is_empty() && r.topical.is_empty() {
            Packed::default()
        } else if max_bytes.is_some() {
            pack_bounded(&r, &stale_refs, budget)
        } else {
            pack_every_title(&r, &stale_refs, pinned)
        };
        // A topical-only section opens on its heading's own separator, which
        // the caller supplies.
        let section = packed.text.trim_start_matches('\n');
        Ok(json!({
            "project": r.project.as_ref().map(|(name, _)| name),
            "inference": r.project.as_ref().map(|(_, source)| source),
            "section": (!section.is_empty()).then_some(section),
            "shown": packed.shown,
            "gist": packed.gist,
            "omitted": packed.omitted,
            "bytes": section.len(),
            "budget": budget,
        }))
    }
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One standing or topical entry: `\n- title`, plus ` [stale_refs...]` and the
/// first paragraph's gist (at most 240 bytes) when `with_gist`.
fn ruling_entry(d: &SessionDoc, refs: &[String], with_gist: bool) -> String {
    let title = one_line(&d.title);
    let rest = crate::frontmatter::block(&d.body).map_or(d.body.as_str(), |(_, r)| r);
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
    // D235: cited code gone from this working tree is named, even on
    // the title-only fallback, so a ruling about it is not followed blind.
    // The title-only fallback counts them instead of naming them,
    // so it stays a list of titles inside the budget.
    let stale = match (refs.len(), with_gist) {
        (0, _) => String::new(),
        (_, true) => format!(" [stale_refs: {}]", refs.join(", ")),
        (n, false) => format!(" [stale_refs: {n}]"),
    };
    if with_gist && !gist.is_empty() {
        format!("\n- {title}{stale}: {gist}")
    } else {
        format!("\n- {title}{stale}")
    }
}

/// The standing header; empty with nothing standing, so a topical-only section
/// never reads as though it carried rulings (PR #48 review).
fn standing_header(r: &SessionRulings) -> String {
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

/// Topical fill (D157), appended to `out` while `out` stays within `limit`
/// bytes. It sits under its own heading so it never reads as a ruling (PR #48
/// review), and a section where nothing fit gains nothing.
fn push_topical(out: &mut String, r: &SessionRulings, limit: usize) {
    // Topical docs exist only when a project was inferred.
    let name = r.project.as_ref().map_or("", |(n, _)| n.as_str());
    // #686: when no standing header precedes it, this heading opens the
    // section and carries the inference source the standing header would.
    let basis = match &r.project {
        Some((_, source)) if r.standing.is_empty() => format!("{source}; "),
        _ => String::new(),
    };
    let topical_header =
        format!("\n\nRecent notes for project {name} ({basis}context, not rulings):");
    let footer = |left: usize| {
        format!("\n{left} more docs for project {name}; tasqx_search_memory reaches them.")
    };
    let total = r.topical_total;
    let mut shown = 0;
    let mut header_written = false;
    for d in &r.topical {
        let e = ruling_entry(d, &[], true);
        let left_after = total - shown - 1;
        let reserve = if left_after > 0 {
            footer(left_after).len()
        } else {
            0
        };
        // PR #48 review: the heading costs budget too, reserved before
        // the first topical entry the same way the footer is reserved.
        let header_cost = if header_written {
            0
        } else {
            topical_header.len()
        };
        if out.len() + header_cost + e.len() + reserve > limit {
            break;
        }
        if !header_written {
            out.push_str(&topical_header);
            header_written = true;
        }
        out.push_str(&e);
        shown += 1;
    }
    // The previous entry reserved this footer's room; only when not even
    // the first topical entry fit can it overflow, and then it is left off.
    let f = footer(total - shown);
    if shown < total && out.len() + f.len() <= limit {
        out.push_str(&f);
    }
}

/// Pack into `allowance` bytes (D252): the standing rulings, then the
/// overflow footer.
///
/// Packing runs over the rank order in two passes after the footer is
/// reserved. Pass 1 lists titles while they fit; a title larger than the whole
/// allowance is skipped and counted, later ones are still considered. Pass 2
/// upgrades the listed titles to their gist in rank order and stops at the
/// first that does not fit (D246's prefix rule). Whatever is left out is
/// counted in the footer with the call that lists it.
///
/// A project name too long for the header and the exact-name footer to share
/// the allowance gets a fixed notice without it instead, so the bound holds;
/// an allowance below that notice gets no text, only the count.
fn pack_bounded(r: &SessionRulings, stale_refs: &[Vec<String>], allowance: usize) -> Packed {
    let mut out = String::new();
    let (mut shown, mut gist) = (0, 0);
    let omitted;
    let header = standing_header(r);
    let titles: Vec<String> = r
        .standing
        .iter()
        .zip(stale_refs)
        .map(|(d, refs)| ruling_entry(d, refs, false))
        .collect();
    let total = titles.len();
    let footer = |n: usize| {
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
    };
    let everything = header.len() + titles.iter().map(String::len).sum::<usize>();
    let reserve = if everything > allowance {
        footer(total).len()
    } else {
        0
    };
    let room = allowance.saturating_sub(reserve);
    if reserve > 0 && header.len() + reserve > allowance {
        // A project name so long that the header and the exact-name
        // footer cannot share the allowance: a fixed notice that names
        // no project replaces both, and every ruling counts as omitted.
        omitted = total;
        out = format!(
            "{total} standing rulings do not fit this handshake. List them with \
             tasqx_browse list_memory {{\"standing\":true,\"include_preview\":true}} (page with \
             next_offset, then get_memory for a body); it lists every scope, so keep \
             this project's rulings and the unscoped ones."
        );
    } else {
        // Pass 1: titles in rank order; one too large is skipped, not a stop.
        let mut used = header.len();
        let mut picked = Vec::new();
        for (i, t) in titles.iter().enumerate() {
            if used + t.len() <= room {
                used += t.len();
                picked.push(i);
            }
        }
        omitted = total - picked.len();
        shown = picked.len();
        // Pass 2: gists in rank order, stopping at the first that does not fit.
        let mut upgraded = vec![false; total];
        for &i in &picked {
            let full = ruling_entry(&r.standing[i], &stale_refs[i], true);
            let extra = full.len().saturating_sub(titles[i].len());
            if used + extra > room {
                break;
            }
            used += extra;
            upgraded[i] = true;
            gist += 1;
        }
        out.push_str(&header);
        for &i in &picked {
            if upgraded[i] {
                out.push_str(&ruling_entry(&r.standing[i], &stale_refs[i], true));
            } else {
                out.push_str(&titles[i]);
            }
        }
        if omitted > 0 {
            out.push_str(&footer(omitted));
        } else if gist == shown {
            push_topical(&mut out, r, room);
        }
    }
    if out.len() > allowance {
        out.clear();
    }
    Packed {
        text: out,
        shown,
        gist,
        omitted,
    }
}

/// Pack every standing ruling (#96, D157): none is dropped. When their gists
/// overflow [`STANDING_RULINGS_BUDGET`] the first ones keep their gist while
/// the budget lasts and every other title is still listed, with a warning to
/// consolidate. The first `pinned` are a task's pins, always in full (D246).
/// It names no write tool, since read-only sessions receive it too.
fn pack_every_title(r: &SessionRulings, stale_refs: &[Vec<String>], pinned: usize) -> Packed {
    let mut out = standing_header(r);
    let standing: Vec<String> = r
        .standing
        .iter()
        .zip(stale_refs)
        .map(|(d, refs)| ruling_entry(d, refs, true))
        .collect();
    let standing_len: usize = standing.iter().map(String::len).sum();
    if out.len() + standing_len > STANDING_RULINGS_BUDGET {
        // D246: the first rulings keep their gist while the budget lasts, the
        // pinned ones whatever it costs; every other one is its title.
        let total = r.standing.len();
        let footer = |gists: usize| {
            format!(
                "\n{total} standing rulings exceed the {STANDING_RULINGS_BUDGET}-byte session \
                 budget, so the first {gists} carry their gist and the rest only their title; \
                 list them with `tasqx memory list --standing` and merge or clear some."
            )
        };
        let titles: Vec<String> = r
            .standing
            .iter()
            .zip(stale_refs)
            .map(|(d, refs)| ruling_entry(d, refs, false))
            .collect();
        // What is left for gists once every title and the longest footer fit.
        let mut room = STANDING_RULINGS_BUDGET.saturating_sub(
            out.len() + titles.iter().map(String::len).sum::<usize>() + footer(total).len(),
        );
        let mut gists = 0;
        for (i, (full, title)) in standing.iter().zip(&titles).enumerate() {
            let extra = full.len().saturating_sub(title.len());
            if i < pinned || (gists == i && extra <= room) {
                room = room.saturating_sub(extra);
                out.push_str(full);
                gists += 1;
            } else {
                out.push_str(title);
            }
        }
        out.push_str(&footer(gists));
        return Packed {
            text: out,
            shown: total,
            gist: gists,
            omitted: 0,
        };
    }
    out.extend(standing);
    push_topical(&mut out, r, STANDING_RULINGS_BUDGET);
    Packed {
        text: out,
        shown: r.standing.len(),
        gist: r.standing.len(),
        omitted: 0,
    }
}
