//! One markdown file as the HTML of one page.

use pulldown_cmark::{html::push_html, CodeBlockKind, CowStr, Event, HeadingLevel};
use pulldown_cmark::{Options, Parser, Tag, TagEnd};

use super::code;
use super::links::resolve;
use super::picture;
use super::sources::Source;
use crate::docs::generated::generated;
use crate::docs::grid;
use crate::docs::parts::slug;
use crate::html::esc;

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

/// Render one file: its `# ` heading as text, and the HTML under it.
pub(super) fn render(source: &Source) -> (String, String) {
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    let mut page = Renderer {
        source,
        events: Parser::new_ext(source.text, opts).collect(),
        at: 0,
        out: Vec::new(),
        title: None,
        lead: Lead::Waiting,
        ids: Vec::new(),
        headers: Vec::new(),
        cell: None,
        fixture: None,
        boxes: 0,
    };
    while page.at < page.events.len() {
        page.step();
    }
    page.finish()
}

/// The first paragraph under the title is the page's lead.
#[derive(PartialEq)]
enum Lead {
    Waiting,
    Open,
    Done,
}

struct Renderer<'a> {
    source: &'a Source,
    events: Vec<Event<'a>>,
    at: usize,
    out: Vec<Event<'a>>,
    title: Option<String>,
    lead: Lead,
    /// The heading ids given out so far.
    ids: Vec<String>,
    /// The open table's column names.
    headers: Vec<String>,
    /// The column of the next cell of a body row; `None` outside a table body.
    cell: Option<usize>,
    /// The screen a `fixture:` comment named for the next fence.
    fixture: Option<String>,
    boxes: usize,
}

