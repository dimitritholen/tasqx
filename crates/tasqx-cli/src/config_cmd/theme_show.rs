//! `tasqx theme show`: one theme, drawn.

use serde_json::{json, Value};
use tasqx_core::ApiError;

use crate::config_cmd::themes::themes_dir;
use crate::config_cmd::values::validate_setting;
use crate::theme::Ctx;
use crate::{columns, render, theme, CmdOutcome};

pub(super) fn theme_show(ctx: &Ctx, name: Option<&str>) -> CmdOutcome {
    // Preview the requested theme (or the active one) at current caps.
    let preview = theme_preview(ctx, name)?;
    use crate::columns::{self, Column};
    let mut text = String::new();
    text.push_str(&format!(
        "{}\n\n",
        preview.paint("header", &format!("Theme: {}", preview.theme.name))
    ));
    // One row per role, since #346: the role's name at the terminal's
    // own colour, a sample painted in the role, the colour, and the
    // emphasis in words. It printed `████ sample text` seventeen
    // times, and under NO_COLOR and in `mono` every one of those was
    // the same grey bar, so the preview said nothing on exactly the
    // terminals where a theme author most needs to know what a role
    // does. The hex and the words say it on every terminal. The name
    // stays unpainted because painting it in its role made the faint
    // roles (`muted`, `card.frame`) the hardest rows to read (rule 1).
    //
    // Fitted by `columns::fit` like every table (rule 2). Only STYLE
    // can go: the name, the sample and the colour are the preview.
    //
    // The resolved role→colour map is built from the SAME `role_names`
    // walk that prints the rows, so the two views of one theme cannot
    // come to differ about which roles it defines.
    const SAMPLE: &str = "sample";
    const HEX: usize = 7;
    let names = preview.theme.role_names();
    let emphasis = |st: &theme::Style| {
        [
            (st.bold, "bold"),
            (st.dim, "dim"),
            (st.underline, "underline"),
        ]
        .iter()
        .filter(|(on, _)| *on)
        .map(|(_, word)| *word)
        .collect::<Vec<_>>()
        .join(" ")
    };
    let role_w = names
        .iter()
        .map(|r| render::width(r))
        .chain([render::width("urgency.ramp"), render::width("ROLE")])
        .max()
        .unwrap_or(0);
    let style_w = names
        .iter()
        .map(|r| render::width(&emphasis(&preview.theme.role(r))))
        .chain([render::width("STYLE")])
        .max()
        .unwrap_or(0);
    // A role that paints a background names the pair, `fg on bg`, so a
    // piped preview, whose sample cannot show the ground, still says it
    // (D301).
    let colour = |st: &theme::Style| match (st.fg, st.bg) {
        (fg, Some(bg)) => format!(
            "{} on {}",
            fg.map_or_else(|| "-".to_string(), |c| c.hex()),
            bg.hex()
        ),
        (Some(fg), None) => fg.hex(),
        (None, None) => "-".to_string(),
    };
    // A column no row fills is not drawn (D51, one screen over): in
    // `mono` no role has a colour, and COLOUR was seventeen rows of
    // `-` where the emphasis beside it is the whole preview.
    let hex_w = if names.iter().any(|r| {
        let st = preview.theme.role(r);
        st.fg.is_some() || st.bg.is_some()
    }) {
        names
            .iter()
            .map(|r| render::width(&colour(&preview.theme.role(r))))
            .chain([HEX, render::width("COLOUR")])
            .max()
            .unwrap_or(HEX)
    } else {
        0
    };
    let w = columns::fit(
        &[
            Column::fixed(role_w),
            Column::fixed(render::width(SAMPLE)),
            Column::fixed(hex_w),
            Column::drops(style_w, style_w),
        ],
        preview.cols,
    );
    let line = |cells: [(Option<&str>, &str); 4]| render::row_cells(&preview, &w, &cells);
    text.push_str(&preview.paint(
        "table.label",
        &line([
            (None, "ROLE"),
            (None, "SAMPLE"),
            (None, "COLOUR"),
            (None, "STYLE"),
        ]),
    ));
    text.push('\n');
    let mut roles = serde_json::Map::new();
    for role in names {
        let st = preview.theme.role(&role);
        let colour = colour(&st);
        text.push_str(&line([
            (None, &role),
            (Some(&role), SAMPLE),
            (Some("muted"), &colour),
            (Some("muted"), &emphasis(&st)),
        ]));
        text.push('\n');
        roles.insert(
            role.clone(),
            json!({
                "fg": st.fg.map(|c| c.hex()),
                "bg": st.bg.map(|c| c.hex()),
                "bold": st.bold, "dim": st.dim, "underline": st.underline,
            }),
        );
    }
    theme_ramp_line(&preview, w[0], &mut text);
    Ok((
        json!({
            "name": preview.theme.name,
            "roles": Value::Object(roles),
            "ramp": preview.theme.ramp().iter().map(|c| c.hex()).collect::<Vec<_>>(),
        }),
        text,
    ))
}

