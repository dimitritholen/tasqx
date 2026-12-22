//! The questions about the passphrase: the one a copy has, or one for a new copy.

use tasqx_core::ApiError;

use super::{Before, Dialogue};
use crate::render::width;
use crate::sync::layout::{self, row, Row};
use crate::sync::person::Key;
use crate::sync::secret_screen::{Size, View};
use crate::sync::word_passphrase::propose;
use crate::theme::{Caps, Ctx};

impl Dialogue<'_> {
    /// Whether the remote holds a copy, which has a passphrase already.
    pub(in crate::sync) fn holds_a_copy(&mut self, before: &Before) -> Result<bool, ApiError> {
        match before {
            Before::Nothing => Ok(false),
            Before::Copy(_) => Ok(true),
            Before::Unknown => self.is_there_a_copy(),
        }
    }

    fn is_there_a_copy(&mut self) -> Result<bool, ApiError> {
        self.heading("Is there already a tasqx copy, from this or another computer?");
        self.rows(&[
            Row::with("y", "Yes", "type its passphrase"),
            Row::with("n", "No", "make a new passphrase"),
            row("esc", "Cancel"),
        ]);
        Ok(self.person.key(&[Key::Char('y'), Key::Char('n')])? == Key::Char('y'))
    }

    /// The passphrase of a copy that it cannot be tried on, twice as
    /// [`AskTwice`](crate::sync::answers::AskTwice) wants it.
    pub(in crate::sync) fn passphrase_of_the_copy(&mut self) -> Result<(String, String), ApiError> {
        self.heading("Type the passphrase of the copy that is there");
        self.prose(
            "Setup changes nothing in that copy. With another passphrase tasqx cannot \
             read it, and `tasqx sync` then stops and changes nothing.",
        );
        self.person.passphrase_twice()
    }

    /// The passphrase of a new copy, twice: the one proposed, or their own. The
    /// words are on a page of their own, which the terminal does not keep.
    pub(in crate::sync) fn new_passphrase(&mut self) -> Result<(String, String), ApiError> {
        let proposed = propose()?;
        let ctx = self.ctx;
        let page = |size| proposal(ctx, &proposed, size);
        let offered = [Key::Enter, Key::Char('o')];
        match self.person.key_on_a_page(&page, &offered)? {
            Some(Key::Enter) => Ok((proposed.clone(), proposed.clone())),
            Some(Key::Char(_)) => self.own_passphrase(),
            None => {
                self.prose(
                    "This terminal may keep all that it shows, so tasqx proposes no passphrase \
                     here.",
                );
                self.own_passphrase()
            }
        }
    }

    fn own_passphrase(&mut self) -> Result<(String, String), ApiError> {
        self.heading("Your sync passphrase");
        self.prose(
            "Type one of several words, and keep it somewhere else than on this computer. \
             Without it nobody can read the copy.",
        );
        self.person.passphrase_twice()
    }

    /// What is left to do once a new copy is set up.
    pub(in crate::sync) fn is_set_up(&mut self) {
        self.heading("A new sync passphrase is set");
        self.prose(
            "tasqx does not show it again. Run `tasqx sync` on this computer now. Set up your \
             other computers once that copy has arrived there, and type this same passphrase.",
        );
    }

    /// The copy that the passphrase was tried on is another one now.
    pub(in crate::sync) fn the_copy_has_changed(&mut self) {
        self.heading("The copy that is there has just changed");
        self.prose("The passphrase you typed does not open it any more. Nothing was changed.");
    }

    /// Another computer was first, so its passphrase is the one.
    pub(in crate::sync) fn a_copy_came_in(&mut self) {
        self.heading("The copy of another computer has just arrived");
        self.prose("It has a passphrase already, so the new one is not used.");
    }
}

/// The page with the proposed `words`, laid out for a window of `size`: with
/// blank lines, without them, or not at all. A part of it is never shown,
/// because a passphrase that was not read whole locks its owner out.
pub(super) fn proposal(ctx: &Ctx, words: &str, size: Size) -> View {
    let of_width = |caps| Ctx {
        theme: ctx.theme.clone(),
        caps,
        cols: usize::from(size.0).min(Ctx::MAX_COLS),
        time_format: ctx.time_format,
    };
    let shown = of_width(ctx.caps);
    let page = page(&shown, words);
    // Measured without its colours, which take no room.
    let plain = self::page(&of_width(Caps::PLAIN), words);
    if plain.lines().all(|line| width(line) <= size.0.into()) {
        let close: String = page.split_inclusive('\n').filter(|l| *l != "\n").collect();
        for text in [page, close] {
            if text.trim_end().lines().count() <= size.1.into() {
                return View { text, whole: true };
            }
        }
    }
    let text = layout::prose(
        &shown,
        "Make this window larger. It is too small for the new passphrase.",
    ) + &layout::rows(&shown, &[row("o", "Type my own"), row("esc", "Cancel")]);
    let lines = text.lines().filter(|line| !line.is_empty());
    View {
        text: lines.take(size.1.into()).collect::<Vec<_>>().join("\n"),
        whole: false,
    }
}

fn page(ctx: &Ctx, words: &str) -> String {
    layout::heading(ctx, "Your sync passphrase")
        + &layout::strong(ctx, words)
        + &layout::prose(
            ctx,
            "Write these six words down now, with a space between each, and keep them \
             somewhere else than on this computer. The copy is encrypted with them: \
             without them nobody can read it, and your other computers need them too. \
             tasqx shows them only here, and only now.",
        )
        + &layout::rows(
            ctx,
            &[
                row("enter", "Use this passphrase"),
                row("o", "Type my own"),
                row("esc", "Cancel"),
            ],
        )
}
