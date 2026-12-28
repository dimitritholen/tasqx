//! A store that takes its time, on the clock of the keys.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use tasqx_core::ApiError;

use super::Script;
use crate::backend::Backend;

/// More marks than any script here needs: a loop that reads this many has
/// stopped taking keys, and would never end.
const TOO_MANY: usize = 20;

/// Keys whose clock also runs while the store is read. Every read of the mark
/// takes `each`, and fails when `down` says so.
#[derive(Clone)]
pub(crate) struct Slow {
    keys: Rc<RefCell<Script>>,
    spent: Rc<Cell<Duration>>,
    marks: Rc<Cell<usize>>,
    /// Whether the store does not answer now.
    pub(crate) down: Rc<Cell<bool>>,
}

impl Slow {
    /// `keys` over `be`, whose marks take `each` from now on.
    pub(crate) fn over(mut be: Backend, each: Duration, keys: Script) -> (Self, Backend) {
        let slow = Slow {
            keys: Rc::new(RefCell::new(keys)),
            spent: Rc::default(),
            marks: Rc::default(),
            down: Rc::default(),
        };
        let store = slow.clone();
        let played = Backend::Played(Box::new(move |method, params| {
            if method == "event.list" {
                store.marks.set(store.marks.get() + 1);
                assert!(store.marks() < TOO_MANY, "the loop takes no keys any more");
                store.spent.set(store.spent.get() + each);
                if store.down.get() {
                    return Err(ApiError::internal("the store is busy"));
                }
            }
            be.call(method, params)
        }));
        (slow, played)
    }

    /// The keys that come next.
    pub(crate) fn then(&self, keys: Script) {
        self.spent.set(Duration::ZERO);
        *self.keys.borrow_mut() = keys;
    }

    /// How often the mark was read.
    pub(crate) fn marks(&self) -> usize {
        self.marks.get()
    }
}

impl crate::tui::Input for Slow {
    fn next(
        &mut self,
        timeout: Option<Duration>,
    ) -> std::io::Result<Option<ratatui::crossterm::event::Event>> {
        self.keys.borrow_mut().next(timeout)
    }

    fn now(&self) -> Instant {
        self.keys.borrow().now() + self.spent.get()
    }
}
