//! Decision numbers stay out of every help text (task #221).

use crate::command::cli_command;
use crate::docs::refs;

/// The path of every command under `cmd`, itself included, with both its
/// helps, `-h` and `--help`, as one text.
fn helps(cmd: &mut clap::Command, path: &str, out: &mut Vec<(String, String)>) {
    let text = format!("{}\n{}", cmd.render_help(), cmd.render_long_help());
    out.push((path.to_string(), text));
    for sub in cmd.get_subcommands_mut() {
        let path = format!("{path} {}", sub.get_name());
        helps(sub, &path, out);
    }
}

/// `(D236)`, `§9`, `DESIGN.md` and an issue's `(#638)` say something to who
/// changes the code and nothing to who asks for help. The site drops them with
/// [`refs::strip`]; a help has nothing between it and the reader.
#[test]
fn no_help_names_a_decision_a_design_section_or_an_issue() {
    let mut all = Vec::new();
    helps(&mut cli_command(), "tasqx", &mut all);
    assert!(all.len() > 80, "only {} commands were walked", all.len());

    let named: Vec<String> = all
        .iter()
        .flat_map(|(path, text)| text.lines().map(move |line| (path, line)))
        .filter(|(_, line)| refs::strip(line) != **line || line.contains("DESIGN"))
        .map(|(path, line)| format!("{path} -h: {}", line.trim()))
        .collect();
    assert!(
        named.is_empty(),
        "a help must say it in words, without the number:\n{}",
        named.join("\n")
    );
}
