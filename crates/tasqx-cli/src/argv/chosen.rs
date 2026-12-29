//! Commands that take a filter only when their first word is one: `-tag` is a
//! part of `done project:web -tag`, and a mistake in `modify 2 -tag`.

use std::ffi::OsString;

use super::{declared_short, long_value_follows, short_takes_value, FILTER_COMMANDS};
use crate::verbs::is_filter;

const CHOOSING: [&str; 3] = ["done", "cancel", "modify"];

/// Whether the words of `name`, which stand in `rest`, are a filter.
pub(super) fn takes_a_filter(cmd: &clap::Command, name: &str, rest: &[OsString]) -> bool {
    if FILTER_COMMANDS.contains(&name) {
        return true;
    }
    let Some(sub) = cmd
        .find_subcommand(name)
        .filter(|_| CHOOSING.contains(&name))
    else {
        return false;
    };
    let mut words = rest.iter().filter_map(|word| word.to_str());
    while let Some(word) = words.next() {
        let value_follows = match word.strip_prefix("--") {
            Some("") => return false,
            Some(long) => !long.contains('=') && long_value_follows(sub, long),
            None if word.starts_with('-') => match short_in(sub, word) {
                Some(c) => word.len() == 2 && short_takes_value(sub, c),
                // `-2` can also be a slip for task 2, so that stays an error.
                None => return !word[1..].chars().all(|c| c.is_ascii_digit()),
            },
            None => return is_filter(word),
        };
        if value_follows {
            words.next();
        }
    }
    false
}

/// The short flag at the front of `word`, with its value or not: `-p` and `-pH`.
fn short_in(cmd: &clap::Command, word: &str) -> Option<char> {
    let end = word.char_indices().nth(2).map_or(word.len(), |(i, _)| i);
    declared_short(cmd, &word[..end])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_filter_in_front_makes_a_dash_a_part_of_it() {
        let mut cmd = crate::command::cli_command();
        cmd.build();
        for (line, filter) in [
            ("list -x", true),
            ("done project:web -x", true),
            ("cancel --force-claim +old -x", true),
            ("modify -p H @working -x", true),
            ("modify --due -1d project:web", true),
            ("modify 2 due:friday -x", false),
            ("modify --project a:b 2 -x", false),
            ("done -- -x", false),
            ("done -old +ready", true),
            ("cancel --yes -old", true),
            ("done -2", false),
            ("done -2fa", true),
            ("done -h2 +old", true),
            ("done -hx 2", false),
            ("done -é", true),
            ("modify -old +ready --priority L", true),
            ("modify -pH 2", false),
            ("done -h", false),
            ("tag +old -x", false),
        ] {
            let words: Vec<OsString> = line.split(' ').map(OsString::from).collect();
            let name = words[0].to_str().unwrap();
            assert_eq!(takes_a_filter(&cmd, name, &words[1..]), filter, "{line}");
        }
    }
}
