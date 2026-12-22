//! The agent's command line: the start context as a TOML string, through a
//! batch file one that `cmd.exe` reads nothing of, and, when the whole context
//! would make the line longer than the platform runs, a short one that points
//! at the context file (D347).

use std::ffi::OsString;
use std::path::Path;

use tasqx_core::ApiError;

use super::agent_args::{agent_args, StartContext};
use crate::agent_cli::is_shim;

/// `text` as one TOML basic string on one line, in which every character but
/// a letter, a digit, a space and a few marks is written as its escape. Codex
/// reads it back as `text`, while the command line carries nothing `cmd.exe`
/// could read as its own: no newline, quote, `%`, `!`, `&`, `|`, `<`, `>`,
/// `^`, backslash or text outside ASCII (task #231).
fn toml_string(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        let _ = match c {
            c if c.is_ascii_alphanumeric() || " .,:-_/#*+?@[]{}~'=".contains(c) => {
                out.write_char(c)
            }
            '\n' => out.write_str("\\n"),
            c if u32::from(c) <= 0xFFFF => write!(out, "\\u{:04X}", u32::from(c)),
            c => write!(out, "\\U{:08X}", u32::from(c)),
        };
    }
    out.push('"');
    out
}

/// `text` as the TOML value Codex reads from `-c`: for a batch file
/// [`toml_string`], for any other program the plain TOML string, which keeps
/// text outside ASCII as it is and so stays shorter.
fn toml_value(text: &str, shim: bool) -> String {
    match shim {
        true => toml_string(text),
        false => toml_edit::Value::from(text).to_string().trim().to_string(),
    }
}

/// The longest command line `cmd.exe` runs, in characters.
const CMD_LINE_MAX: usize = 8191;

/// What a batch file's own command line takes of that before the arguments it
/// passes on: npm's shim names `node` and the client's script (task #231).
const SHIM_LINE: usize = 512;

/// The longest command line `CreateProcess` takes, in UTF-16 units.
const PROCESS_LINE_MAX: usize = 32_767;

/// The longest single argument Linux passes (`MAX_ARG_STRLEN`), also well
/// inside macOS's limit for the whole line.
const UNIX_ARG_MAX: usize = 131_072;

/// How many characters `program` may be started with here.
fn room(program: &Path) -> usize {
    match () {
        () if is_shim(program) => CMD_LINE_MAX - SHIM_LINE,
        () if cfg!(windows) => PROCESS_LINE_MAX,
        () => UNIX_ARG_MAX,
    }
}

/// How much of [`room`] starting `program` with `args` takes, counted as the
/// platform counts. On Windows the whole command line in UTF-16 units, each
/// argument quoted, with a unit for each quote or backslash that may need
/// escaping, and one space between. On Unix the bytes of the longest argument.
fn line_len(program: &Path, args: &[OsString]) -> usize {
    if !is_shim(program) && !cfg!(windows) {
        return args.iter().map(|a| a.len() + 1).max().unwrap_or(0);
    }
    args.iter()
        .map(|a| a.to_string_lossy())
        .map(|a| a.encode_utf16().count() + a.matches(['"', '\\']).count() + 3)
        .sum::<usize>()
        + program.as_os_str().len()
}

/// What Codex is told in place of a context too long for its command line:
/// the opening, and to read the context file before anything else.
fn pointer(context: &StartContext, path: &Path) -> String {
    format!(
        "{}Your start context, with the task's brief, is too long for this command line, \
         so it is in the file `{}`, which TASQX_WORK_CONTEXT also names. Read all of that \
         file before you do anything else, and follow it as these instructions.\n",
        context.opening,
        path.display()
    )
}

/// [`agent_args`] for `program`: the whole context when it fits, else
/// [`pointer`] to the file at `path`, else a refusal. Asked before anything is
/// claimed.
pub(super) fn launch_args(
    agent: &str,
    program: &Path,
    session: &str,
    path: &Path,
    context: &StartContext,
) -> Result<Vec<OsString>, ApiError> {
    let (room, shim) = (room(program), is_shim(program));
    let whole = agent_args(agent, session, path, &toml_value(&context.text, shim));
    if line_len(program, &whole) <= room {
        return Ok(whole);
    }
    let short = toml_value(&pointer(context, path), shim);
    let short = agent_args(agent, session, path, &short);
    let needs = line_len(program, &short);
    if needs <= room {
        return Ok(short);
    }
    Err(ApiError::bad_request(format!(
        "{} can be started with a command line of at most {room} characters, and even the \
         short start context, which names the context file {}, needs about {needs}: set TEMP \
         (TMPDIR on Unix) to a folder with a shorter path",
        program.display(),
        path.display()
    )))
}

#[cfg(test)]
mod tests;
