//! The charts: the net-flow figure and a project's sparkline.

use jiff::civil::Date;

use crate::html::page::{Page, Scope};
use crate::html::questions::Bin;
use crate::html::words::{long_date, short_date, signed};
use crate::html::NARROW_BINS;

impl<'a> Page<'a> {
    pub(super) fn chart(&self, s: &Scope) -> String {
        let bins = self.m.bins(s.ix);
        let narrow = &bins[bins.len().saturating_sub(NARROW_BINS)..];
        format!(
            "<div class=\"cw\">{}</div><div class=\"cn\">{}</div>",
            net_flow(&bins, 1080.0, self.m.store_start),
            net_flow(narrow, 360.0, self.m.store_start),
        )
    }
}

pub(super) fn sparkline(vals: &[i64], hl: &[bool]) -> String {
    let (w, h) = (100.0, 28.0);
    let lo = vals.iter().copied().min().unwrap_or(0).min(0) as f64;
    let hi = vals.iter().copied().max().unwrap_or(1).max(1) as f64;
    let bw = w / vals.len().max(1) as f64;
    let y = |v: f64| h - 2.0 - (v - lo) / (hi - lo).max(1.0) * (h - 4.0);
    let mut s = String::new();
    for (k, on) in hl.iter().enumerate() {
        if *on {
            s.push_str(&format!(
                "<rect class=\"hl\" x=\"{:.0}\" y=\"0\" width=\"{bw:.0}\" height=\"{h}\"/>",
                k as f64 * bw
            ));
        }
    }
    if lo < 0.0 {
        s.push_str(&format!(
            "<line class=\"zero\" x1=\"0\" x2=\"{w}\" y1=\"{0:.0}\" y2=\"{0:.0}\" vector-effect=\"non-scaling-stroke\"/>",
            y(0.0)
        ));
    }
    let pts: Vec<String> = vals
        .iter()
        .enumerate()
        .map(|(k, v)| format!("{:.0},{:.0}", (k as f64 + 0.5) * bw, y(*v as f64)))
        .collect();
    s.push_str(&format!(
        "<polyline class=\"ln\" vector-effect=\"non-scaling-stroke\" points=\"{}\"/>",
        pts.join(" ")
    ));
    format!("<svg class=\"spark\" viewBox=\"0 0 {w} {h}\" preserveAspectRatio=\"none\" aria-hidden=\"true\">{s}</svg>")
}

fn nice_step(max: f64, n: f64) -> f64 {
    let raw = max.max(1.0) / n;
    let mag = 10f64.powf(raw.log10().floor());
    let f = raw / mag;
    let step = if f <= 1.0 {
        1.0
    } else if f <= 2.0 {
        2.0
    } else if f <= 5.0 {
        5.0
    } else {
        10.0
    };
    (step * mag).max(1.0)
}

