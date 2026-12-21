//! The browser opened on one project (`memory list --project`).

use super::{all, app, draw, row, App};

/// A list of one project says which: the rows do not.
#[test]
fn a_scoped_list_names_its_project() {
    for (w, h) in [(56, 16), (120, 36)] {
        let mut a = app().scoped(Some("infra"));
        a.observe(w, h);
        let head = row(&draw(&a, w, h), 0);
        assert!(head.contains("4 docs · project infra"), "{head}");
    }
}

/// Task #217: a project without docs is not a store without docs, and the
/// command that adds one is whole at every width the browser opens at.
#[test]
fn an_empty_scoped_list_names_its_project_and_the_whole_command() {
    for w in [120, 80, 56, 48] {
        let mut a = App::new(Vec::new(), true).scoped(Some("infra"));
        a.observe(w, 20);
        let screen = draw(&a, w, 20);
        let text: Vec<String> = (0..20)
            .map(|y| row(&screen, y).trim().to_string())
            .collect();
        let joined = text.join(" ");
        assert!(
            joined.contains(
                "No memory docs in project infra. \
                 `tasqx memory add <title> <body> --project <name>` stores one."
            ),
            "{w} columns:\n{}",
            all(&screen)
        );
    }
}
