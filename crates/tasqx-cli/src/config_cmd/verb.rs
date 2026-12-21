//! `tasqx config` and its table.

use serde_json::{json, Value};

use crate::backend::{db_path, store_location, Backend, BYPASSED};
use crate::command::ConfigAction;
use crate::config_cmd::edit::run_config_edit;
use crate::config_cmd::values::{
    set_setting, setting_flag_value, setting_value, store_value, unknown_key,
};
use crate::theme::Ctx;
use crate::{config, render, CmdOutcome};

/// `flag` carries the CLI override for the setting being reported — today only
/// `--theme`. Without it `config` reports the file value while the binary
/// renders with the flag's, so the one command whose job is naming the layer
/// that won cannot see the layer that wins most.
pub(crate) fn run_config(
    be: &mut Backend,
    ctx: &Ctx,
    action: &ConfigAction,
    theme_flag: Option<&str>,
) -> CmdOutcome {
    // The flag layer applies per setting — see `setting_flag_value`.
    let flag_for = |s: &config::Setting| -> Option<&str> { setting_flag_value(s, theme_flag) };
    match action {
        ConfigAction::Edit => run_config_edit(be, ctx, theme_flag),
        ConfigAction::Path => {
            let p = config::config_path()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| "(no config directory on this platform)".to_string());
            Ok((json!({ "path": p }), format!("{p}\n")))
        }
        ConfigAction::Store => {
            // D74: through a daemon, ask it — `core.capabilities` carries the
            // store the answering engine writes to, which is the one fact D47
            // established a client cannot compute for itself. An older daemon
            // without the field degrades to the pre-D74 output, not an error.
            let daemon_store = if be.remote_socket().is_some() {
                be.call("core.capabilities", &json!({}))
                    .ok()
                    .and_then(|v| v.get("store").and_then(Value::as_str).map(str::to_string))
            } else {
                None
            };
            Ok(store_location(
                be.remote_socket(),
                daemon_store.as_deref(),
                std::env::var("TASQX_DB").is_ok_and(|v| !v.is_empty()),
                BYPASSED.get(),
                db_path(),
            ))
        }
        ConfigAction::Get { key } => {
            let s = config::find(key).ok_or_else(|| unknown_key(key))?;
            let (value, _) = setting_value(&mut |k| store_value(be, k), s, flag_for(s))?;
            // stdout stays exactly the value, unconditionally — pinned by
            // `config_get_is_silent_about_a_well_typed_value` and
            // `a_wrong_typed_value_stays_silent_outside_config` so
            // `x=$(tasqx config get key)` keeps working. The summary — the
            // same string `config list --json` already carries per row — is
            // additive JSON only, for `--json` callers (#223).
            let text = format!("{value}\n");
            Ok((
                json!({ "key": s.key, "value": value, "summary": s.summary }),
                text,
            ))
        }
        ConfigAction::Describe { key } => {
            let s = config::find(key).ok_or_else(|| unknown_key(key))?;
            let kind = match s.kind {
                config::Kind::Str => "string",
                config::Kind::Bool => "bool",
                config::Kind::Uint => "unsigned integer",
                config::Kind::Minutes => "minutes (0 = never/off)",
            };
            let text = format!(
                "{}\n  {}\n  type: {kind}, default: {}\n",
                s.key, s.summary, s.default
            );
            Ok((
                json!({
                    "key": s.key,
                    "summary": s.summary,
                    "kind": kind,
                    "default": s.default,
                }),
                text,
            ))
        }
        ConfigAction::Set { key, value } => set_setting(key, value),
        ConfigAction::Unset { key } => {
            let s = config::find(key).ok_or_else(|| unknown_key(key))?;
            let existed = config::clear_value(None, s)?;
            let text = if existed {
                format!("{} unset; now {} (default)\n", s.key, s.default)
            } else {
                format!("{} was not set\n", s.key)
            };
            Ok((json!({ "key": s.key, "removed": existed }), text))
        }
        ConfigAction::List => {
            let mut rows = Vec::new();
            for s in config::SETTINGS {
                let (value, source) = setting_value(&mut |k| store_value(be, k), s, flag_for(s))?;
                rows.push(json!({
                    "key": s.key,
                    "value": value,
                    "source": source,
                    "default": s.default,
                    "home": match s.home {
                        config::Home::Store => "store",
                        config::Home::Toml => "config.toml",
                    },
                    "summary": s.summary,
                }));
            }
            let text = render_config_table(ctx, &rows);
            Ok((json!({ "settings": rows }), text))
        }
    }
}

/// One row per setting: key, value, and which layer supplied it. The source
/// column is the point — the question behind a surprising setting is always
/// "which layer won", and a bare value cannot answer it.
pub(crate) fn render_config_table(ctx: &Ctx, rows: &[Value]) -> String {
    use crate::columns::{self, Column};

    // Widths come from the rows about to be printed (D51's rule, one table
    // over), then from the terminal (#352). They were plain `18` and `22`, and
    // both were guesses about data the renderer was holding: the registry grew
    // a `daemon.idle_timeout` (19 cells), which overflowed the key column and
    // shoved SOURCE one cell right on that row alone. That is the misalignment
    // `the_config_table_stays_aligned_when_a_value_is_not_ascii` exists to
    // catch, arriving from the column that was never suspected. Then the table
    // was sized to its content and never to the terminal, so a long value
    // wrapped the row on a narrow one.
    //
    // A key and a value are the data the reader came for, so neither is cut
    // while the terminal can hold it, and the value keeps a wide floor.
    // SOURCE is where a setting came from, which matters less than what it
    // is, and it is what goes first. `config get <key>` prints a cut value
    // whole.
    let field = |r: &Value, name: &str| r[name].as_str().unwrap_or("").to_string();
    // The empty value renders as `(unset)`, which is what has to fit.
    let shown = |r: &Value| {
        let v = field(r, "value");
        if v.is_empty() {
            "(unset)".to_string()
        } else {
            v
        }
    };
    let widest = |f: &dyn Fn(&Value) -> String, label: &str| {
        rows.iter()
            .map(|r| render::width(&f(r)))
            .max()
            .unwrap_or(0)
            .max(render::width(label))
    };
    let key_w = widest(&|r| field(r, "key"), "SETTING");
    let val_w = widest(&shown, "VALUE");
    let src_w = widest(&|r| field(r, "source"), "SOURCE");
    let w = columns::fit(
        &[
            Column::shrinks(key_w, key_w.min(12)),
            Column::shrinks(val_w, val_w.min(24)),
            Column::drops(src_w, src_w),
        ],
        ctx.cols,
    );
    let line = |cells: [(Option<&str>, String); 3]| render::row_cells(ctx, &w, &cells);

    let mut out = ctx.paint(
        "table.label",
        &line([
            (None, "SETTING".into()),
            (None, "VALUE".into()),
            (None, "SOURCE".into()),
        ]),
    );
    out.push('\n');
    for r in rows {
        // `render::cell` measures terminal CELLS, not chars, so a value
        // carrying CJK or an emoji — an editor path, a project name — does
        // not shove the SOURCE column sideways.
        out.push_str(&line([
            (None, field(r, "key")),
            (None, shown(r)),
            (Some("muted"), field(r, "source")),
        ]));
        out.push('\n');
    }
    out
}
