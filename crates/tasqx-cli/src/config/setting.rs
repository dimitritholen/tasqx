//! What a setting is: its home, its kind, the values it takes.

/// Which config store owns a key.
///
/// tasqx deliberately has two. D21 put `default_project` in the store's own
/// `config` table because it names a row in *this store's* `projects` table
/// and is meaningless against a different `TASQX_DB`; putting it in
/// `config.toml` too would buy a precedence rule and a class of bug where
/// config names a project the store has never heard of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Home {
    /// `config.toml` — per machine, best-effort, unvalidated.
    Toml,
    /// The store's `config` table — per store, validated, transactional, and
    /// recorded in the event log. Read-only through `tasqx config`.
    Store,
}

/// The value type a setting holds, and how a typed string is validated.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Str,
    Bool,
    /// An unsigned integer in the TCP-port range `1..=65535`. Introduced for
    /// `otlp.port` (#18); a value outside the range is a type mismatch and falls
    /// to the default, exactly like a bool written as a quoted string.
    Uint,
    /// A count of minutes in `0..=MAX_TIMEOUT_MINUTES`, where **`0` means off**.
    ///
    /// Separate from [`Kind::Uint`] for the sake of that zero: a port of 0 asks
    /// the OS to pick one and is refused, while a timeout of 0 is the disabled
    /// state and is the DEFAULT of the only setting with this kind
    /// (`daemon.idle_timeout`, D5). One range check cannot serve both, and
    /// widening `Uint` to admit 0 would make `otlp.port = 0` a value the writer
    /// accepts and the listener then binds to an arbitrary port.
    Minutes,
    /// A length of time in the words an estimate takes (`24h`, `2d`, `90m`), or
    /// `0` or `off` for none (D359). A string in the file; a bare `0` is read
    /// too, because that is how the other settings spell off.
    Span,
}

/// Upper bound for a [`Kind::Minutes`] setting: 24 hours.
///
/// Not a technical limit — a longer timeout is `0` with extra steps, since a
/// daemon that only leaves after a week is one nobody will ever observe
/// leaving. The bound exists so a fat-fingered `1440000` is refused at the
/// point of writing instead of quietly meaning "never".
pub const MAX_TIMEOUT_MINUTES: i64 = 24 * 60;

/// Whether a setting has a closed set of acceptable values that an interactive
/// picker can offer, and where that set comes from.
///
/// The registry names the *source* rather than the values because the theme
/// list is a filesystem question (built-ins plus `themes/*.toml`) and this
/// module must stay free of that lookup. Without this field the settings TUI
/// would have had to test `key == "theme.name"` to decide whether Enter opens a
/// picker — a hardcoded key in a second place, which is exactly the
/// parallel-list problem this registry exists to remove.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Choices {
    /// Any string the validator accepts. An editor offers no list.
    Free,
    /// The installed themes: the built-ins plus the user's theme files.
    Themes,
    /// A closed vocabulary. Unlike `Free` and `Themes`, this one is ENFORCED at
    /// write time rather than merely offered by an editor: the values are right
    /// here, so nothing outside this module has to be asked. Without that, a
    /// typo is persisted and then read as the default on every run — a write
    /// that answers `ok` and changes nothing.
    OneOf(&'static [&'static str]),
    /// An ORDERED, non-empty comma list drawn from a closed vocabulary.
    ///
    /// Enforced at write time for `OneOf`'s reason, plus two rules a single
    /// value cannot break: a name may not repeat, because position carries
    /// meaning and a thing has one position; and the list may not be empty,
    /// because "show nothing" is a different setting saying so.
    ManyOf(&'static [&'static str]),
}

/// One setting. The `[section] key` form in `config.toml` is derived by
/// splitting `key` on its single dot.
pub struct Setting {
    pub key: &'static str,
    pub home: Home,
    pub kind: Kind,
    pub default: &'static str,
    /// The `TASQX_*` variable that overrides the file, if any.
    pub env: Option<&'static str>,
    /// The CLI flag that overrides everything, if any.
    pub flag: Option<&'static str>,
    /// Where an interactive editor gets the list of acceptable values, if any.
    pub choices: Choices,
    pub summary: &'static str,
}

impl Setting {
    /// The `[section]` and key halves of a dotted name.
    ///
    /// Only meaningful for a `Home::Toml` setting, and only those may call it:
    /// a store-homed key has no section because it never reaches a TOML
    /// document. `default_project` is one such key today, and it carries no
    /// dot, so calling this on it panics. The old message — "every SETTINGS key
    /// is section.name" — asserted an invariant of the registry that the
    /// registry does not have; what actually holds the panic off is that all
    /// four call sites are Toml-only paths. Say that, so the next caller knows
    /// which half of the registry it may hand in.
    pub fn parts(&self) -> (&'static str, &'static str) {
        self.key.split_once('.').unwrap_or_else(|| {
            panic!(
                "`{}` is not a dotted name — `parts()` is for Home::Toml settings, \
                 and a store-homed key has no `[section]` to belong to",
                self.key
            )
        })
    }
}

impl Kind {
    /// The declared type, named the way a TOML author would name it. Used only
    /// in the mismatch warning, so it must match `value::type_str`'s
    /// vocabulary — a user comparing "expected boolean, found string" against
    /// their file should not have to translate Rust's spelling.
    pub(super) fn type_str(self) -> &'static str {
        match self {
            Kind::Str | Kind::Span => "string",
            Kind::Bool => "boolean",
            Kind::Uint | Kind::Minutes => "integer",
        }
    }

    /// The kind in the words `config describe` prints.
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Kind::Str => "string",
            Kind::Bool => "bool",
            Kind::Uint => "unsigned integer",
            Kind::Minutes => "minutes (0 = never/off)",
            Kind::Span => "duration (24h, 2d; 0 or off = never)",
        }
    }
}
