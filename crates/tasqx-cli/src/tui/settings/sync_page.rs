//! What the settings screen says of sync: the Sync line, the connector list,
//! the connect form and the disconnect question.

use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};

use super::screen::{words, Listing, Look};
use super::sync::{has_key, SyncField, SyncForm, SyncInfo};
use crate::columns;
use crate::render;
use crate::tui::notes::wrap_body;
use crate::tui::task_row::Ground;

pub(super) const SYNC_LABEL: &str = "SYNC  ";

/// The Sync line's words: the connector, when this store last synced through
/// it, what is wrong with the setup, and the version — the facts `tasqx sync
/// --status` reports. It carries its own label and stands apart from the
/// list, because it is not a setting and has keys of its own (`c`, `s`, `d`).
/// Facts go from the right until the line fits in `room`.
pub(super) fn sync_facts(sync: &SyncInfo, room: usize, mid: &str, unicode: bool) -> String {
    let mut facts: Vec<String> = Vec::new();
    match (&sync.connector, &sync.problem) {
        (None, None) if sync.key_left => facts.extend([
            "saved passphrase left".to_string(),
            "d removes it".to_string(),
        ]),
        (None, None) => facts.extend(["not set up".to_string(), "c connects".to_string()]),
        (None, Some(why)) => facts.push(format!("unreadable: {why}")),
        (Some(name), problem) => {
            facts.push(name.clone());
            // Before the date: it is what keeps the next sync from working.
            if problem.is_some() {
                facts.push("passphrase unreadable".to_string());
            } else if !sync.encrypted {
                facts.push("no passphrase saved".to_string());
            }
            facts.push(last_sync(sync));
            if let Some(v) = &sync.version {
                facts.push(format!("version {v}"));
            }
            if let Some(why) = problem {
                facts.push(why.clone());
            }
        }
    }
    while facts.len() > 1 && render::width(&facts.join(mid)) > room {
        facts.pop();
    }
    render::truncate(&facts.join(mid), room, unicode)
}

fn last_sync(sync: &SyncInfo) -> String {
    match &sync.synced_relative {
        Some(when) => format!("synced {when}"),
        None => "never synced".to_string(),
    }
}

/// What a connector is for and what it will ask, before it is asked: the
/// protocol's `describe` names a connector's fields and not its purpose
/// (D198), so the two tasqx ships are described here and any other says only
/// what is known about it.
pub(super) fn connector_purpose(name: &str) -> (String, String) {
    match name {
        "dir" => (
            "Keeps encrypted snapshots in a folder every machine can reach: a network share, \
             or one that Dropbox, iCloud Drive or Syncthing keeps in step."
                .to_string(),
            "Asks for the folder, then a sync passphrase, twice.".to_string(),
        ),
        "r2" => (
            "Keeps encrypted snapshots in a Cloudflare R2 bucket you have created.".to_string(),
            "Asks for the account, the bucket and an R2 API token, then a sync passphrase, twice."
                .to_string(),
        ),
        _ => (
            format!("tasqx-remote-{name}, a connector that does not come with tasqx."),
            "Enter asks it what it needs; nothing is saved yet.".to_string(),
        ),
    }
}

/// What connecting `name` does to a store that already syncs (one remote per
/// store, D201).
pub(super) fn replaces(sync: &SyncInfo, name: &str) -> Option<String> {
    let now = sync.connector.as_deref()?;
    Some(if now == name {
        format!(
            "This store already syncs through {name}. Connecting again replaces its settings \
             and the saved passphrase."
        )
    } else {
        format!("This store syncs through {now} now. Connecting {name} takes its place.")
    })
}

/// The connectors found on PATH, the highlighted one saying what it is for.
pub(super) fn connector_list(
    sync: &SyncInfo,
    names: &[String],
    cursor: usize,
    width: u16,
    look: &Look,
) -> Listing {
    let mut list = Listing::new();
    list.push(
        vec![Span::styled(
            "   CONNECTORS ON PATH",
            (look.sty)("table.label"),
        )],
        Ground::Plain,
    );
    for (i, name) in names.iter().enumerate() {
        let on = i == cursor;
        let first = list.begin();
        list.push(
            vec![
                Span::raw(" "),
                Span::styled(look.marker(on), (look.sty)("accent")),
                Span::styled(
                    name.clone(),
                    if on { look.chosen } else { Style::default() },
                ),
            ],
            if on { Ground::Selected } else { Ground::Plain },
        );
        if on {
            let (what, asks) = connector_purpose(name);
            list.explain(&what, 5, width, look);
            list.explain(&asks, 5, width, look);
            if let Some(note) = replaces(sync, name) {
                list.explain(&note, 5, width, look);
            }
            list.mark = first;
            list.entry = first..list.lines.len();
        }
    }
    list
}

/// The help for the field under the cursor, and where to read more: what the
/// terminal prompt (`sync setup`'s own `ask`) prints ahead of the label.
fn field_help(form: &SyncForm) -> String {
    match form.fields.get(form.cursor) {
        Some(SyncField {
            help,
            help_url: Some(url),
            ..
        }) => format!("{help}\nRead more: {url}"),
        Some(f) => f.help.clone(),
        None if form.cursor == form.fields.len() => {
            "Encrypts every snapshot before it leaves this machine. Every machine on this \
             remote needs the same one; it is saved beside the store."
                .to_string()
        }
        None => "The same passphrase once more, so a typo is caught here.".to_string(),
    }
}

