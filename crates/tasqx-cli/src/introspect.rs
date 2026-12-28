//! What the integration tests under `tests/` ask the CLI about itself: its verbs,
//! fields and panels, and whether a documented command line parses.

use clap::error::ErrorKind;

use crate::command::{cli_command, Add, Cli, Command, Modify};
use crate::{argv, sugar, tui, CLEARABLE};

/// Every subcommand clap knows, derived from the parser rather than listed, so
/// a new command joins the `--json` contract guard on the day it is added (D30).
pub fn subcommand_names() -> Vec<String> {
    use clap::CommandFactory;
    Cli::command()
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect()
}

/// The fields `modify --clear` accepts, derived from the parser's own list.
///
/// Exported for the same reason [`subcommand_names`] is. `CLEARABLE` is
/// private and `tests/` is a separate crate, so a wiki page restating the set
/// could not be bound to it from there — and it drifted exactly that way,
/// listing eight of the nine.
pub fn clearable_fields() -> Vec<&'static str> {
    CLEARABLE.to_vec()
}

/// The dashboard panels a reader can ask for, in the built-in order.
///
/// The roster D80 left: prose that counts panels must count these.
pub fn dashboard_panel_names() -> Vec<&'static str> {
    tui::dashboard::model::PANEL_NAMES.to_vec()
}

/// The panels `tasqx --json dashboard` writes a payload for.
///
/// Deliberately separate from [`dashboard_panel_names`]: the screen's roster
/// and the document's are different tables and different lengths, and prose
/// that counts "panels" has to say which one it means. Pinning the `--json`
/// sentence to the screen's roster was the second wrong number that claim had.
pub fn dashboard_json_panel_names() -> Vec<&'static str> {
    tui::dashboard::json::PAYLOAD_PANELS.to_vec()
}

/// The panel names D80 retired, every one of which now resolves to `tasks`.
///
/// Exported so prose cannot go on describing one of them as a panel that
/// ships. Three documents were still sending readers to look for BLOCKED.
pub fn retired_dashboard_panel_names() -> Vec<&'static str> {
    tui::dashboard::model::RETIRED_PANEL_NAMES.to_vec()
}

/// Every `tasqx memory` subcommand clap knows, derived like [`subcommand_names`].
///
/// The wiki documented five of the seven: `list` (a whole screen) and
/// `update` (the non-destructive correction path) appeared on no page.
pub fn memory_subcommand_names() -> Vec<String> {
    use clap::CommandFactory;
    Cli::command()
        .find_subcommand("memory")
        .expect("clap has a `memory` subcommand")
        .get_subcommands()
        .map(|c| c.get_name().to_string())
        .collect()
}

/// Parse `argv` (program name first) exactly as [`crate::run`] does, and execute
/// nothing: the docs drift gate (`tests/wiki/doc_commands.rs`, #705) runs every `tasqx …`
/// line in the wiki and the guides through it.
///
/// The same `argv::prepass` and `cli_command` the binary uses, so a renamed
/// verb or flag fails here the day it fails for a reader. `-h`/`--version`
/// count as parsing. `add`/`modify` words then go through the sugar parser in
/// the `Modify` context for both verbs: `add` only warns on a word shaped like
/// an unknown `key:value`, and a doc that shows a retired key must fail, not
/// warn. A sugar refusal comes back as a `ValueValidation` clap error so the
/// caller judges one error type.
pub fn parse_argv(argv: &[String]) -> Result<(), clap::Error> {
    use clap::FromArgMatches;
    let command = cli_command();
    let pre = argv::prepass_with(command.clone(), argv.iter().map(std::ffi::OsString::from));
    let cli = match command
        .try_get_matches_from(pre.argv)
        .and_then(|m| Cli::from_arg_matches(&m))
    {
        Ok(cli) => cli,
        Err(e) if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) => {
            return Ok(())
        }
        Err(e) => return Err(e),
    };
    let words = match cli.command {
        Some(Command::Add(Add { title, .. })) => title,
        // Tasks at the front are no title, as `run_modify` reads them.
        Some(Command::Modify(Modify { r#ref, .. })) if !crate::verbs::is_task(&r#ref) => {
            return Ok(());
        }
        Some(Command::Modify(Modify { mut rest, .. })) => {
            rest.split_off(crate::verbs::tasks_in_front(&rest))
        }
        _ => return Ok(()),
    };
    sugar::parse_add(
        &words,
        sugar::AddFlags::default(),
        sugar::ParseContext::Modify,
    )
    .map(|_| ())
    .map_err(|e| clap::Error::raw(ErrorKind::ValueValidation, e.message))
}
