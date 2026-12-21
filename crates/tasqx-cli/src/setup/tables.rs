//! What setup prints: the tools, the items and their states, and a result per
//! item.

use std::path::Path;

use serde_json::{json, Value};

use crate::render;
use crate::theme::Ctx;

use super::agent_tools::Tool;
use super::items::Item;
use super::status::{status, Status};
use super::Home;
use crate::agent_cli::on_path;

/// `name  said` rows, the name column fitted to the widest name shown.
pub(super) fn rows(ctx: &Ctx, cells: &[(&str, String, bool)]) -> String {
    let w = cells
        .iter()
        .map(|(n, ..)| render::width(n))
        .max()
        .unwrap_or(0)
        + 2;
    let mut out = String::new();
    for (name, said, loud) in cells {
        out.push_str(&render::pad(name, w));
        out.push_str(&ctx.paint(if *loud { "warn" } else { "muted" }, said));
        out.push('\n');
    }
    out
}

/// The tools on offer: `TOOL  CLI  UNDER`, one row each.
fn tools_table(ctx: &Ctx, home: &Path, items: &[&Item]) -> String {
    let mut tools: Vec<&Tool> = Vec::new();
    for t in items.iter().map(|i| i.tool) {
        if !tools.iter().any(|x| x.id == t.id) {
            tools.push(t);
        }
    }
    let w = tools
        .iter()
        .map(|t| render::width(t.label))
        .max()
        .unwrap_or(0)
        .max(4)
        + 2;
    let cw = render::width("not on PATH") + 2;
    let mut out = ctx.paint(
        "table.label",
        &format!("{}{}UNDER", render::pad("TOOL", w), render::pad("CLI", cw)),
    );
    out.push('\n');
    for t in tools {
        out.push_str(&render::pad(t.label, w));
        out.push_str(&render::pad(
            if on_path(t.bin) {
                "on PATH"
            } else {
                "not on PATH"
            },
            cw,
        ));
        out.push_str(&ctx.paint("muted", &home.join(t.dir).display().to_string()));
        out.push('\n');
    }
    out
}

pub(super) fn list(ctx: &Ctx, home: &Home, items: &[&Item]) -> (Value, String) {
    let found: Vec<(&Item, Status)> = items.iter().map(|i| (*i, status(i, home))).collect();
    let mut out = tools_table(ctx, &home.dir, items);
    out.push('\n');
    out.push_str(&items_table(ctx, &found));
    let mut tools: Vec<Value> = Vec::new();
    for t in items.iter().map(|i| i.tool) {
        if !tools.iter().any(|v| v["id"] == t.id) {
            tools.push(
                json!({ "id": t.id, "label": t.label, "cli": t.bin, "found": on_path(t.bin) }),
            );
        }
    }
    let json = json!({
        "home": home.dir.display().to_string(),
        "tools": tools,
        "items": found.iter().map(|(i, s)| json!({ "name": i.name, "status": s.label() })).collect::<Vec<_>>(),
    });
    // Nothing on offer: no empty tables, `run` adds the install hint.
    (json, if items.is_empty() { String::new() } else { out })
}

/// The state of every item: `ITEM  STATUS  WHAT`, one row each.
pub(super) fn items_table(ctx: &Ctx, found: &[(&Item, Status)]) -> String {
    let name_w = found
        .iter()
        .map(|(i, _)| render::width(i.name))
        .max()
        .unwrap_or(0)
        + 2;
    let status_w = render::width("not installed") + 2;
    let mut out = ctx.paint(
        "table.label",
        &format!(
            "{}{}WHAT",
            render::pad("ITEM", name_w),
            render::pad("STATUS", status_w)
        ),
    );
    out.push('\n');
    for (item, st) in found {
        out.push_str(&render::pad(item.name, name_w));
        let label = render::pad(st.label(), status_w);
        out.push_str(&ctx.paint(
            if st.wants_attention() {
                "warn"
            } else {
                "muted"
            },
            &label,
        ));
        // What stands in the way says more here than what the item is.
        let what = match st {
            Status::Unreadable(why) => why,
            _ => item.what,
        };
        out.push_str(&ctx.paint("muted", what));
        out.push('\n');
    }
    out
}
