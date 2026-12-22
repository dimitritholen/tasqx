//! The settings screen's event loop: keys, pastes and the action each one asks
//! for.

use tasqx_core::{remote, ErrorCode};

use crate::backend::Backend;
use crate::config_cmd::edit::{apply_save, frame_theme, frame_theme_name, FrameTheme};
use crate::config_cmd::sync_section::{
    describe_connector, disconnect_sync, submit_sync_setup, sync_info, sync_now,
};
use crate::config_cmd::themes::themes_dir;
use crate::config_cmd::values::theme_problem;
use crate::theme::{Caps, Ctx};
use crate::{config, theme, tui};

/// Keys that come faster than one in this time are pasted text, where a paste
/// arrives as keys. Nobody types a character and Enter within it.
const PASTE_GAP: std::time::Duration = std::time::Duration::from_millis(10);

/// The next event, however long it takes. `since` moves to its arrival when it
/// was waited for, and stays when it was already there.
fn next_event(
    keys: &mut tui::keys::Keys,
    since: &mut std::time::Instant,
) -> std::io::Result<Option<(ratatui::crossterm::event::Event, bool)>> {
    if let Some(event) = keys.next(Some(std::time::Duration::ZERO))? {
        return Ok(Some(event));
    }
    let event = keys.next(None)?;
    *since = keys.input.now();
    Ok(event)
}

/// The text a run of key presses spells when it was pasted: characters with a
/// key among them that is a command when typed. `None` for a run that is only
/// characters, which types the same either way, and for one with a key no
/// text holds.
fn pasted_text(run: &[ratatui::crossterm::event::KeyEvent]) -> Option<String> {
    use ratatui::crossterm::event::KeyCode;
    let mut text = String::new();
    let (mut words, mut commands) = (false, false);
    for key in run {
        let c = match key.code {
            KeyCode::Char(c) if !tui::ctrl_chord(key) => {
                words = true;
                text.push(c);
                continue;
            }
            KeyCode::Char(c) if c.is_ascii() => char::from(c as u8 & 0x1f),
            KeyCode::Enter => '\n',
            KeyCode::Tab => '\t',
            KeyCode::Esc => '\x1b',
            // Backspace too: a terminal takes it out of a paste, and a person
            // correcting themselves types it right before the next letter.
            _ => return None,
        };
        commands = true;
        text.push(c);
    }
    (words && commands).then_some(text)
}

