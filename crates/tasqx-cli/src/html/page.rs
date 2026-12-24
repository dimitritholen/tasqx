//! The page: its frame, its header and its footer.

use serde_json::Value;
use tasqx_core::datetime::local_day::clock::offset_text;

use crate::html::model::Model;
use crate::html::palette::palette;
use crate::html::script::SCRIPT;
use crate::html::style::CSS;
use crate::html::values::esc;
use crate::html::words::{count, long_date, range, stamp};
use crate::html::Options;
use crate::theme::Theme;

pub(super) struct Page<'a> {
    pub(super) theme: &'a Theme,
    pub(super) filter: Option<&'a str>,
    pub(super) opts: Options,
    pub(super) m: &'a Model<'a>,
    pub(super) outcomes: &'a Value,
}

/// One scope a block is rendered for: `*` for the whole report, else a
/// project's name.
pub(super) struct Scope<'s> {
    pub(super) key: &'s str,
    pub(super) ix: &'s [usize],
}

impl Scope<'_> {
    pub(super) fn all(&self) -> bool {
        self.key == "*"
    }
}

impl<'a> Page<'a> {
    /// One project in the export and a filter that chose it: the page is that
    /// project's own, with no scopes to switch between.
    pub(super) fn single(&self) -> Option<&'a str> {
        match (self.filter, self.m.projects.as_slice()) {
            (Some(_), [(p, _)]) => Some(p),
            _ => None,
        }
    }

    /// How long the store has been in use, and whose days these are: the page is
    /// read on other computers too (D382). The offset and not the name of the zone,
    /// which would tell a reader where its maker is.
    fn storeline(&self) -> String {
        format!(
            "<p class=\"storeline\">Store started {} · {} · sparklines are one point per 7 days, shaded = the period · days are those of the computer that made this page ({})</p>",
            long_date(self.m.store_start),
            count(self.m.bins(&[]).len(), "week") + " of history",
            offset_text(self.m.now),
        )
    }

    pub(super) fn render(&self) -> String {
        let all: Vec<usize> = (0..self.m.tasks.len()).collect();
        let mut scopes = vec![Scope { key: "*", ix: &all }];
        if self.single().is_none() {
            scopes.extend(self.m.projects.iter().map(|(p, ix)| Scope {
                key: p,
                ix: ix.as_slice(),
            }));
        }
        let each = |f: &dyn Fn(&Scope) -> String, tag: &str, class: &str| -> String {
            scopes
                .iter()
                .map(|s| {
                    format!(
                        "<{tag} data-sc=\"{key}\"{hidden}{class}>{body}</{tag}>",
                        key = esc(s.key),
                        hidden = if s.all() { "" } else { " hidden" },
                        class = if class.is_empty() {
                            String::new()
                        } else {
                            format!(" class=\"{class}\"")
                        },
                        body = f(s),
                    )
                })
                .collect()
        };

        let mut b = String::with_capacity(256 * 1024);
        b.push_str(&self.header());
        b.push_str(&format!(
            "<p class=\"lede\" id=\"lede\">{}</p>",
            each(&|s| self.lede(s), "span", "")
        ));
        b.push_str(&format!(
            "<div id=\"band\" aria-label=\"The period at a glance\">{}{}</div>",
            each(&|s| self.band(s), "div", "band"),
            self.storeline(),
        ));
        b.push_str(&format!(
            "<section id=\"standup\" aria-labelledby=\"h-su\"><h2 id=\"h-su\">Standup</h2>\
             <p class=\"sub\">As of the snapshot, {}, whatever the period.</p>{}</section>",
            esc(&stamp(self.m.now)),
            each(&|s| self.standup(s), "div", "su"),
        ));
        b.push_str(&self.grid(&all));
        b.push_str(&format!(
            "<section id=\"flow\" aria-labelledby=\"h-ch\"><h2 id=\"h-ch\">Net flow per 7 days</h2>\
             <p class=\"sub\">Since the store started; shaded bins overlap the period. Bars and the net line share one scale.</p>\
             <ul class=\"legend\"><li><i class=\"k-add\"></i>added</li><li><i class=\"k-done\"></i>done</li>\
             <li><i class=\"k-net\"></i>net backlog change</li><li><i class=\"k-bl\"></i>open backlog (lower lane)</li>\
             <li><i class=\"k-hl\"></i>the period</li></ul>{}</section>",
            each(&|s| self.chart(s), "div", ""),
        ));
        b.push_str(&format!(
            "<section id=\"outcomes\" aria-labelledby=\"h-out\"><h2 id=\"h-out\">Outcomes</h2>\
             <p class=\"sub\">Tasks closed in the period, as <code>tasqx report --outcomes</code> counts them. \
             Unproven = done without every acceptance check passed.</p>{}</section>",
            each(&|s| self.outcomes(s), "div", ""),
        ));
        b.push_str(&self.search());
        b.push_str(&self.footer());
        b.push_str("</div><dialog id=\"dd\" aria-labelledby=\"dd-title\"><div id=\"dd-body\"></div></dialog>");

        format!(
            "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
             <title>tasqx · {scope} · {range}</title>\n<style>\n{palette}{CSS}</style>\n</head>\n\
             <body>\n<div class=\"wrap\">{b}\n<script>\n{SCRIPT}\n</script>\n</body>\n</html>\n",
            scope = esc(&self.scope_label()),
            range = esc(&range(self.m.p.first, self.m.p.last)),
            palette = palette(self.theme),
        )
    }

    fn scope_label(&self) -> String {
        self.filter
            .map(str::to_string)
            .unwrap_or_else(|| "all projects".to_string())
    }

    fn header(&self) -> String {
        let p = &self.m.p;
        let name = if p.custom { "Period" } else { "Last 7 days" };
        let notes = if self.opts.with_notes {
            "<label class=\"tog\"><input type=\"checkbox\" id=\"notes\"><span>Show annotation bodies</span></label>"
        } else {
            ""
        };
        let scope = match self.single() {
            Some(p) => format!(
                "<span class=\"chip scoped\">{} only</span>",
                esc(p)
            ),
            None => "<button type=\"button\" class=\"chip on\" id=\"allp\" data-reset aria-pressed=\"true\">All projects</button> \
                     <span class=\"chip scoped needs-js\" id=\"scoped\" hidden><span id=\"scoped-name\"></span>\
                     <button type=\"button\" data-reset aria-label=\"Clear project scope\">×</button></span>"
                .to_string(),
        };
        let filter = self
            .filter
            .map(|f| format!("<span>filter <code>{}</code></span>", esc(f)))
            .unwrap_or_default();
        format!(
            "<header class=\"top\"><div><h1>tasqx <span>review</span></h1>\
             <p class=\"win\">{name}: {range} · against {against} · snapshot <span title=\"{iso}\">{stamp}</span></p></div>\
             <div class=\"controls needs-js\">{notes}<button type=\"button\" class=\"btn\" id=\"theme\">Theme: auto</button></div></header>\
             <div class=\"scopebar\"><span>Scope</span>{scope}{filter}</div>",
            range = esc(&range(p.first, p.last)),
            against = p.against(),
            iso = esc(&self.m.now.to_string()),
            stamp = esc(&stamp(self.m.now)),
        )
    }

    fn footer(&self) -> String {
        let m = self.m;
        format!(
            "<footer>{} in this report{} · period {} · generated <span title=\"{}\">{}</span> by tasqx {} · \
             every number is a read of the tasqx core API; another period is one flag away \
             (<code>tasqx report --html --since … --until …</code>) · annotation bodies {}.</footer>",
            count(m.tasks.len(), "task"),
            self.filter
                .map(|f| format!(" (filter <code>{}</code>)", esc(f)))
                .unwrap_or_default(),
            esc(&range(m.p.first, m.p.last)),
            esc(&m.now.to_string()),
            esc(&stamp(m.now)),
            env!("CARGO_PKG_VERSION"),
            if self.opts.with_notes {
                "embedded (--with-notes)"
            } else {
                "not embedded"
            },
        )
    }
}
