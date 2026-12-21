//! Choosing, archiving and listing projects.

use super::super::record::{ex, ex_norun, exn};
use super::super::{CmdDoc, Topic};

pub(super) const PROJECTS: &[CmdDoc] = &[
    CmdDoc {
        verb: "use",
        aliases: &[],
        method: "project.use",
        summary: "Set the default project for bare adds.",
        usage: "tasqx use <name>",
        examples: &[ex_norun("tasqx use keuken-verbouwen", "move where a bare add lands")],
        notes: &["The project must already exist and not be archived. `tasqx projects` marks the default with `*`."],
        see_also: &["init", "projects", "add", "archive"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "archive",
        aliases: &[],
        method: "project.archive",
        summary: "Retire a project — out of rotation, tasks untouched.",
        usage: "tasqx archive <name>",
        examples: &[
            // `Safe`, and it is the only mutating example in the reference that
            // is: `safe_examples_all_exit_zero` runs the Safe set in
            // declaration order against a scratch store, where `init
            // keuken-verbouwen` (the first `init` example, and therefore that
            // store's default project) has already run. So this line executes
            // the default-clearing path for real on every test run, which is
            // the branch worth executing.
            exn(
                "tasqx archive keuken-verbouwen",
                "retire it; archiving your default project clears the default",
            ),
        ],
        notes: &[
            "Archiving is a shelf, not a delete: the tasks keep their history and their project, and `tasqx projects --all` still lists the project.",
            "An archived project is out of rotation for WRITES — `use` refuses it (exit 5), and so does an `add`/`modify` that names it, and so does a second `archive` of it (`project is already archived`, exit 5). No write may name an archived project, this one included; `store.import` restoring the flag from a document is the one write that still can. Reads are unaffected: `list`, `report` and `agenda` still show it and its tasks — archiving is a rotation change, not a hide.",
            "`tasqx unarchive <name>` is the way back (D215). `undo` does not reverse an archive: the archive may also have cleared your default project, which the log does not restore.",
            "Tasks in an archived project are left out of `tasqx next` and of `@working` — the working set is what to do next — unless the filter names the project, as in `tasqx next project:old`. `list`, `report` and `agenda` are unaffected.",
            "Archiving the project that IS the default clears the default: a bare `tasqx add` then has no project until `tasqx use <project>`. The line says which of the two happened.",
        ],
        see_also: &["projects", "use", "init"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "unarchive",
        aliases: &[],
        method: "project.unarchive",
        summary: "Put an archived project back into rotation.",
        usage: "tasqx unarchive <name>",
        examples: &[ex_norun(
            "tasqx unarchive keuken-verbouwen",
            "put it back among the projects `use`, `add` and `next` take",
        )],
        notes: &[
            "Only an archived project can be unarchived: a project that is not is a `conflict` (exit 5), an unknown name is exit 4. Its tasks never left, so nothing is restored besides the project itself.",
            "It does not re-point the default project an archive may have cleared; `tasqx use <name>` does that.",
        ],
        see_also: &["archive", "projects", "use"],
        topic: Topic::Projects,
    },
    CmdDoc {
        verb: "projects",
        aliases: &[],
        method: "project.list",
        summary: "List projects (default marked with `*`).",
        usage: "tasqx projects [--all]",
        examples: &[
            ex("tasqx projects"),
            ex("tasqx projects --all"),
        ],
        notes: &["`--all` is the only way to see an archived project: without it the table shows the live ones, which is what `add` and `use` will accept."],
        see_also: &["init", "use", "archive"],
        topic: Topic::Projects,
    },
];
