//! One client's verdict, from what its run saw and what its rules say.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::clients::{Client, Effect};
use super::exchange::Seen;
use super::rules::{self, Finding};

/// The tools an agent has to know of to work a task. Instructions that do not
/// name them are no use to it.
const GUIDE: [&str; 4] = [
    "tasqx_next",
    "tasqx_get_task",
    "tasqx_start_task",
    "tasqx_complete_task",
];

/// The report for a server that was never talked to.
pub(super) fn never_connected(client: &Client, error: &str) -> Value {
    let steps = vec![failed_to_connect(error)];
    let seen = Seen {
        steps,
        ..Seen::default()
    };
    report(client, &seen)
}

pub(super) fn failed_to_connect(error: &str) -> Value {
    json!({ "step": "connect", "tool": null, "result": "fail", "error": error })
}

pub(super) fn report(client: &Client, seen: &Seen) -> Value {
    let schema = schema(client, &seen.tools);
    let instructions = instructions(client, seen.instructions.as_deref());
    let looped = seen.steps.iter().all(|s| s["result"] == "pass");
    let hand = &client.handshake;
    json!({
        "id": client.id,
        "label": client.label,
        "result": verdict(client, &schema["result"], &instructions["reach"], looped),
        "handshake": { "name": hand.name, "protocol": hand.asks,
                       "source": hand.source.map_or("generic", |s| s.at) },
        "schema": schema,
        "roster": roster(&seen.tools),
        "instructions": instructions,
        "loop": { "result": if looped { "pass" } else { "fail" }, "steps": seen.steps },
        "tested": client.smoke.as_ref().map(|s| {
            json!({ "version": s.version, "date": s.date, "what": s.what })
        }),
        "sources": client.sources().iter().map(|s| {
            json!({ "kind": s.kind, "at": s.at, "checked": s.checked })
        }).collect::<Vec<_>>(),
    })
}

fn verdict(client: &Client, schema: &Value, reach: &Value, looped: bool) -> &'static str {
    if schema == "rejected" || reach == "missing" || reach == "cut" || !looped {
        "fail"
    } else if schema == "unknown" || reach == "unknown" || client.smoke.is_none() {
        "unknown"
    } else {
        "pass"
    }
}

fn schema(client: &Client, tools: &[Value]) -> Value {
    let findings = rules::read(client, tools);
    let of = |effect: Option<Effect>| findings.iter().filter(move |f| f.effect == effect);
    let rejected: Vec<Value> = of(Some(Effect::Rejects))
        .map(|f| {
            json!({ "tool": f.tool, "path": f.path, "keyword": f.keyword,
                    "why": f.note, "source": f.source.map(|s| s.at) })
        })
        .collect();
    let unknown = by_keyword(of(None));
    let result = if !rejected.is_empty() {
        "rejected"
    } else if !unknown.is_empty() || tools.is_empty() {
        "unknown"
    } else {
        "accepted"
    };
    json!({
        "result": result,
        "values_checked": false,
        "rejected": rejected,
        "changed": by_keyword(of(Some(Effect::Changes))),
        "unknown": unknown,
        "accepted": by_keyword(of(Some(Effect::Accepts))),
    })
}

/// The size of the list as the wire carries it.
fn roster(tools: &[Value]) -> Value {
    let bytes = match tools {
        [] => 0,
        _ => Value::from(tools).to_string().len(),
    };
    json!({ "tools": tools.len(), "bytes": bytes,
            "tokens_estimated": bytes.div_ceil(4), "estimate": "bytes / 4" })
}

/// One row per keyword and note, with how often the roster uses it.
fn by_keyword<'a>(findings: impl Iterator<Item = &'a Finding>) -> Vec<Value> {
    let mut seen: BTreeMap<(&str, &str), (usize, Option<&str>)> = BTreeMap::new();
    for f in findings {
        let row = seen
            .entry((&f.note, &f.keyword))
            .or_insert((0, f.source.map(|s| s.at)));
        row.0 += 1;
    }
    seen.into_iter()
        .map(|((note, keyword), (uses, source))| {
            json!({ "keyword": keyword, "note": note, "uses": uses, "source": source })
        })
        .collect()
}

/// `reach` is `missing` when the server sent nothing an agent can work a task
/// by, `cut` when the client's limit takes that away, and otherwise `expected`
/// or `unknown`, as the client's sources have it.
pub(super) fn instructions(client: &Client, sent: Option<&str>) -> Value {
    let rule = &client.instructions;
    let sent = sent.unwrap_or_default();
    let kept: String = sent
        .chars()
        .take(rule.limit.unwrap_or(usize::MAX))
        .collect();
    let guides = |text: &str| GUIDE.iter().all(|tool| text.contains(tool));
    let reach = if !guides(sent) {
        "missing"
    } else if !guides(&kept) {
        "cut"
    } else if rule.expected {
        "expected"
    } else {
        "unknown"
    };
    json!({ "reach": reach, "sent_chars": sent.chars().count(),
            "limit_chars": rule.limit, "note": rule.note })
}
