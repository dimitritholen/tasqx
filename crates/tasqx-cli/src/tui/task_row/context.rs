//! The selected task's second line: its facts, cut to whole units.

use tasqx_core::markdown::dur_compact;

use super::facts::{Edge, Facts};
use super::text::{cells, cut};

/// One unit of the context line: its full words, a shorter form, how late
/// it is dropped (higher goes first), and which colour it takes.
struct Unit {
    full: String,
    short: Option<String>,
    drop: u8,
    kind: Kind,
}

/// The colour a context unit is drawn in (task #153).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Plain,
    Urgency,
    Tags,
}

pub(super) fn separator(unicode: bool) -> &'static str {
    if unicode {
        "  ·  "
    } else {
        "  -  "
    }
}

impl Facts {
    /// `H`, `M` or `L`, or nothing for a task without a priority (or with
    /// one this row does not know how to colour).
    pub(super) fn priority_letter(&self) -> Option<&str> {
        self.priority
            .as_deref()
            .filter(|p| matches!(*p, "H" | "M" | "L"))
    }
}

/// The selected task's context line, fitted to `room` cells by shortening
/// units, then dropping whole units, and only then cutting.
///
/// A running task says how long this run has gone and since when, then its
/// deadline and estimate: the three numbers a work block is checked against.
/// Any other says its urgency, estimate and tags — the columns the unselected
/// rows leave out — and its date when the edge says something else. Its
/// priority is the letter beside the ID, so it is not said again (task #153).
#[cfg(test)]
pub(crate) fn context(f: &Facts, room: usize, project: bool, unicode: bool) -> String {
    context_units(f, room, project, unicode)
        .into_iter()
        .map(|(text, _)| text)
        .collect::<Vec<_>>()
        .join(separator(unicode))
}

/// What a running task's line opens with: how long this run has gone, or that
/// nobody made progress on it and who else holds it (D359).
fn clock_units(f: &Facts) -> Vec<Unit> {
    let unit = |full: String, short: Option<String>, drop: u8| Unit {
        full,
        short,
        drop,
        kind: Kind::Plain,
    };
    if let Edge::Running(secs) = f.edge {
        return vec![unit(format!("Running {}", dur_compact(secs)), None, 0)];
    }
    let Some(stalled) = &f.stalled else {
        return Vec::new();
    };
    let silent = format!("No progress for {}", stalled.words);
    let short = format!("No progress {}", stalled.short);
    let mut units = vec![unit(silent, Some(short), 0)];
    let holder = stalled.holder.as_ref();
    units.extend(holder.map(|who| unit(format!("claimed by {who}"), None, 1)));
    units
}

/// [`context`]'s units as drawn, each with the colour it takes. When even
/// one unit does not fit, the line is one plain unit, cut.
pub(super) fn context_units(
    f: &Facts,
    room: usize,
    project: bool,
    unicode: bool,
) -> Vec<(String, Kind)> {
    let mut units: Vec<Unit> = Vec::new();
    let unit = |full: String, short: Option<String>, drop: u8| Unit {
        full,
        short,
        drop,
        kind: Kind::Plain,
    };
    let of = |kind: Kind, u: Unit| Unit { kind, ..u };
    let due_unit = |drop: u8| {
        f.due.as_ref().map(|d| {
            // `due today 17:00` shortens to `due 17:00` on the day itself.
            let short = d.strip_prefix("today ").map(|c| format!("due {c}"));
            unit(format!("due {d}"), short, drop)
        })
    };
    if matches!(f.edge, Edge::Running(_) | Edge::Stalled(_)) {
        units.extend(clock_units(f));
        if let Some(s) = f.since.as_ref().filter(|_| f.stalled.is_none()) {
            units.push(unit(format!("since {s} UTC"), None, 4));
        }
        units.extend(due_unit(2));
        if let Some(e) = &f.estimate {
            units.push(unit(e.clone(), None, 3));
        }
        if f.blocked {
            units.push(unit("blocked".to_string(), None, 1));
        }
    } else {
        units.push(of(
            Kind::Urgency,
            unit(format!("{:.1}", f.urgency), None, 1),
        ));
        if let Some(e) = &f.estimate {
            units.push(unit(format!("{e} estimate"), Some(e.clone()), 3));
        }
        if !f.tags.is_empty() {
            let tags = f
                .tags
                .iter()
                .map(|t| format!("+{t}"))
                .collect::<Vec<_>>()
                .join(" ");
            units.push(of(Kind::Tags, unit(tags, None, 4)));
        }
        // The date is on the edge unless something more urgent took it.
        if !matches!(f.edge, Edge::Due(_)) {
            units.extend(due_unit(2));
        }
    }
    if let Some(p) = f.project.as_ref().filter(|_| project) {
        units.push(unit(p.clone(), None, 3));
    }
    let sep = separator(unicode);
    let pick = |u: &Unit, short: bool| match (&u.short, short) {
        (Some(s), true) => s.clone(),
        _ => u.full.clone(),
    };
    let join = |us: &[Unit], short: bool| {
        us.iter()
            .map(|u| match (&u.short, short) {
                (Some(s), true) => s.as_str(),
                _ => u.full.as_str(),
            })
            .collect::<Vec<_>>()
            .join(sep)
    };
    let mut short = false;
    let mut line = join(&units, false);
    if cells(&line) > room {
        short = true;
        line = join(&units, true);
    }
    while cells(&line) > room && units.len() > 1 {
        let worst = units
            .iter()
            .enumerate()
            .max_by_key(|(i, u)| (u.drop, *i))
            .map(|(i, _)| i)
            .unwrap_or(0);
        units.remove(worst);
        line = join(&units, true);
    }
    if cells(&line) > room {
        let kind = match units.as_slice() {
            [only] => only.kind,
            _ => Kind::Plain,
        };
        return vec![(cut(&line, room, unicode), kind)];
    }
    units.iter().map(|u| (pick(u, short), u.kind)).collect()
}
