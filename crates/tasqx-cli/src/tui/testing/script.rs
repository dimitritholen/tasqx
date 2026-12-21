//! Keys on a clock that only the script moves.

use std::collections::VecDeque;
use std::io;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

/// Events after a delay each, on a clock that only the script moves. A
/// wait shorter than the next delay runs out (`None`) and moves the clock
/// by the wait; the end of the script is an error, so a loop that never
/// leaves fails the test instead of hanging it.
pub(crate) struct Script {
    events: VecDeque<(Duration, Event)>,
    start: Instant,
    at: Duration,
    /// What [`crate::tui::Input::windows_console`] answers.
    pub(crate) windows_console: bool,
}

impl Script {
    pub(crate) fn new() -> Self {
        Script {
            events: VecDeque::new(),
            start: Instant::now(),
            at: Duration::ZERO,
            windows_console: false,
        }
    }

    /// `event` arriving `after` the previous one.
    pub(crate) fn event(mut self, after: Duration, event: Event) -> Self {
        self.events.push_back((after, event));
        self
    }

    /// `key` pressed `after` the previous event.
    pub(crate) fn key(mut self, after: Duration, key: KeyCode) -> Self {
        self.events
            .push_back((after, Event::Key(KeyEvent::new(key, KeyModifiers::NONE))));
        self
    }

    /// `c` typed with no delay.
    pub(crate) fn ch(self, c: char) -> Self {
        self.key(Duration::ZERO, KeyCode::Char(c))
    }

    /// `key` pressed `after` the previous event and let go 60 ms later,
    /// as a finger does on a terminal that reports releases.
    pub(crate) fn tap(self, after: Duration, key: KeyCode) -> Self {
        self.key(after, key).up(Duration::from_millis(60), key)
    }

    /// `key` let go `after` the previous event.
    pub(crate) fn up(mut self, after: Duration, key: KeyCode) -> Self {
        let up = KeyEvent::new_with_kind(
            key,
            KeyModifiers::NONE,
            ratatui::crossterm::event::KeyEventKind::Release,
        );
        self.events.push_back((after, Event::Key(up)));
        self
    }

    /// Events the loop never read.
    pub(crate) fn remaining(&self) -> usize {
        self.events.len()
    }
}

impl crate::tui::Input for Script {
    fn next(&mut self, timeout: Option<Duration>) -> io::Result<Option<Event>> {
        let Some((delay, _)) = self.events.front_mut() else {
            return Err(io::Error::other("the script ran out of events"));
        };
        match timeout {
            Some(t) if t < *delay => {
                *delay -= t;
                self.at += t;
                Ok(None)
            }
            _ => {
                let (delay, event) = self.events.pop_front().expect("checked above");
                self.at += delay;
                Ok(Some(event))
            }
        }
    }

    fn now(&self) -> Instant {
        self.start + self.at
    }

    fn windows_console(&self) -> bool {
        self.windows_console
    }
}