fn theme_preview(ctx: &Ctx, name: Option<&str>) -> Result<Ctx, ApiError> {
    Ok(match name {
        Some(n) => {
            let resolved = theme::resolve_name(None, None, Some(n));
            // `theme::load` falls back to the default for a name it does
            // not know. That is right on the render path — a bad theme
            // must never fail a task capture — and wrong here, where
            // showing the user a theme they did not ask for is the whole
            // failure: a typo'd `gruvbux` printed nord and exited 0, and
            // nothing distinguished it from a theme that looks like nord.
            // Validated AFTER resolving so a blank argument still means
            // "the default", and through the shared validator so this
            // cannot drift from `theme set` and `config set` the way an
            // inline copy already did once.
            validate_setting("theme.name", &resolved)?;
            // `validate_setting` only checks that a `themes/<name>.toml`
            // EXISTS, not that it loads — so a broken file passed this
            // gate and `theme::load` silently substituted the fallback
            // theme, still labelled `Theme: nord` (#193, completing
            // D46's "`theme show` treats it as fatal"). `load_reporting`
            // is what actually knows the difference; refuse the same way
            // an unknown NAME is refused three lines up, rather than
            // printing another theme's data under the name that was
            // asked for.
            let loaded = theme::load_reporting(&resolved, themes_dir().as_deref());
            if let Some(reason) = loaded.file.rejection() {
                return Err(ApiError::bad_request(format!(
                    "theme {resolved:?} could not be loaded: {reason}"
                )));
            }
            Ctx::new(loaded.theme, ctx.caps).with_cols(ctx.cols)
        }
        None => Ctx::new(ctx.theme.clone(), ctx.caps).with_cols(ctx.cols),
    })
}

fn theme_ramp_line(preview: &Ctx, label_w: usize, text: &mut String) {
    // The urgency ramp as the table reads it: each band labelled with
    // the urgency it starts at (D119), from the SAMPLE column on. A
    // strip of blended samples previewed a gradient no screen draws.
    // `mono` has no anchors and still has two bands, plain and bold.
    let bands = preview.theme.ramp().len().max(2);
    let starts: Vec<(f64, String)> = (0..bands)
        .map(|i| {
            let t = i as f64 / (bands - 1) as f64;
            (t, format!("{:.0}", t * tasqx_core::urgency::DUE_WEIGHT))
        })
        .collect();
    // A swatch only where the terminal draws the band's hue. Under
    // NO_COLOR and in `mono` the three swatches were identical grey
    // blocks; there the band starts carry the emphasis each band
    // keeps (bold on top, D119(d)), which is what the gauge shows.
    // Rule 6: where no glyph degrades honestly, draw nothing.
    let hued = preview.caps.depth != theme::ColorDepth::None
        && starts
            .iter()
            .any(|(t, _)| preview.theme.ramp_style(*t).fg.is_some());
    // Block glyphs are Unicode; degrade the swatch to ASCII on the
    // legacy path so `theme show | cat` never emits mojibake.
    let swatch = if preview.caps.unicode { "█" } else { "#" }.repeat(3);
    let strip: Vec<(usize, String)> = starts
        .iter()
        .map(|(t, from)| {
            let band = preview.theme.ramp_style(*t);
            if hued {
                (
                    render::width(&swatch) + 1 + render::width(from),
                    format!(
                        "{} {}",
                        band.paint(&swatch, &preview.caps),
                        preview.paint("muted", from),
                    ),
                )
            } else {
                (render::width(from), band.paint(from, &preview.caps))
            }
        })
        .collect();
    let head = format!(
        "{}{}",
        render::cell(preview, None, "urgency.ramp", label_w),
        " ".repeat(columns::GAP)
    );
    // Measured unpainted: the escapes are not cells.
    let strip_w = strip.iter().map(|(cells, _)| cells).sum::<usize>() + 2 * (strip.len() - 1);
    let strip = strip
        .into_iter()
        .map(|(_, painted)| painted)
        .collect::<Vec<_>>()
        .join("  ");
    // The note explains the preview and is not part of it, so it is
    // the thing dropped when the line would otherwise wrap (rule 9).
    let note = format!(
        "({:.0} = as urgent as overdue)",
        tasqx_core::urgency::DUE_WEIGHT
    );
    let fits = render::width(&head) + strip_w + 2 + render::width(&note) <= preview.cols;
    text.push_str(&head);
    text.push_str(&strip);
    if fits {
        text.push_str(&format!("  {}", preview.paint("muted", &note)));
    }
    text.push('\n');
}
