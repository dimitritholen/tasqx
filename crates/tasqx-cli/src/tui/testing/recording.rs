//! The terminal that keeps every byte it was sent.

use std::cell::RefCell;
use std::io;
use std::rc::Rc;

use ratatui::backend::{Backend, ClearType, CrosstermBackend, WindowSize};
use ratatui::buffer::Cell;
use ratatui::layout::{Position, Size};

use crate::tui::basic_sgr::BasicSgr;

/// `CrosstermBackend` over a byte buffer, at a fixed size: the bytes are
/// the ones a real terminal would have been sent.
pub(crate) struct Recording {
    inner: CrosstermBackend<BasicSgr<Tape>>,
    tape: Tape,
    size: Size,
    /// Size queries answered so far, and the size reported from query
    /// `n` on: a window resized between two reads of its size.
    queries: std::cell::Cell<usize>,
    later: Option<(usize, Size)>,
}

/// The bytes written, shared with the backend that writes them.
#[derive(Clone, Default)]
struct Tape(Rc<RefCell<Vec<u8>>>);

impl io::Write for Tape {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Recording {
    pub(crate) fn new(width: u16, height: u16) -> Self {
        let tape = Tape::default();
        Recording {
            inner: CrosstermBackend::new(BasicSgr::new(tape.clone())),
            tape,
            size: Size::new(width, height),
            queries: std::cell::Cell::new(0),
            later: None,
        }
    }

    /// From the `n`th size query on (1-based, counting the one
    /// `Terminal::new` makes), report `width` x `height` instead.
    pub(crate) fn resized_at_query(mut self, n: usize, width: u16, height: u16) -> Self {
        self.later = Some((n, Size::new(width, height)));
        self
    }

    fn current(&self) -> Size {
        match self.later {
            Some((n, later)) if self.queries.get() >= n => later,
            _ => self.size,
        }
    }

    pub(crate) fn bytes(&self) -> Vec<u8> {
        self.tape.0.borrow().clone()
    }
}

impl Backend for Recording {
    type Error = io::Error;
    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        self.inner.draw(content)
    }
    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor()
    }
    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor()
    }
    fn get_cursor_position(&mut self) -> io::Result<Position> {
        Ok(Position::ORIGIN)
    }
    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner.set_cursor_position(position)
    }
    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear()
    }
    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.inner.clear_region(clear_type)
    }
    fn size(&self) -> io::Result<Size> {
        self.queries.set(self.queries.get() + 1);
        Ok(self.current())
    }
    fn window_size(&mut self) -> io::Result<WindowSize> {
        Ok(WindowSize {
            columns_rows: self.current(),
            pixels: Size::new(0, 0),
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
