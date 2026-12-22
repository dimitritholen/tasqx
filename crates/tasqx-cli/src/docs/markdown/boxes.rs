//! The boxes a page opens and closes with comments.

/// The boxes a page may open with `<!-- open: NAME -->`. `session` is the home
/// page's first commands, which the script plays as if typed; `acts` its two
/// links and `facts` what sets tasqx apart.
const BOXES: [&str; 7] = [
    "start",
    "start-install",
    "start-agent",
    "tabs",
    "acts",
    "session",
    "facts",
];

/// How many boxes are open. A comment that names no box, or closes one that is
/// not open, stops the build with the file it is in.
#[derive(Default)]
pub(super) struct Boxes(usize);

impl Boxes {
    pub(super) fn open(&mut self, file: &str, name: &str) -> String {
        assert!(
            BOXES.contains(&name),
            "{file}: no box named `{name}`; the boxes are {}",
            BOXES.join(", ")
        );
        self.0 += 1;
        format!("<div class=\"{name}\">")
    }

    pub(super) fn close(&mut self, file: &str) -> &'static str {
        assert!(self.0 > 0, "{file}: a `close` comment with no open box");
        self.0 -= 1;
        "</div>"
    }

    pub(super) fn finish(&self, file: &str) {
        assert_eq!(self.0, 0, "{file}: a box is left open");
    }
}