impl<'a> Renderer<'a> {
    /// Handle the event at `at` and move past it.
    fn step(&mut self) {
        let event = self.events[self.at].clone();
        self.at += 1;
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Html(text) | Event::InlineHtml(text) => self.raw(text),
            other => self.out.push(other),
        }
    }

    fn start(&mut self, tag: Tag<'a>) {
        if self.lead == Lead::Waiting && self.title.is_some() {
            self.lead = Lead::Done;
            if tag == Tag::Paragraph {
                self.lead = Lead::Open;
                return self.html("<p class=\"lead\">");
            }
        }
        match tag {
            Tag::Heading { level, .. } => self.heading(level),
            Tag::Link { dest_url, .. } => {
                let href = resolve(self.source, &dest_url);
                self.html(format!("<a href=\"{}\">", esc(&href)));
            }
            Tag::CodeBlock(kind) => self.fence(&kind),
            Tag::Table(_) => self.html(grid::OPEN),
            Tag::TableHead => self.table_head(),
            Tag::TableRow => {
                self.cell = Some(0);
                self.out.push(Event::Start(Tag::TableRow));
            }
            Tag::TableCell => self.table_cell(),
            Tag::BlockQuote(_) => self.html("<div class=\"note\">"),
            Tag::Image { dest_url, .. } => self.picture(&dest_url),
            other => self.out.push(Event::Start(other)),
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph if self.lead == Lead::Open => {
                self.lead = Lead::Done;
                self.html("</p>");
            }
            TagEnd::Link => self.html("</a>"),
            TagEnd::BlockQuote(_) => self.html("</div>"),
            TagEnd::Table => {
                self.cell = None;
                self.html(grid::CLOSE);
            }
            TagEnd::TableCell if self.cell.is_some() => self.html("</td>"),
            other => self.out.push(Event::End(other)),
        }
    }

    /// `# ` is the page's title and leaves the text; a deeper heading gets the
    /// id its words make.
    fn heading(&mut self, level: HeadingLevel) {
        let from = self.at;
        let len = self.events[from..]
            .iter()
            .position(|e| matches!(e, Event::End(TagEnd::Heading(_))))
            .expect("a heading is closed");
        let text = inline_text(&self.events[from..from + len]);
        if level == HeadingLevel::H1 {
            assert!(
                self.title.replace(text).is_none(),
                "{}: a second `# ` heading; the first is the page's title",
                self.source.file
            );
            self.at = from + len + 1;
            return;
        }
        let id = self.unique(format!("{}{}", self.source.heading_prefix(), slug(&text)));
        self.html(format!("<{level} id=\"{id}\">"));
    }

    /// `id`, or `id-1`, `id-2` and so on when the page has it already.
    fn unique(&mut self, id: String) -> String {
        let free = std::iter::once(id.clone())
            .chain((1..).map(|n| format!("{id}-{n}")))
            .find(|id| !self.ids.contains(id))
            .expect("an endless list has a free name");
        self.ids.push(free.clone());
        free
    }

    fn fence(&mut self, kind: &CodeBlockKind) {
        let lang = match kind {
            CodeBlockKind::Fenced(info) => info.split(',').next().unwrap_or("").trim(),
            CodeBlockKind::Indented => "",
        };
        let mut text = String::new();
        while let Event::Text(t) = &self.events[self.at] {
            text.push_str(t);
            self.at += 1;
        }
        self.at += 1;
        let block = match self.fixture.take() {
            Some(name) => code::fixture(&name, &text),
            None => code::fence(lang, &text),
        };
        self.html(block);
    }

    fn table_head(&mut self) {
        let mut cell = 0;
        self.headers.clear();
        for (i, event) in self.events.iter().enumerate().skip(self.at) {
            match event {
                Event::Start(Tag::TableCell) => cell = i + 1,
                Event::End(TagEnd::TableCell) => {
                    self.headers.push(inline_text(&self.events[cell..i]));
                }
                Event::End(TagEnd::TableHead) => break,
                _ => {}
            }
        }
        self.out.push(Event::Start(Tag::TableHead));
    }

    fn table_cell(&mut self) {
        let Some(column) = self.cell else {
            return self.out.push(Event::Start(Tag::TableCell));
        };
        self.cell = Some(column + 1);
        let open = grid::cell_open(&self.headers, column);
        self.html(open);
    }

    /// A comment that asks for something, or raw HTML, which is shown as text:
    /// a markdown file is the one input a hand could put a `<script>` in.
    fn raw(&mut self, text: CowStr<'a>) {
        let Some((what, name)) = comment(&text) else {
            return self.out.push(Event::Text(text));
        };
        match what {
            "generated" => {
                let block = generated(name).unwrap_or_else(|| {
                    panic!("{}: no generated block named `{name}`", self.source.file)
                });
                self.html(block);
            }
            "fixture" => self.fixture = Some(name.to_string()),
            "open" if BOXES.contains(&name) => {
                self.boxes += 1;
                self.html(format!("<div class=\"{name}\">"));
            }
            "close" => {
                self.boxes -= 1;
                self.html("</div>");
            }
            _ => self.out.push(Event::Text(text)),
        }
    }

    /// Markup this module built itself, passed through as it is.
    /// `![alt](dest)`: the alt text is the events up to the image's end.
    fn picture(&mut self, dest: &str) {
        let start = self.at;
        while !matches!(self.events[self.at], Event::End(TagEnd::Image)) {
            self.at += 1;
        }
        let alt = inline_text(&self.events[start..self.at]);
        self.at += 1;
        self.html(picture::html(self.source.file, dest, &alt));
    }

    fn html(&mut self, markup: impl Into<String>) {
        self.out.push(Event::Html(CowStr::from(markup.into())));
    }

    fn finish(self) -> (String, String) {
        let file = self.source.file;
        assert!(
            self.fixture.is_none(),
            "{file}: a `fixture:` comment with no code fence after it"
        );
        assert_eq!(self.boxes, 0, "{file}: a box is left open");
        let mut body = String::new();
        push_html(&mut body, self.out.into_iter());
        let title = self
            .title
            .unwrap_or_else(|| panic!("{file}: no `# ` heading"));
        (title, body)
    }
}

/// `<!-- what: name -->` as `(what, name)`; `<!-- close -->` has no name.
fn comment(text: &str) -> Option<(&str, &str)> {
    let inner = text
        .trim()
        .strip_prefix("<!--")?
        .strip_suffix("-->")?
        .trim();
    Some(inner.split_once(": ").unwrap_or((inner, "")))
}

/// The text of a run of inline events.
fn inline_text(events: &[Event]) -> String {
    let mut out = String::new();
    for event in events {
        match event {
            Event::Text(t) | Event::Code(t) => out.push_str(t),
            Event::SoftBreak | Event::HardBreak => out.push(' '),
            _ => {}
        }
    }
    out
}