/// The connect form: every field in one column, a caret in the focused one
/// and its help underneath.
pub(super) fn form_list(form: &SyncForm, width: u16, look: &Look) -> Listing {
    let mask = if look.unicode { "•" } else { "*" };
    let caret = if look.unicode { "▏" } else { "_" };
    let label_w = (0..form.len())
        .map(|i| render::width(form.label(i)))
        .max()
        .unwrap_or(0)
        // A connector names its own fields; one long name must not push the
        // values off the screen.
        .min(width as usize / 2);
    // Margin, marker, label, gap; then the value, a caret and a margin.
    let room = (width as usize).saturating_sub(3 + label_w + columns::GAP + 2);
    let mut list = Listing::new();
    for i in 0..form.len() {
        let on = i == form.cursor;
        let first = list.begin();
        let typed = if form.is_secret(i) {
            mask.repeat(form.value(i).chars().count())
        } else {
            form.value(i).to_string()
        };
        // The end of a long value: where the typing is, and the folder a path
        // names.
        let mut value = render::tail_fit(&typed, room, look.unicode);
        if on {
            value.push_str(caret);
        }
        let label = render::truncate(form.label(i), label_w, look.unicode);
        list.push(
            vec![
                Span::raw(" "),
                Span::styled(look.marker(on), (look.sty)("accent")),
                Span::styled(
                    render::pad(&label, label_w + columns::GAP),
                    if on {
                        look.chosen
                    } else {
                        (look.sty)("project")
                    },
                ),
                Span::styled(value, if on { look.chosen } else { Style::default() }),
            ],
            if on { Ground::Selected } else { Ground::Plain },
        );
        if let Some(e) = form.error.as_deref().filter(|_| form.error_at == Some(i)) {
            list.explain_in((look.sty)("warn"), e, 5, width, look);
        }
        if on {
            if !form.is_secret(i) && render::width(&typed) > room {
                list.explain(&format!("Value: {typed}"), 5, width, look);
            }
            list.explain(&field_help(form), 5, width, look);
            list.mark = first;
            list.entry = first..list.lines.len();
        }
    }
    list
}

/// What disconnecting does, as `config_cmd::disconnect_sync` does it: it
/// removes `<store>.sync.json` and `<store>.sync.key` and resolves no
/// connector. So the remote keeps its snapshots, and the connector keeps what
/// `configure` had it save: its state directory (`remotes/<name>/`) and, for
/// `r2`, the secret in the OS keyring. What that is, and where the snapshots
/// are, tasqx knows of the two connectors it ships. The protocol (D198) has no
/// verb that says either, so of any other connector the question says that.
fn confirm_body(sync: &SyncInfo) -> Vec<(&'static str, String)> {
    let remote = (
        "Remote",
        "not touched: every snapshot in it stays".to_string(),
    );
    let Some(name) = sync.connector.as_deref() else {
        return vec![
            (
                "Removes",
                "the saved passphrase of a connection that is gone, and nothing else".to_string(),
            ),
            remote,
            ("Keeps", "your tasks".to_string()),
        ];
    };
    let mut connected = format!("{name}, {}", last_sync(sync));
    if let Some(v) = &sync.version {
        connected.push_str(&format!(" (version {v})"));
    }
    let target = match (&sync.target, name) {
        (Some(target), _) => target.clone(),
        (None, "dir" | "r2") => format!("not known: the settings of {name} cannot be read"),
        (None, _) => format!("not known: the {name} connector does not tell tasqx"),
    };
    let removes = if has_key(sync) {
        "this store's sync record and its saved passphrase"
    } else {
        "this store's sync record; no passphrase is saved"
    };
    let keeps = match name {
        "dir" => "your tasks, and on this machine the folder setting of the dir connector".into(),
        "r2" => "your tasks, and on this machine the settings of the r2 connector and, if it \
                 saved one, the Secret Access Key in the OS keyring"
            .into(),
        _ => format!(
            "your tasks, and what the {name} connector saved on this machine, which can \
             include a credential"
        ),
    };
    vec![
        ("Connected", connected),
        ("Target", target),
        ("Removes", removes.to_string()),
        remote,
        ("Keeps", keeps),
    ]
}

/// The disconnect question, line by line. Its blank lines go when the window
/// is short; what still does not fit is scrolled, and answered only once all
/// of it was on screen ([`Question`]).
pub(super) fn question_list(sync: &SyncInfo, width: u16, height: usize, look: &Look) -> Listing {
    const LABEL_W: usize = 9 + columns::GAP;
    let room = (width as usize).saturating_sub(4);
    let plain = Style::default();
    let warn = (look.sty)("warn").patch(if look.chosen.add_modifier.contains(Modifier::BOLD) {
        plain.add_modifier(Modifier::BOLD)
    } else {
        plain
    });
    let asked = match &sync.connector {
        Some(name) => format!("Disconnect this store from {name}?"),
        None => "Remove the saved passphrase?".to_string(),
    };
    let mut lines = words(wrap_body(&asked, room), warn);
    lines.push(Line::raw(""));
    for (label, text) in confirm_body(sync) {
        for (n, text) in wrap_body(&text, room.saturating_sub(LABEL_W))
            .into_iter()
            .enumerate()
        {
            let label = if n == 0 { label } else { "" };
            lines.push(Line::from(vec![
                Span::raw("   "),
                Span::styled(render::pad(label, LABEL_W), (look.sty)("table.label")),
                Span::styled(text, plain),
            ]));
        }
    }
    if has_key(sync) {
        lines.push(Line::raw(""));
        lines.extend(words(
            wrap_body(
                "The snapshots open only with this passphrase. Be sure you know it before it is \
                 removed here.",
                room,
            ),
            plain,
        ));
    }
    if lines.len() > height {
        lines.retain(|l| l.width() > 0);
    }
    let mut list = Listing::new();
    for line in lines {
        list.begin();
        list.lines.push((line, Ground::Plain));
    }
    list
}

#[cfg(test)]
mod tests;
