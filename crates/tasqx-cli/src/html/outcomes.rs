//! The outcomes section, from the engine's own report.

use std::collections::HashMap;

use serde_json::Value;

use crate::html::model::Task;
use crate::html::page::{Page, Scope};
use crate::html::questions::median;
use crate::html::standup::tlink;
use crate::html::words::count;

impl<'a> Page<'a> {
    pub(super) fn outcomes(&self, s: &Scope) -> String {
        let m = self.m;
        let names: Vec<&str> = if s.all() {
            m.projects.iter().map(|(p, _)| *p).collect()
        } else {
            vec![s.key]
        };
        let groups: Vec<&Value> = names.iter().filter_map(|p| self.group(p)).collect();
        let sum =
            |f: &dyn Fn(&Value) -> Option<i64>| -> i64 { groups.iter().filter_map(|g| f(g)).sum() };
        let at =
            |g: &Value, a: &str, b: &str| g.get(a).and_then(|x| x.get(b)).and_then(Value::as_i64);
        let reopened = sum(&|g| at(g, "rework", "count"));
        let cancelled =
            sum(&|g| Some(g.get("closed")?.as_i64()? - g.get("completions")?.as_i64()?));
        let unproven = sum(&|g| at(g, "unproven", "count"));
        let with_checks = sum(&|g| at(g, "unproven", "n"));
        let failed = sum(&|g| at(g, "unproven", "failed"));
        let mut refs: Vec<i64> = groups
            .iter()
            .filter_map(|g| g.get("unproven")?.get("refs")?.as_array())
            .flatten()
            .filter_map(Value::as_i64)
            .collect();
        refs.sort_unstable_by(|a, b| b.cmp(a));

        let rs = m.ratios(s.ix);
        let med = if s.all() {
            median(&rs).map(|v| (v, rs.len() as i64))
        } else {
            self.calibration(s.key).filter(|c| c.1 > 0)
        };
        const BUCKETS: [(&str, f64, f64, &str); 5] = [
            ("under 0.5×", 0.0, 0.5, ""),
            ("0.5–0.8×", 0.5, 0.8, ""),
            ("0.8–1.25× on target", 0.8, 1.25, "target"),
            ("1.25–2× over", 1.25, 2.0, "over"),
            ("over 2× way over", 2.0, f64::INFINITY, "way"),
        ];
        let counts: Vec<usize> = BUCKETS
            .iter()
            .map(|b| rs.iter().filter(|r| **r >= b.1 && **r < b.2).count())
            .collect();
        let max = counts.iter().copied().max().unwrap_or(0).max(1);
        let mut bars = String::new();
        for (b, n) in BUCKETS.iter().zip(&counts) {
            bars.push_str(&format!(
                "<span class=\"lab{}\">{}</span><span class=\"bar\"><i class=\"{}\" style=\"width:{:.1}%\"></i></span><span class=\"n\">{n}{}</span>",
                if b.3 == "target" { " target" } else { "" },
                b.0,
                b.3,
                *n as f64 / max as f64 * 100.0,
                if rs.is_empty() {
                    String::new()
                } else {
                    format!(" · {}%", (n * 100 + rs.len() / 2) / rs.len())
                }
            ));
        }
        let medline = match med {
            Some((v, n)) => format!(
                "Median {v:.2}× over {}; done work without an estimate or tracked time is left out.",
                count(n as usize, "task")
            ),
            None => "No task done in the period has both an estimate and tracked time.".to_string(),
        };
        let stat = |k: &str, label: &str, v: i64, small: String| {
            format!(
                "<div data-k=\"{k}\"><div class=\"mlabel\">{label}</div><div class=\"mval\">{v}{small}</div></div>"
            )
        };
        let unproven_small = if with_checks > 0 {
            format!(
                "<small>of {with_checks} with checks{}</small>",
                if failed > 0 {
                    format!(", {failed} failed")
                } else {
                    String::new()
                }
            )
        } else {
            String::new()
        };
        let by_short: HashMap<i64, &Task> =
            s.ix.iter()
                .map(|&i| (m.tasks[i].short, &m.tasks[i]))
                .collect();
        let shown: Vec<&Task> = refs
            .iter()
            .filter_map(|r| by_short.get(r).copied())
            .collect();
        let list = if shown.is_empty() {
            "<p class=\"empty\">Every completion in the period that had checks was proven.</p>"
                .to_string()
        } else {
            let mut l = String::from("<ul class=\"rows\">");
            for x in shown.iter().take(4) {
                l.push_str(&format!(
                    "<li class=\"st-over\">{}<span class=\"meta\">{}/{} checks passed</span></li>",
                    tlink(x),
                    x.checks.1,
                    x.checks.0
                ));
            }
            if shown.len() > 4 {
                l.push_str(&format!(
                    "<li class=\"more\">+{} more</li>",
                    shown.len() - 4
                ));
            }
            l + "</ul>"
        };
        format!(
            "<div class=\"out\"><div><h3>Estimate calibration · tracked ÷ estimate</h3><div class=\"bars\">{bars}</div>\
             <p class=\"storeline\">{medline}</p></div><div><div class=\"ostats\">{}{}{}</div>\
             <div class=\"olist\"><h3>Unproven completions</h3>{list}</div></div></div>",
            stat("reopened", "Reopened", reopened, String::new()),
            stat("cancelled", "Cancelled", cancelled, String::new()),
            stat("unproven", "Unproven", unproven, unproven_small),
        )
    }
}
