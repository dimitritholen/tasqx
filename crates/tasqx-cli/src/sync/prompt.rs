//! Asking for a field on the terminal: plain text echoes, a secret does not.

use std::io::{BufRead, Write};

use ratatui::crossterm::event::{self, Event, KeyCode, KeyEventKind, KeyModifiers};
use ratatui::crossterm::terminal;
use tasqx_core::remote::Field;
use tasqx_core::ApiError;

fn failed(e: std::io::Error) -> ApiError {
    ApiError::internal(format!("cannot read from the terminal: {e}"))
}

pub(super) fn ask(field: &Field) -> Result<String, ApiError> {
    let mut err = std::io::stderr();
    let _ = writeln!(err, "{}", field.help);
    if let Some(url) = &field.help_url {
        let _ = writeln!(err, "  {url}");
    }
    let _ = write!(err, "{}: ", field.label);
    let _ = err.flush();
    if field.secret {
        return secret();
    }
    let mut line = String::new();
    std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(failed)?;
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

/// The sync passphrase, asked twice without echo.
pub(super) fn passphrase() -> Result<(String, String), ApiError> {
    let mut err = std::io::stderr();
    let _ = writeln!(
        err,
        "Every snapshot is encrypted with this passphrase before it leaves this machine. \
         Every machine syncing with this remote needs the same one; without it the \
         snapshots cannot be read."
    );
    let _ = write!(err, "Sync passphrase: ");
    let _ = err.flush();
    let first = secret()?;
    let _ = write!(err, "Again, to confirm: ");
    let _ = err.flush();
    let again = secret()?;
    Ok((first, again))
}

/// Raw mode leaves the terminal on every way out of here.
struct Raw;

impl Drop for Raw {
    fn drop(&mut self) {
        let _ = terminal::disable_raw_mode();
        eprintln!();
    }
}

fn secret() -> Result<String, ApiError> {
    terminal::enable_raw_mode().map_err(failed)?;
    let _raw = Raw;
    let mut value = String::new();
    loop {
        let Event::Key(key) = event::read().map_err(failed)? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match key.code {
            KeyCode::Enter => return Ok(value),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Err(ApiError::bad_request("setup cancelled"));
            }
            KeyCode::Esc => return Err(ApiError::bad_request("setup cancelled")),
            KeyCode::Backspace => {
                value.pop();
            }
            KeyCode::Char(c) => value.push(c),
            _ => {}
        }
    }
}
