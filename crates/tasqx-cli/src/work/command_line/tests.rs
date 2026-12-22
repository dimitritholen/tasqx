use super::*;

/// The value Codex reads from `-c developer_instructions=`, as TOML.
fn told(args: &[OsString]) -> String {
    let value = args
        .iter()
        .find_map(|a| a.to_str()?.strip_prefix("developer_instructions="))
        .expect("developer_instructions");
    let doc: toml_edit::DocumentMut = format!("v = {value}").parse().unwrap();
    doc["v"].as_str().unwrap().to_string()
}

fn context(body: &str) -> StartContext {
    let opening = "# tasqx work: task #7\n\nPass `actor: \"work:codex:1\"`.\n\n".to_string();
    StartContext {
        text: format!("{opening}{body}"),
        opening,
    }
}

const SHIM: &str = "C:/npm/codex.cmd";

/// The value reads back as the context, and carries nothing `cmd.exe`
/// reads as its own, nor anything outside ASCII (task #231).
#[test]
fn codex_gets_the_context_as_one_toml_string_that_survives_quotes_and_newlines() {
    let ctx = "line \"one\"\r\nback\\slash 'q' \u{7} 100% !x! & | < > ^ ( ) Grüße 日本 🚀\\";
    let args = agent_args("codex", "s", Path::new("/x"), &toml_value(ctx, true));
    assert_eq!(args[0], "-c");
    let value = args[1]
        .to_str()
        .unwrap()
        .strip_prefix("developer_instructions=")
        .unwrap();
    assert_eq!(told(&args), ctx);
    let inner = &value[1..value.len() - 1];
    assert!(
        inner
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " .,:-_/#*+?@[]{}~'=\\".contains(c)),
        "{value}"
    );
    // No escape ends next to the closing quote with a backslash.
    assert!(!inner.ends_with('\\'), "{value}");
}

/// A context that fits goes whole; one that does not is replaced by its
/// opening and the file's path, which fits (D347).
#[test]
fn a_context_too_long_for_the_line_points_at_its_file() {
    let file = Path::new("C:/Temp/tasqx-work-s.md");
    let short = context("A short brief.");
    let args = launch_args("codex", Path::new(SHIM), "s", file, &short).unwrap();
    assert_eq!(told(&args), short.text);

    let long = context(&"Grüße & 100%. ".repeat(2_000));
    let args = launch_args("codex", Path::new(SHIM), "s", file, &long).unwrap();
    let told = told(&args);
    assert!(told.starts_with(&long.opening), "{told}");
    assert!(told.contains("`C:/Temp/tasqx-work-s.md`"), "{told}");
    assert!(!told.contains("Grüße"), "{told}");
    assert!(line_len(Path::new(SHIM), &args) <= CMD_LINE_MAX - SHIM_LINE);
}

/// No `.cmd` takes more than `CreateProcess` or Linux does: past that, a
/// `codex.exe` is pointed at the file too.
#[test]
fn a_context_past_the_platforms_own_limit_points_at_its_file_for_an_exe_too() {
    let exe = Path::new("/bin/codex");
    let file = Path::new("/tmp/tasqx-work-s.md");
    let long = context(&"word ".repeat(UNIX_ARG_MAX / 5 + 1));
    let args = launch_args("codex", exe, "s", file, &long).unwrap();
    assert!(told(&args).contains("`/tmp/tasqx-work-s.md`"));
}

/// What even the short form cannot pass, a path too long for it, is refused,
/// naming the way out.
#[test]
fn a_path_too_long_for_the_short_form_is_refused() {
    let file = format!("C:/{}/tasqx-work-s.md", "deep".repeat(2_000));
    let long = context(&"x".repeat(9_000));
    let err = launch_args("codex", Path::new(SHIM), "s", Path::new(&file), &long).unwrap_err();
    assert!(err.message.contains("TEMP"), "{}", err.message);
}

/// A native Codex reads its argument whole, so the context goes as plain
/// TOML, text outside ASCII as it is, and starts whole as far as the
/// platform takes it: 23,000 CJK characters are 69,000 bytes (D347).
#[test]
fn a_native_codex_gets_plain_toml_and_the_whole_context_while_it_fits() {
    let exe = Path::new(if cfg!(windows) {
        "C:/bin/codex.exe"
    } else {
        "/bin/codex"
    });
    let file = Path::new("/tmp/tasqx-work-s.md");
    let long = context(&format!("\"quoted\"\r\n{}\\", "日".repeat(23_000)));
    let args = launch_args("codex", exe, "s", file, &long).unwrap();
    assert_eq!(told(&args), long.text);
    assert!(
        args[1].to_str().unwrap().contains("日日"),
        "escaped for an exe"
    );
}

/// Past the platform's own limit, measured as it counts: UTF-16 units on
/// Windows, bytes of one argument on Unix.
#[test]
fn a_native_line_is_measured_as_the_platform_counts_it() {
    let exe = Path::new(if cfg!(windows) {
        "C:/bin/codex.exe"
    } else {
        "/bin/codex"
    });
    let file = Path::new("/tmp/tasqx-work-s.md");
    let chars = if cfg!(windows) { 33_000 } else { 44_000 };
    let long = context(&"日".repeat(chars));
    let args = launch_args("codex", exe, "s", file, &long).unwrap();
    assert!(told(&args).contains("`/tmp/tasqx-work-s.md`"));
}
