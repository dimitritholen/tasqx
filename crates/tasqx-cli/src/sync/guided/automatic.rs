//! The last question of a setup and of a join: automatic sync (D366).

use super::Dialogue;
use crate::sync::automatic::about_the_environment;
use crate::sync::layout::row;
use crate::sync::person::Key;

/// Where it works, for whoever is about to turn it on.
pub(in crate::sync) const NEEDS_THE_DAEMON: &str =
    "It works only while `tasqx daemon` runs. You start that yourself and leave it running: no \
     other command does it for you, and the desktop app does not either.";

impl Dialogue<'_> {
    /// Whether this computer syncs by itself from now on. `in_shell`: what of
    /// the connection only this shell knows. The setup is done and stays, so
    /// Esc is a no and cancels nothing.
    pub(in crate::sync) fn syncs_by_itself(&mut self, in_shell: &[&str]) -> bool {
        self.heading("Sync by itself from now on?");
        self.prose(
            "The tasqx daemon can run `tasqx sync` for you: shortly after a change, and every 5 \
             minutes for what your other computers sent.",
        );
        self.prose(NEEDS_THE_DAEMON);
        if !in_shell.is_empty() {
            self.prose(&about_the_environment(in_shell));
        }
        self.rows(&[
            row("y", "Yes, sync by itself"),
            row("enter", "No, I run `tasqx sync` myself"),
        ]);
        let answer = self
            .person
            .key(&[Key::Char('y'), Key::Char('n'), Key::Enter]);
        matches!(answer, Ok(Key::Char('y')))
    }

    pub(in crate::sync) fn will_sync_by_itself(&mut self) {
        self.prose(
            "Automatic sync is on. Start `tasqx daemon` if it does not run yet. `tasqx sync \
             --status` shows how it goes, and `tasqx config set sync.automatic false` turns it \
             off.",
        );
    }

    pub(in crate::sync) fn will_not_sync_by_itself(&mut self) {
        self.prose(
            "Automatic sync stays off. `tasqx config set sync.automatic true` turns it on later.",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{plain, Does, Script};
    use super::*;
    use crate::render::width;
    use crate::sync::automatic::only_in_the_environment;
    use crate::sync::connector::R2_SECRET_ENV;

    fn asked(does: Vec<Does>, in_shell: &[&str]) -> (bool, String) {
        let mut person = Script::new(does);
        let mut dialogue = Dialogue {
            person: &mut person,
            ctx: &plain(56),
        };
        let on = dialogue.syncs_by_itself(in_shell);
        dialogue.will_sync_by_itself();
        dialogue.will_not_sync_by_itself();
        (on, person.said)
    }

    fn words(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn only_y_turns_it_on_and_esc_is_a_no() {
        let answer = |key| asked(vec![Does::Press(key)], &[]).0;
        assert!(answer(Key::Char('y')));
        assert!(!answer(Key::Enter));
        assert!(!answer(Key::Char('n')));
        assert!(!asked(vec![], &[]).0, "Esc");
    }

    #[test]
    fn the_question_says_that_it_needs_the_daemon_and_fits_in_56_columns() {
        let (_, said) = asked(vec![], &["TASQX_R2_SECRET_ACCESS_KEY", "TASQX_R2_ENDPOINT"]);
        assert!(words(&said).contains(NEEDS_THE_DAEMON), "{said}");
        for line in said.lines() {
            assert!(width(line) <= 56, "{line:?}");
            assert_eq!(line.trim_end(), line, "trailing spaces: {line:?}");
        }
    }

    #[test]
    fn a_secret_that_only_the_shell_has_is_named_and_never_shown() {
        let env = |name: &str| (name == R2_SECRET_ENV).then(|| "hush".to_string());
        assert!(only_in_the_environment("dir", &env).is_empty());
        assert!(only_in_the_environment("r2", &|_| Some(" ".into())).is_empty());
        let names = only_in_the_environment("r2", &env);
        assert_eq!(names, [R2_SECRET_ENV]);
        let (_, said) = asked(vec![], &names);
        assert!(words(&said).contains("is set in this shell"), "{said}");
        assert!(!said.contains("hush"), "{said}");
        assert!(!asked(vec![], &[]).1.contains("this shell"));
    }
}
