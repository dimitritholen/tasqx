//! One task as the store answered it, and its lines.

use std::rc::Rc;

use jiff::Timestamp;
use ratatui::text::Line;
use serde_json::Value;
use tasqx_core::markdown::TimeFormat;

use super::body::lines;
use crate::render;
use crate::theme::{Caps, Theme};
use crate::tui::memo::Memo;
use crate::tui::rt_style;

/// The widest line of the text: past it a sentence is hard to follow back to
/// the start of the next line.
const WIDEST: usize = 88;

/// What a card is drawn with.
#[derive(Clone, Copy)]
pub(crate) struct Paper<'a> {
    pub(crate) theme: &'a Theme,
    pub(crate) caps: &'a Caps,
    pub(crate) time_format: TimeFormat,
    pub(crate) now: Timestamp,
}

impl Paper<'_> {
    /// A theme role in ratatui's terms.
    pub(super) fn style(&self, role: &str) -> ratatui::style::Style {
        rt_style(self.theme.role(role), self.caps)
    }
}

/// How wide the text is, and whether it opens with the title: only when the
/// row above it had to cut the title.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Sheet {
    pub(crate) width: usize,
    pub(crate) title: bool,
}

/// What an answer works out from the clock, so what differs between two reads
/// of a task nobody touched.
const CLOCKED: [&str; 2] = ["tracked", "urgency"];

/// The task the reader shows: its UUID, and its `task.get` answer or why there
/// is none.
pub(crate) struct Card {
    pub(crate) id: String,
    answer: Result<Value, String>,
    /// The lines for one sheet: a frame asks for them several times, and only
    /// a resize changes the answer (#36).
    laid: Memo<Sheet, Vec<Line<'static>>>,
}

impl Card {
    pub(crate) fn new(id: &str, answer: Result<Value, String>) -> Self {
        Card {
            id: id.to_string(),
            // Built from a store message and painted like everything else, so
            // it is sanitised like everything else.
            answer: answer.map_err(|why| render::san(&why)),
            laid: Memo::default(),
        }
    }

    /// Whether `other` says the same: a refresh that brought nothing new.
    pub(crate) fn says_what(&self, other: &Card) -> bool {
        match (&self.answer, &other.answer) {
            (Ok(Value::Object(a)), Ok(Value::Object(b))) => {
                let same = |(key, value)| CLOCKED.contains(&key) || b.get(key) == Some(value);
                a.len() == b.len() && a.iter().map(|(k, v)| (k.as_str(), v)).all(same)
            }
            (a, b) => a == b,
        }
    }

    /// The text for this sheet, built once per width.
    pub(crate) fn lines(&self, paper: &Paper, sheet: Sheet) -> Rc<Vec<Line<'static>>> {
        let sheet = Sheet {
            width: sheet.width.clamp(1, WIDEST),
            ..sheet
        };
        self.laid.get(sheet, || match &self.answer {
            Ok(task) => lines(task, paper, sheet),
            Err(why) => super::body::sentence(why, paper, sheet.width),
        })
    }
}
