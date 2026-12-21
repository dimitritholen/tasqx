//! The join of tasks, summary and project list behind PROJECTS and TOKENS.

use std::collections::{HashMap, HashSet};

use jiff::Timestamp;
use serde_json::Value;

use super::build::rows_of;
use super::sections::{ProjectRow, Projects, TokenRow, Tokens};
use super::task::Task;
use crate::render;
use crate::tokens::BUCKETS;

/// The full-outer join between the snapshot, `report.summary` and `project.list`.
///
/// Three mismatches, each with a stated rule:
///
/// 1. A project with **no tasks** has no summary group — emit the row with zeros.
/// 2. An **archived** project that still holds tasks *does* get a summary group —
///    emit it, flagged, sorted after the live ones.
/// 3. Summary `count` **excludes cancelled work** (D24) while the snapshot does
///    not, so `open` and `overdue` are derived from the snapshot instead. That is
///    not a preference: a PROJECTS row that disagreed with NEXT UP about the same
///    project would make both untrustworthy. `est_total`/`tracked_total` stay on
///    the summary, because deriving those locally would fork the D24 rule itself.
pub(super) fn build_projects_and_tokens(
    all: &[Task],
    summary: &Value,
    projects: &Value,
    now: Timestamp,
) -> (Projects, Tokens) {
    // `report.summary` spells the project-less bucket "(none)" — a name a user
    // can really create, so it only maps to `None` when no real project owns it.
    let real_names: HashSet<&str> = rows_of(projects, "projects")
        .filter_map(|p| p.get("name").and_then(Value::as_str))
        .collect();
    let key_of = |raw: &str| -> Option<String> {
        if raw == "(none)" && !real_names.contains("(none)") {
            None
        } else {
            Some(raw.to_string())
        }
    };

    struct Agg {
        est: i64,
        tracked: i64,
        buckets: [i64; 4],
        confidence: Option<String>,
    }
    let mut agg: HashMap<Option<String>, Agg> = HashMap::new();
    for g in rows_of(summary, "groups") {
        let Some(raw) = g.get("project").and_then(Value::as_str) else {
            continue;
        };
        let mut buckets = [0i64; 4];
        for (i, (metric, _, _)) in BUCKETS.iter().enumerate() {
            buckets[i] = g.get(*metric).and_then(Value::as_i64).unwrap_or(0);
        }
        agg.insert(
            key_of(raw),
            Agg {
                est: g
                    .get("est_total")
                    .and_then(Value::as_str)
                    .and_then(tasqx_core::datetime::duration_secs)
                    .unwrap_or(0),
                tracked: g
                    .get("tracked_total")
                    .and_then(Value::as_str)
                    .and_then(tasqx_core::datetime::duration_secs)
                    .unwrap_or(0),
                buckets,
                confidence: g
                    .get("tokens_confidence")
                    .and_then(Value::as_str)
                    .map(str::to_string),
            },
        );
    }

    // Every key any of the three sources knows about.
    let mut keys: Vec<Option<String>> = Vec::new();
    let mut seen: HashSet<Option<String>> = HashSet::new();
    let mut remember = |k: Option<String>, keys: &mut Vec<Option<String>>| {
        if seen.insert(k.clone()) {
            keys.push(k);
        }
    };
    for p in rows_of(projects, "projects") {
        if let Some(n) = p.get("name").and_then(Value::as_str) {
            remember(Some(n.to_string()), &mut keys);
        }
    }
    for t in all {
        remember(t.project().map(str::to_string), &mut keys);
    }
    for k in agg.keys() {
        remember(k.clone(), &mut keys);
    }

    let meta: HashMap<&str, (bool, bool)> = rows_of(projects, "projects")
        .filter_map(|p| {
            Some((
                p.get("name").and_then(Value::as_str)?,
                (
                    p.get("archived").and_then(Value::as_bool).unwrap_or(false),
                    p.get("default").and_then(Value::as_bool).unwrap_or(false),
                ),
            ))
        })
        .collect();

    let mut rows: Vec<ProjectRow> = keys
        .iter()
        .map(|k| {
            let (archived, is_default) = k
                .as_deref()
                .and_then(|n| meta.get(n).copied())
                .unwrap_or((false, false));
            let mine = || all.iter().filter(|t| t.project().map(str::to_string) == *k);
            let a = agg.get(k);
            ProjectRow {
                name: k.as_ref().map(|n| render::san(n)),
                archived,
                is_default,
                open: mine().filter(|t| t.status.is_open()).count(),
                overdue: mine().filter(|t| t.is_overdue(now)).count(),
                est_secs: a.map(|a| a.est).unwrap_or(0),
                tracked_secs: a.map(|a| a.tracked).unwrap_or(0),
            }
        })
        .collect();
    // Live projects first, then by open count, then by name — a stable order, so
    // a refresh does not reshuffle rows under the reader's eye.
    rows.sort_by(|a, b| {
        a.archived
            .cmp(&b.archived)
            .then(b.open.cmp(&a.open))
            .then(a.name.cmp(&b.name))
    });

    let mut token_rows: Vec<TokenRow> = keys
        .iter()
        .filter_map(|k| {
            let a = agg.get(k)?;
            (a.buckets.iter().any(|&n| n > 0)).then(|| TokenRow {
                name: k.as_ref().map(|n| render::san(n)),
                buckets: a.buckets,
                confidence: a.confidence.clone(),
            })
        })
        .collect();
    token_rows.sort_by_key(|r| std::cmp::Reverse(r.total()));
    let mut totals = [0i64; 4];
    for r in &token_rows {
        for (i, n) in r.buckets.iter().enumerate() {
            totals[i] = totals[i].saturating_add(*n);
        }
    }

    (
        Projects { rows },
        Tokens {
            rows: token_rows,
            totals,
        },
    )
}
