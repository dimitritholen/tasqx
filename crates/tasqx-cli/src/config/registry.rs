//! The settings themselves: one row each.

use crate::config::setting::{Choices, Home, Kind, Setting};

pub const SETTINGS: &[Setting] = &[
    Setting {
        key: "theme.name",
        home: Home::Toml,
        kind: Kind::Str,
        default: crate::theme::DEFAULT_THEME,
        env: Some("TASQX_THEME"),
        flag: Some("--theme"),
        choices: Choices::Themes,
        summary:
            "Terminal theme: a built-in (slate, slate-light, nord, gruvbox, dracula, solarized, mono) or a user file.",
    },
    Setting {
        key: "dashboard.enabled",
        home: Home::Toml,
        kind: Kind::Bool,
        // On, because the dashboard IS the new meaning of a bare `tasqx` (D58).
        // The setting exists as the escape hatch a breaking change owes its
        // users, not as an opt-in.
        default: "true",
        // The env is what a CI image needs: one line, no config file to write
        // into an image layer. It is also the reason this row exists at all —
        // the drift gate refuses a `TASQX_*` the code reads and the registry
        // does not declare.
        env: Some("TASQX_DASHBOARD"),
        flag: None,
        choices: Choices::Free,
        summary: "Open the dashboard when `tasqx` is run bare on a terminal.",
    },
    Setting {
        key: "dashboard.panels",
        home: Home::Toml,
        kind: Kind::Str,
        // Spelled out rather than "" standing for the built-in order (D58): an
        // empty string is already taken — `pick` filters it out, so `panels = ""`
        // would resolve to this very string and report its source as `default`.
        // There is deliberately no way to spell "no panels"; a dashboard nobody
        // wants is `dashboard.enabled = false`.
        default: "tasks,projects,burndown,pulse,effort,tokens,activity",
        // No TASQX_*: `dashboard.enabled` carries one because a CI image needs a
        // one-line off switch, and a panel list is not a CI concern. The env
        // drift gate only demands a row for a variable the code actually reads.
        env: None,
        flag: None,
        choices: Choices::ManyOf(&crate::tui::dashboard::model::ACCEPTED_PANEL_NAMES),
        summary: "Panels the dashboard draws; membership is visibility, position is \
                  focus and tab order.",
    },
    Setting {
        key: "dashboard.refresh",
        home: Home::Toml,
        kind: Kind::Str,
        default: "auto",
        env: None,
        flag: None,
        choices: Choices::OneOf(&["auto", "manual"]),
        summary: "Whether the dashboard re-reads on a timer, or only on `r`.",
    },
    Setting {
        key: "dashboard.window",
        home: Home::Toml,
        kind: Kind::Str,
        default: "week",
        env: None,
        flag: None,
        // Must equal `tui::dashboard::WINDOW_CHOICES`, which the `w` key cycles.
        // `the_window_vocabulary_matches_the_registry` asserts it rather than
        // trusting two lists to stay in step — the comment on that const has
        // promised this since D58 and had nothing behind it until now.
        choices: Choices::OneOf(&["week", "14d", "30d"]),
        summary: "The burndown window the dashboard opens on; `w` cycles it live.",
    },
    Setting {
        key: "tokens.enabled",
        home: Home::Toml,
        kind: Kind::Bool,
        default: "false",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary:
            "Allow the daemon to attribute AI token usage by parsing local tool transcripts.",
    },
    Setting {
        key: "otlp.enabled",
        home: Home::Toml,
        kind: Kind::Bool,
        default: "false",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary:
            "Run a local OTLP/HTTP receiver in the daemon to ingest token telemetry from AI tools.",
    },
    Setting {
        key: "otlp.port",
        home: Home::Toml,
        kind: Kind::Uint,
        default: "4318",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "TCP port the OTLP receiver binds on 127.0.0.1 (OTLP/HTTP convention: 4318).",
    },
    Setting {
        key: "board.port",
        home: Home::Toml,
        kind: Kind::Uint,
        default: "0",
        env: None,
        flag: Some("--port"),
        choices: Choices::Free,
        summary: "TCP port `tasqx board` binds on 127.0.0.1; unset (0) takes a free port each run. \
                  A fixed port also keeps the board's token between runs, so a bookmark survives.",
    },
    Setting {
        key: "daemon.idle_timeout",
        home: Home::Toml,
        kind: Kind::Minutes,
        default: "0",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "Minutes with no clients and no work after which `tasqx daemon` exits by itself; \
                  0 stays up until Ctrl-C.",
    },
    Setting {
        key: "sync.automatic",
        home: Home::Toml,
        kind: Kind::Bool,
        default: "false",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "Let a running `tasqx daemon` run `tasqx sync` by itself: shortly after a change, \
                  and every 5 minutes for what other computers sent.",
    },
    Setting {
        key: "default_project",
        home: Home::Store,
        kind: Kind::Str,
        default: "",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary:
            "Project a bare `tasqx add` files into. Lives in the store; set it with `tasqx use`.",
    },
    Setting {
        key: "mcp.add_status",
        home: Home::Toml,
        kind: Kind::Str,
        default: "pending",
        env: None,
        flag: None,
        choices: Choices::OneOf(&["pending", "triage"]),
        summary: "Status a task added over MCP takes when the call names none: `triage` holds \
                  agent proposals out of @working until `tasqx accept`.",
    },
    Setting {
        key: "tasks.stalled_after",
        home: Home::Toml,
        kind: Kind::Span,
        default: "24h",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "How long an active task may go without a note, a check, an edit or any other \
                  progress before `list`, `next` and the dashboard point it out; 0 or off never does.",
    },
    Setting {
        key: "detail.time_format",
        home: Home::Toml,
        kind: Kind::Str,
        default: "both",
        env: None,
        flag: None,
        choices: Choices::OneOf(&["iso", "relative", "both"]),
        summary: "How the task-detail view (`show`, MCP) writes timestamps and durations.",
    },
    Setting {
        key: "work.agent",
        home: Home::Toml,
        kind: Kind::Str,
        // Unset: `tasqx work` asks once, among the agents on PATH, and
        // writes the answer here (D245).
        default: "",
        env: None,
        flag: Some("--agent"),
        choices: Choices::OneOf(crate::work::AGENTS),
        summary: "The agent CLI `tasqx work` launches when `--agent` is not given; \
                  unset, it asks once and remembers.",
    },
    Setting {
        key: "work.codex_hook_hint",
        home: Home::Toml,
        kind: Kind::Bool,
        // `tasqx work` sets it false once it has said how to trust its codex
        // hook (D256).
        default: "true",
        env: None,
        flag: None,
        choices: Choices::Free,
        summary: "Whether `tasqx work` says, the next time codex skips its untrusted hook, \
                  how to trust it; it is set false once said.",
    },
];

pub fn find(key: &str) -> Option<&'static Setting> {
    SETTINGS.iter().find(|s| s.key == key)
}
