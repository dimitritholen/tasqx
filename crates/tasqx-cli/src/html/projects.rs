//! The per-project grid.

use std::collections::HashMap;

use serde_json::{json, Value};

use crate::html::band::{delta_chip, Judge};
use crate::html::model::Model;
use crate::html::page::Page;
use crate::html::questions::median;
use crate::html::values::{array_at, esc};
use crate::html::words::count;

impl<'a> Page<'a> {
    pub(super) fn group(&self, project: &str) -> Option<&'a Value> {
        array_at(self.outcomes, "groups")
            .iter()
            .find(|g| g.get("project").and_then(Value::as_str) == Some(project))
    }

    /// The engine's per-project median and its `n`.
    pub(super) fn calibration(&self, project: &str) -> Option<(f64, i64)> {
        let c = self.group(project)?.get("calibration")?;
        Some((c.get("median_ratio")?.as_f64()?, c.get("n")?.as_i64()?))
    }

    /// Tokens per measured completion in the period, as its largest bucket —
    /// never one blended number (D48a).
    fn tokens_per_done(&self, projects: &[&str]) -> String {
        let mut sum: HashMap<&str, i64> = HashMap::new();
        let mut n = 0i64;
        for p in projects {
            let Some(cost) = self.group(p).and_then(|g| g.get("cost")) else {
                continue;
            };
            n += cost.get("n").and_then(Value::as_i64).unwrap_or(0);
            for (key, _, _) in crate::tokens::BUCKETS {
                *sum.entry(key).or_insert(0) += cost.get(key).and_then(Value::as_i64).unwrap_or(0);
            }
        }
        if n == 0 {
            return "<span class=\"dz\">—</span>".to_string();
        }
        let per: serde_json::Map<String, Value> = sum
            .into_iter()
            .map(|(k, v)| (k.to_string(), json!(v / n)))
            .collect();
        match crate::tokens::dominant(&Value::Object(per)) {
            Some((label, v)) => format!(
                "<span title=\"over {}\">{label} {}</span>",
                count(n as usize, "measured completion"),
                crate::tokens::compact(v)
            ),
            None => "<span class=\"dz\">—</span>".to_string(),
        }
    }

    pub(super) fn grid(&self, all: &[usize]) -> String {
        let m = self.m;
        let p = &m.p;
        let (pa, pb) = p.prior();
        let single = self.single().is_some();
        let cells = |ix: &[usize], ratio: Option<(f64, i64)>, projects: &[&str]| {
            let done = m.done_in(ix, p.first, p.last);
            let od = m.count(ix, p.last, Model::overdue_on);
            format!(
                "<td>{}</td><td>{done}{}</td><td>{}</td><td>{}</td><td{}>{od}</td>",
                m.open_at(ix, p.last),
                delta_chip(done - m.done_in(ix, pa, pb), Judge::UpGood),
                ratio_chip(ratio),
                self.tokens_per_done(projects),
                if od > 0 { " class=\"od\"" } else { "" },
            )
        };
        let mut rows = String::new();
        for (name, ix) in &m.projects {
            let n = esc(name);
            let ratio = self.calibration(name).filter(|c| c.1 > 0);
            if single {
                rows.push_str(&format!(
                    "<tr><th scope=\"row\">{n}</th>{}</tr>",
                    cells(ix, ratio, &[name])
                ));
            } else {
                rows.push_str(&format!(
                    "<tr data-p=\"{n}\"><th scope=\"row\"><button type=\"button\" class=\"plink\" data-p=\"{n}\" aria-pressed=\"false\">{n}</button></th>{}</tr>",
                    cells(ix, ratio, &[name])
                ));
            }
        }
        let foot = if single {
            String::new()
        } else {
            let rs = m.ratios(all);
            let names: Vec<&str> = m.projects.iter().map(|(p, _)| *p).collect();
            format!(
                "<tfoot><tr><td>All projects</td>{}</tr></tfoot>",
                cells(all, median(&rs).map(|v| (v, rs.len() as i64)), &names)
            )
        };
        let label = if p.days == 7 {
            "7 d".to_string()
        } else {
            format!("{} d", p.days)
        };
        format!(
            "<section id=\"projects\" aria-labelledby=\"h-pj\"><h2 id=\"h-pj\">Projects</h2>\
             <p class=\"sub\">Done and its Δ cover the period against {against}; tracked ÷ est. is the median over the tasks done in it, \
             and tokens are per measured completion, as their largest bucket.{hint}</p>\
             <div class=\"scroll\"><table><caption class=\"vh\">Per-project numbers for the period</caption>\
             <thead><tr><th scope=\"col\">Project</th><th scope=\"col\">Open</th><th scope=\"col\">Done {label} · Δ</th>\
             <th scope=\"col\">Tracked ÷ est.</th><th scope=\"col\">Tokens / done</th><th scope=\"col\">Overdue</th></tr></thead>\
             <tbody>{rows}</tbody>{foot}</table></div></section>",
            against = p.against(),
            hint = if single {
                ""
            } else {
                "<span class=\"needs-js\"> Choose a project to scope every section to it.</span>"
            },
        )
    }
}

fn ratio_chip(r: Option<(f64, i64)>) -> String {
    match r {
        None => "<span class=\"dz\">—</span>".to_string(),
        Some((v, n)) => {
            let class = if (0.8..=1.25).contains(&v) {
                "good"
            } else if v <= 2.0 {
                "warn"
            } else {
                "bad"
            };
            format!(
                "<span class=\"rt {class}\" title=\"median over {}\">{v:.2}×</span>",
                count(n as usize, "task with an estimate and tracked time")
            )
        }
    }
}
