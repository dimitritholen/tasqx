use clap::Parser;

use crate::argv;
use crate::command::{Cli, Command};
use crate::entry::unescape_filter_tail;

/// Both halves of the argv escape pair, over the SAME registry.
///
/// `argv::FILTER_COMMANDS` decides which commands get their `-tag` tokens
/// hidden from clap; `unescape_filter_tail` decides which get them back.
/// Until this guard existed only the first half was checked, and `pick`
/// shipped in the first list and not the second: `tasqx pick -api` reached
/// `task.list` with the filter string `"\u{1}api"`, so the user got either a
/// parse error for a token they never typed or `no_candidates` quoting a
/// control byte back at them, while `tasqx list -api` worked on the same
/// store. C7's exact class, the third time it has leaked in this cluster.
///
/// Driven through the REAL pre-pass, the REAL clap parse and the REAL
/// restore function, for every name the registry holds — a test that built
/// the escaped token itself, or listed the commands again here, would agree
/// with a broken half by construction.
#[test]
fn every_filter_command_gets_its_dashes_back() {
    for name in argv::FILTER_COMMANDS {
        let raw = ["tasqx", name, "-needs"].map(std::ffi::OsString::from);
        let pre = argv::prepass(raw);
        assert!(
            pre.filter_command,
            "`{name}` is registered but the pre-pass did not treat it as filter-taking"
        );
        let mut cli =
            Cli::try_parse_from(pre.argv).unwrap_or_else(|e| panic!("`{name} -needs`: {e}"));

        // Before: the token must actually carry the sentinel, or this
        // command is not hyphen-tolerant at all and the assertion below
        // would pass for the wrong reason.
        let before = cli
            .command
            .as_mut()
            .and_then(Command::filter_tail_mut)
            .unwrap_or_else(|| {
                panic!(
                    "`{name}` is in FILTER_COMMANDS but `filter_tail_mut` returns None, so \
                     nothing restores the dash the pre-pass hid"
                )
            })
            .clone();
        assert_eq!(
            before,
            [format!("{}needs", '\u{1}')],
            "`{name} -needs` was not escaped by the pre-pass"
        );

        unescape_filter_tail(&mut cli);
        let after = cli
            .command
            .as_mut()
            .and_then(Command::filter_tail_mut)
            .expect("the same tail as above")
            .clone();
        assert_eq!(
            after,
            ["-needs"],
            "`{name} -needs` reached the filter with the argv sentinel still in it"
        );
    }
}