/// Added above the zero line, done below it, the net change as a line over
/// both, and the open backlog in its own lane underneath. Drawn at `w` user
/// units wide so its text stays legible at the width it is shown at.
fn net_flow(bins: &[Bin], w: f64, start: Date) -> String {
    let n = bins.len().max(1);
    let narrow = w < 480.0;
    let (l, r, top, gap, bot) = (40.0, 10.0, 10.0, 30.0, 22.0);
    let h1 = if narrow { 150.0 } else { 180.0 };
    let h2 = if narrow { 80.0 } else { 100.0 };
    let h = top + h1 + gap + h2 + bot;
    let bw = (w - l - r) / n as f64;
    let x = |k: usize| l + k as f64 * bw;
    let mut up = 1i64;
    let mut dn = 1i64;
    for b in bins {
        up = up.max(b.added).max(b.net);
        dn = dn.max(b.done).max(-b.net);
    }
    let sc = h1 / (up + dn) as f64;
    let y0 = top + up as f64 * sc;
    let step = nice_step((up + dn) as f64, 5.0) as i64;
    let mut s = String::new();
    for (k, b) in bins.iter().enumerate() {
        if b.hl {
            s.push_str(&format!(
                "<rect class=\"hl\" x=\"{:.0}\" y=\"{top}\" width=\"{bw:.0}\" height=\"{}\"/>",
                x(k),
                h1 + gap + h2
            ));
        }
    }
    let tick = |s: &mut String, yy: f64, v: i64, class: &str| {
        s.push_str(&format!(
            "<line class=\"{class}\" x1=\"{l}\" x2=\"{:.0}\" y1=\"{yy:.0}\" y2=\"{yy:.0}\"/><text class=\"ax\" x=\"{:.0}\" y=\"{yy:.0}\" dy=\"0.35em\" text-anchor=\"end\">{v}</text>",
            w - r,
            l - 6.0
        ));
    };
    let mut v = step;
    while v <= up {
        tick(&mut s, y0 - v as f64 * sc, v, "grid");
        v += step;
    }
    v = step;
    while v <= dn {
        tick(&mut s, y0 + v as f64 * sc, v, "grid");
        v += step;
    }
    tick(&mut s, y0, 0, "zero");
    s.push_str(&format!(
        "<text class=\"lane\" x=\"{:.0}\" y=\"{:.0}\">added ↑</text><text class=\"lane\" x=\"{:.0}\" y=\"{:.0}\">done ↓</text>",
        l + 4.0,
        top + 10.0,
        l + 4.0,
        top + h1 - 4.0
    ));
    let pad = bw * 0.2;
    let bwi = bw - 2.0 * pad;
    let mut pts = Vec::new();
    for (k, b) in bins.iter().enumerate() {
        let xx = x(k) + pad;
        // Tooltips on the wide chart only: a phone has no hover to show them.
        let tip = |n: i64, what: &str| {
            if narrow {
                String::new()
            } else {
                format!("<title>From {}: {n} {what}</title>", short_date(b.start))
            }
        };
        s.push_str(&format!(
            "<rect class=\"add\" x=\"{xx:.0}\" y=\"{:.0}\" width=\"{bwi:.0}\" height=\"{:.0}\">{}</rect>\
             <rect class=\"done\" x=\"{xx:.0}\" y=\"{y0:.0}\" width=\"{bwi:.0}\" height=\"{:.0}\">{}</rect>",
            y0 - b.added as f64 * sc,
            b.added as f64 * sc,
            tip(b.added, "added"),
            b.done as f64 * sc,
            tip(b.done, "done"),
        ));
        pts.push((x(k) + bw / 2.0, y0 - b.net as f64 * sc, b));
    }
    let line: Vec<String> = pts
        .iter()
        .map(|p| format!("{:.0},{:.0}", p.0, p.1))
        .collect();
    s.push_str(&format!(
        "<polyline class=\"net\" points=\"{}\"/>",
        line.join(" ")
    ));
    for p in &pts {
        s.push_str(&format!(
            "<circle class=\"netd\" cx=\"{:.0}\" cy=\"{:.0}\" r=\"3\">{}</circle>",
            p.0,
            p.1,
            if narrow {
                String::new()
            } else {
                format!(
                    "<title>From {}: net {}</title>",
                    short_date(p.2.start),
                    signed(p.2.net)
                )
            }
        ));
    }
    let t2 = top + h1 + gap;
    let yb = t2 + h2;
    let bmax = bins.iter().map(|b| b.open).max().unwrap_or(0).max(1);
    let st2 = nice_step(bmax as f64, 3.0) as i64;
    let s2 = h2 / bmax as f64;
    let mut v = 0;
    while v <= bmax {
        tick(
            &mut s,
            yb - v as f64 * s2,
            v,
            if v == 0 { "zero" } else { "grid" },
        );
        v += st2;
    }
    let bp: Vec<(f64, f64)> = bins
        .iter()
        .enumerate()
        .map(|(k, b)| (x(k) + bw / 2.0, yb - b.open as f64 * s2))
        .collect();
    if let (Some(first), Some(last)) = (bp.first(), bp.last()) {
        let path: String = bp
            .iter()
            .map(|p| format!("L{:.0},{:.0}", p.0, p.1))
            .collect();
        s.push_str(&format!(
            "<path class=\"bla\" d=\"M{:.0},{yb:.0}{path}L{:.0},{yb:.0}Z\"/>",
            first.0, last.0
        ));
        let line: Vec<String> = bp
            .iter()
            .map(|p| format!("{:.0},{:.0}", p.0, p.1))
            .collect();
        s.push_str(&format!(
            "<polyline class=\"bl\" points=\"{}\"/>",
            line.join(" ")
        ));
    }
    let now_open = bins.last().map_or(0, |b| b.open);
    s.push_str(&format!(
        "<text class=\"lane\" x=\"{:.0}\" y=\"{:.0}\">open backlog · {now_open} now</text>",
        l + 4.0,
        t2 - 6.0
    ));
    let every = if bw < 46.0 { 2 } else { 1 };
    for (k, b) in bins.iter().enumerate() {
        if !(n - 1 - k).is_multiple_of(every) {
            continue;
        }
        s.push_str(&format!(
            "<text class=\"ax\" x=\"{:.0}\" y=\"{:.0}\" text-anchor=\"middle\">{}</text>",
            x(k) + bw / 2.0,
            h - 6.0,
            short_date(b.start)
        ));
    }
    let added: i64 = bins.iter().map(|b| b.added).sum();
    let done: i64 = bins.iter().map(|b| b.done).sum();
    format!(
        "<svg class=\"chart\" viewBox=\"0 0 {w} {h}\" role=\"img\" aria-label=\"Net flow per 7 days since {}: {added} added, {done} done; open backlog now {now_open}\">{s}</svg>",
        long_date(start)
    )
}
