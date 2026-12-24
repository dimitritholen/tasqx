//! What a sync moved, and where it stands.

use jiff::Timestamp;
use serde_json::Value;

use crate::render::echo::card::outcome;
use crate::render::echo::fact::{attach, quiet, Fact};
use crate::render::echo::project::{note_line, record};
use crate::render::echo::renumbered::{last_renumbered, renumbered_in_sync};
use crate::render::{day_ago, s, san};
use crate::theme::Ctx;

/// `tasqx sync` (D201): what the merges brought in, then where the remote now
/// stands. Only non-zero counts print (rule 8); with none, `nothing new here`
/// says the pull was looked at rather than skipped. A note follows for each
/// number it changed here, and one when automatic sync cannot go on from it.
pub fn synced(ctx: &Ctx, result: &Value) -> String {
    let mut fixed = vec![outcome(ctx, "synced")];
    fixed.extend(came_in(ctx, result));
    fixed.push(remote_stands(ctx, result));
    let mut droppable = Vec::new();
    let attempts = result["attempts"].as_u64().unwrap_or(0);
    if attempts > 1 {
        droppable.push(Fact::detail(ctx, &format!("on attempt {attempts}")));
    }
    record(ctx, None, fixed, droppable) + &renumbered_in_sync(ctx, result) + &blocked(ctx, result)
}

fn blocked(ctx: &Ctx, result: &Value) -> String {
    let Some(why) = result.get("automatic_blocked").and_then(Value::as_str) else {
        return String::new();
    };
    let why = san(why.trim_start_matches("sync: "));
    note_line(
        ctx,
        &format!("automatic sync cannot go on from this one: {why}"),
    )
}

/// What the merges of a sync brought in.
pub(super) fn came_in(ctx: &Ctx, result: &Value) -> Vec<Fact> {
    let n = |k: &str| result.get(k).and_then(Value::as_u64).unwrap_or(0);
    let mut counts = Vec::new();
    match n("tasks_new") {
        0 => {}
        1 => counts.push("1 new task".to_string()),
        k => counts.push(format!("{k} new tasks")),
    }
    match n("tasks_updated") {
        0 => {}
        k => counts.push(format!("{k} updated")),
    }
    if counts.is_empty() {
        counts.push("nothing new here".into());
    }
    let facts = counts.into_iter().enumerate().map(|(i, text)| {
        let mut f = Fact::new(text.clone(), text);
        if i > 0 {
            f.sep = attach(ctx);
        }
        f
    });
    facts.collect()
}

/// Whether a sync pushed, and where the remote is now.
pub(super) fn remote_stands(ctx: &Ctx, result: &Value) -> Fact {
    let version = crate::sync::short_version(&s(result, "version"));
    let pushed = result
        .get("pushed")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if pushed {
        Fact::changed(ctx, "card.strong", &format!("pushed {version}"))
    } else {
        Fact::role(ctx, "card.label", &format!("remote already at {version}"))
    }
}

/// `tasqx sync --status`: the connector, and when this store last synced
/// through it, as a day (rule 3: a past moment is a day, no clock).
pub fn sync_status(ctx: &Ctx, result: &Value, now: Timestamp) -> String {
    let Some(connector) = result.get("connector").and_then(Value::as_str) else {
        let fixed = vec![
            outcome(ctx, "sync"),
            Fact::role(ctx, "warn", "not set up"),
            Fact::detail(ctx, "tasqx sync setup <connector> chooses a remote"),
        ];
        return record(ctx, None, fixed, Vec::new());
    };
    let connector = san(connector);
    let mut fixed = vec![
        outcome(ctx, "sync"),
        Fact::new(connector.clone(), connector),
    ];
    // Whether snapshots are sealed before they leave (D202); never the
    // passphrase itself.
    if result.get("encrypted").and_then(Value::as_bool) == Some(true) {
        fixed.push(Fact::role(ctx, "card.label", "encrypted"));
    } else {
        fixed.push(Fact::role(
            ctx,
            "warn",
            "no passphrase: run tasqx sync setup again",
        ));
    }
    let last = result
        .get("synced_at")
        .and_then(Value::as_str)
        .and_then(|t| t.parse::<Timestamp>().ok());
    match last {
        None => fixed.push(Fact::role(ctx, "card.label", "never synced")),
        Some(at) => {
            fixed.push(Fact::new(
                format!("last synced {}", day_ago(at, now)),
                format!(
                    "{} {}",
                    quiet(ctx, "card.label", "last synced"),
                    day_ago(at, now)
                ),
            ));
            let version = crate::sync::short_version(&s(result, "version"));
            fixed.push(Fact::detail(ctx, &version));
        }
    }
    record(ctx, None, fixed, Vec::new()) + &last_renumbered(ctx, result, now)
}

/// `tasqx sync setup` (D201): which connector took the settings, and where
/// its name was written.
pub fn sync_set_up(ctx: &Ctx, result: &Value) -> String {
    let fixed = vec![
        outcome(ctx, "set up"),
        Fact::new(
            format!("sync through {}", s(result, "connector")),
            format!("sync through {}", s(result, "connector")),
        ),
        Fact::role(ctx, "card.label", "encrypted"),
    ];
    let droppable = vec![Fact::role(ctx, "card.label", "tasqx sync runs it")];
    record(ctx, None, fixed, droppable)
}
