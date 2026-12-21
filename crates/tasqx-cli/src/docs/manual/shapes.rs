//! Markdown, rewritten into the four shapes a topic's body is written in.

/// Markdown, rewritten into [`body`]'s four shapes. A heading is its text in
/// capitals; a paragraph is one line at the margin, its inline code kept in
/// backticks; a table row is `term\tdefinition` (a term that is one code span
/// loses its backticks, a third column joins the definition after an em
/// dash); a list item is a row under `-`; a fence is code, its `$ ` prompts
/// dropped as everywhere else in the manual. Links keep their text.
pub(super) fn shapes(md: &str) -> String {
    use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
    let mut lines: Vec<String> = Vec::new();
    let mut text = String::new();
    let mut cells: Vec<String> = Vec::new();
    let mut code: Option<String> = None;
    let mut in_head = false;
    let mut items: Vec<Option<u64>> = Vec::new();
    for ev in Parser::new_ext(md, Options::ENABLE_TABLES) {
        if let Some(buf) = code.as_mut() {
            match ev {
                Event::Text(t) => buf.push_str(&t),
                Event::End(TagEnd::CodeBlock) => {
                    for line in buf.trim_end_matches('\n').lines() {
                        let line = line
                            .strip_prefix("$ ")
                            .unwrap_or(line)
                            .replace('\t', "    ");
                        lines.push(if line.is_empty() {
                            line
                        } else {
                            format!("  {line}")
                        });
                    }
                    lines.push(String::new());
                    code = None;
                }
                _ => {}
            }
            continue;
        }
        match ev {
            Event::Text(t) => text.push_str(&t),
            Event::Code(c) => {
                text.push('`');
                text.push_str(&c);
                text.push('`');
            }
            Event::SoftBreak | Event::HardBreak => text.push(' '),
            Event::Start(Tag::CodeBlock(_)) => code = Some(String::new()),
            Event::End(TagEnd::Heading(_)) => {
                lines.push(text.replace('`', "").trim().to_uppercase());
                lines.push(String::new());
                text.clear();
            }
            Event::End(TagEnd::Paragraph) if items.is_empty() => {
                lines.push(text.trim().to_string());
                lines.push(String::new());
                text.clear();
            }
            Event::End(TagEnd::Paragraph) => text.push(' '),
            Event::Start(Tag::TableHead) => in_head = true,
            Event::End(TagEnd::TableHead) => {
                in_head = false;
                cells.clear();
            }
            Event::End(TagEnd::TableCell) => {
                cells.push(text.trim().to_string());
                text.clear();
            }
            Event::End(TagEnd::TableRow) if !in_head => {
                let term = match cells.first().map(String::as_str).unwrap_or_default() {
                    t if t.len() > 1
                        && t.starts_with('`')
                        && t.ends_with('`')
                        && t.matches('`').count() == 2 =>
                    {
                        t[1..t.len() - 1].to_string()
                    }
                    t => t.to_string(),
                };
                lines.push(format!("  {term}\t{}", cells[1..].join(" — ")));
                cells.clear();
            }
            Event::End(TagEnd::Table) => lines.push(String::new()),
            Event::Start(Tag::List(first)) => {
                if !text.trim().is_empty() {
                    lines.push(format!("  -\t{}", text.trim()));
                }
                text.clear();
                items.push(first);
            }
            Event::End(TagEnd::Item) => {
                let mark = match items.last_mut() {
                    Some(Some(n)) => {
                        *n += 1;
                        format!("{}.", *n - 1)
                    }
                    _ => "-".to_string(),
                };
                if !text.trim().is_empty() {
                    lines.push(format!("  {mark}\t{}", text.trim()));
                }
                text.clear();
            }
            Event::End(TagEnd::List(_)) => {
                items.pop();
                if items.is_empty() {
                    lines.push(String::new());
                }
            }
            _ => {}
        }
    }
    let mut out = lines.join("\n").trim_end().to_string();
    out.push_str("\n\n");
    out
}