/// Draw, read one key, fold it in, perform whatever the state machine asked for.
///
/// A key counts only at the screen it was pressed at. What was typed before the
/// disconnect question was drawn, or while another program was being waited
/// for, is dropped; so is a held key's repeat where the key acts (D323).
///
/// The theme is reloaded from `app.preview_theme()` on EVERY frame, which is
/// what makes the preview live: moving the picker changes what that returns, so
/// the next frame is painted in the candidate theme before anything is written.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settings_loop<T: tui::Term>(
    term: &mut ratatui::Terminal<T>,
    input: &mut dyn tui::Input,
    app: &mut tui::settings::App,
    caps: Caps,
    theme_flag: Option<&str>,
    be: &mut Backend,
    ctx: &Ctx,
) -> std::io::Result<Vec<(String, String)>> {
    use ratatui::crossterm::event::{Event, KeyEventKind};

    let dir = themes_dir();
    let mut saved: Vec<(String, String)> = Vec::new();
    let mut loaded: Option<FrameTheme> = None;
    let mut candidate: Option<FrameTheme> = None;
    let mut keys = tui::keys::Keys::new(input);
    // Keys read ahead while looking for a paste, still to be answered.
    let mut ahead = std::collections::VecDeque::new();
    // The earliest the next key can have come: when nothing was left to read.
    let mut since = keys.input.now();
    // Whether what is typed so far was typed at an earlier screen, and whether
    // the last frame already held the question.
    let (mut stale, mut asked) = (false, false);
    loop {
        // The candidate is checked before the frame, not after Enter: one that
        // cannot be drawn says so and leaves the screen in the saved theme.
        // Its one read serves the reason and the preview.
        let tried = app.candidate_theme().map(str::to_string);
        let tried = tried.as_deref().map(|name| {
            let theme = frame_theme(&mut candidate, name, dir.as_deref(), theme::load_file);
            (name, theme)
        });
        app.candidate_problem(
            tried.and_then(|(name, theme)| theme_problem(name, theme, dir.as_deref())),
        );
        let name = frame_theme_name(app, theme_flag);
        let active = match tried {
            Some((tried, theme)) if tried == name => theme,
            _ => frame_theme(&mut loaded, &name, dir.as_deref(), theme::load_file),
        };
        let active = &active.theme;
        let drawn = term.draw(|f| tui::settings::render(app, active, &caps, f))?;
        let warned = tui::drew_warning(drawn.area);

        let asking = app.is_asking();
        if stale || (asking && !asked) {
            ahead.clear();
            if keys.drop_typed()? {
                return Ok(saved);
            }
        }
        (stale, asked) = (false, asking);

        let key = match ahead.pop_front() {
            Some(key) => key,
            None => match next_event(&mut keys, &mut since)? {
                Some((Event::Key(key), again)) => {
                    if again && app.acts_once(&key) {
                        app.still_held(&key);
                        continue;
                    }
                    key
                }
                Some((Event::Paste(text), _)) => {
                    if !warned {
                        app.paste(&text);
                    }
                    continue;
                }
                // A resize just redraws.
                _ => continue,
            },
        };
        // Under the floor only the warning is drawn, so only the way out is
        // answered: any other key would act on rows nobody can see. Decided
        // by the frame that was drawn, not by a size read before it: a resize
        // in between would gate the keys on a screen nobody saw.
        if warned {
            if tui::leaves(&key) {
                return Ok(saved);
            }
            continue;
        }
        if app.is_typing()
            && keys.input.windows_console()
            && ahead.is_empty()
            && !tui::keys::interrupts(&key)
            && key.kind == KeyEventKind::Press
        {
            let mut run = vec![key];
            let mut last = since;
            while let Some((event, again)) = keys.next(Some(PASTE_GAP))? {
                if let Event::Key(key) = event {
                    let again = again && app.acts_once(&key);
                    if key.kind == KeyEventKind::Press && !again {
                        run.push(key);
                        last = keys.input.now();
                    }
                }
            }
            // Keys that waited while this was busy are read all at once, however
            // slowly they were typed. So what counts is how many came in all the
            // time they can have come in, not the gaps between reading them.
            let gaps = u32::try_from(run.len() - 1).unwrap_or(u32::MAX);
            let fast = last.duration_since(since) < PASTE_GAP.saturating_mul(gaps);
            since = keys.input.now();
            if let Some(text) = pasted_text(&run).filter(|_| fast) {
                app.paste(&text);
                continue;
            }
            ahead.extend(run.drain(1..));
        }
        let action = app.on_key(key);
        // These three wait on another program, and a sync on the remote: say
        // so before the wait, or the screen reads as frozen. What is typed
        // meanwhile is typed at a screen that cannot answer.
        stale = matches!(
            action,
            Some(
                tui::settings::Action::SyncNow
                    | tui::settings::Action::SyncDescribe { .. }
                    | tui::settings::Action::SyncSubmit { .. }
                    | tui::settings::Action::SyncDisconnect
            )
        );
        if stale {
            term.draw(|f| tui::settings::render(app, active, &caps, f))?;
        }
        match action {
            Some(tui::settings::Action::Quit) => return Ok(saved),
            Some(tui::settings::Action::Save { key, value }) => {
                apply_save(app, key, &value, theme_flag, &mut saved, |s, v| {
                    config::write_value(None, s, v).map(|_| ())
                });
            }
            Some(tui::settings::Action::SyncListConnectors) => {
                let path = std::env::var_os("PATH").unwrap_or_default();
                app.sync_names_found(remote::list_on(&path));
            }
            Some(tui::settings::Action::SyncDescribe { name }) => {
                match describe_connector(be, &name) {
                    Ok(fields) => app.sync_form_ready(name, fields),
                    Err(e) => app.sync_describe_failed(e.message),
                }
            }
            Some(tui::settings::Action::SyncSubmit {
                name,
                values,
                secret,
                passphrase,
            }) => match submit_sync_setup(be, &name, values, &secret, passphrase) {
                Ok(info) => app.sync_setup_ok(info),
                // Only the connector's own refusal is `bad_request` here
                // (`sync::apply_setup`), and only it can be about a field.
                Err(e) => app.sync_setup_failed(e.message, e.code == ErrorCode::BadRequest),
            },
            Some(tui::settings::Action::SyncNow) => match sync_now(be, ctx) {
                Ok((said, moved)) => app.sync_now_done(sync_info(be), said, moved),
                Err((why, moved)) => app.sync_now_failed(why, moved),
            },
            Some(tui::settings::Action::SyncAsk) => app.ask_disconnect(sync_info(be)),
            Some(tui::settings::Action::SyncDisconnect) => match disconnect_sync(be) {
                Ok(()) => app.sync_disconnected(),
                Err(e) => app.sync_disconnect_failed(sync_info(be), e.message),
            },
            None => {}
        }
    }
}
