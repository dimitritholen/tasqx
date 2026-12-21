//! The checklist screen, and what its answer does.

use std::path::Path;

use serde_json::json;
use tasqx_core::ApiError;

use crate::theme::Ctx;
use crate::tui;

use super::install::Consent;
use super::items::Item;
use super::status::{status, target};
use super::{apply, Home};

/// The checklist's keys until the reader installs (`true`) or leaves. Enter
/// reads every state again: when a checked item is no longer what the screen
/// shows, the rows are redrawn and asked about once more (D326).
pub(super) fn setup_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    app: &mut tui::setup::App,
    ctx: &Ctx,
    home: &Home,
) -> std::io::Result<bool> {
    use ratatui::crossterm::event::Event;
    loop {
        let drawn = term.draw(|f| tui::setup::render(app, &ctx.theme, &ctx.caps, f))?;
        let warned = tui::drew_warning(drawn.area);
        let Some(Event::Key(key)) = input.next(None)? else {
            continue;
        };
        // Under the floor only the warning is drawn, so only the way out is
        // answered: any other key would act on rows nobody can see. Decided
        // by the frame that was drawn, not by a size read before it: a resize
        // in between would gate the keys on a screen nobody saw.
        if warned {
            if tui::leaves(&key) {
                return Ok(false);
            }
            continue;
        }
        match app.on_key(key) {
            Some(tui::setup::Action::Install) => {
                if app.still_true(|item| status(item, home)) {
                    return Ok(true);
                }
            }
            Some(tui::setup::Action::Quit) => return Ok(false),
            None => {}
        }
    }
}

pub(super) fn screen(ctx: &Ctx, home: &Home, items: &[&'static Item]) -> crate::CmdOutcome {
    let real_home = directories::BaseDirs::new().map(|d| d.home_dir().to_path_buf());
    let at = if real_home.as_deref() == Some(home.dir.as_path()) {
        "~".to_string()
    } else {
        home.dir.display().to_string()
    };
    let rows = items
        .iter()
        .map(|i| {
            let file = target(i, home);
            let shown = match file.strip_prefix(&home.dir) {
                Ok(rest) if at == "~" => Path::new("~").join(rest),
                _ => file,
            };
            (*i, status(i, home), shown.display().to_string())
        })
        .collect();
    let mut app = tui::setup::App::new(rows, at);
    let go = tui::with_terminal(|term| setup_loop(term, &mut tui::Crossterm, &mut app, ctx, home))
        .map_err(|e| ApiError::internal(format!("terminal error: {e}")))?;
    finish(ctx, home, &app, go)
}

/// What the screen's answer does, once it has closed: `go` installs what is
/// checked, and anything else writes nothing.
pub(super) fn finish(ctx: &Ctx, home: &Home, app: &tui::setup::App, go: bool) -> crate::CmdOutcome {
    if !go {
        return Ok((json!({ "items": [] }), String::new()));
    }
    let chosen: Vec<(&Item, Consent)> = app
        .rows
        .iter()
        .filter(|r| r.ticked)
        .map(|r| (r.item, Consent::Shown(r.status.clone())))
        .collect();
    apply(ctx, home, chosen)
}
