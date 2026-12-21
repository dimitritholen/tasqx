//! The verbs on projects: `init`, `use`, `archive`, `unarchive` and
//! `projects`.

use clap::Args;

/// Create a project (maps to project.create).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("init"))]
pub(crate) struct Init {
    /// Project name, e.g. work.tasqx
    pub(crate) name: String,
    /// Optional description.
    #[arg(long)]
    pub(crate) desc: Option<String>,
}

/// Set the default project — where a bare `tasqx add` lands (maps to
/// project.use).
///
/// The project must already exist (`tasqx init <name>`) and must not be
/// archived. `tasqx projects` marks the current default with `*`.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("use"))]
pub(crate) struct Use {
    /// An existing, non-archived project name.
    //
    // `value_name` is what makes this reachable by
    // `every_project_valued_arg_offers_project_names`: the guard decides
    // membership by the name the argument ANNOUNCES for its value, exactly
    // as `every_path_shaped_arg_declares_how_to_complete_it` does for
    // PATH/FILE/DIR, rather than by a list of verbs kept in a test. Without
    // it this positional would announce `<NAME>` and drop out of the guard's
    // scope while still very much taking a project name.
    //
    // `init` deliberately stays `<NAME>`: it CREATES a project, so the
    // existing ones are precisely the names it will refuse.
    #[arg(value_name = "PROJECT", add = crate::complete::candidates::projects())]
    pub(crate) name: String,
}

/// Retire a project — out of rotation, tasks untouched (maps to
/// project.archive).
///
/// D22: an archived project drops out of `tasqx projects` (`--all` still
/// shows it) and no verb may name it — including this one, so archiving a
/// project that is already archived is a `conflict` (exit 5) rather than a
/// second success that changed nothing. (`store.import` restores the flag
/// from a document and is the one write that still names one.) Archiving
/// the project that IS the default clears the default in the same
/// transaction, and the printed line says so — where a bare `tasqx add`
/// lands is the fact this verb is most able to change silently.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("archive"))]
pub(crate) struct Archive {
    /// An existing project name.
    //
    // `value_name = "PROJECT"` for the same reason as `Use::name`: it is
    // what puts this positional inside
    // `every_project_valued_arg_offers_project_names`, which decides
    // membership by the name an argument announces for its value rather
    // than by a list of verbs kept in a test. The candidates deliberately
    // exclude archived projects — see `candidates::projects`, where the
    // reason for THIS site is written down, and where the carve-out this
    // site used to need is recorded as retired.
    #[arg(value_name = "PROJECT", add = crate::complete::candidates::projects())]
    pub(crate) name: String,
}

/// Put an archived project back into rotation (maps to project.unarchive).
///
/// D215: the mirror of `archive`. The project's tasks never left; this puts
/// the project back among the ones `use`, `add` and `next` take. A project
/// that is not archived is a `conflict` (exit 5). It does not re-point the
/// default project an archive may have cleared; `tasqx use` does.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("unarchive"))]
pub(crate) struct Unarchive {
    /// An archived project name.
    //
    // Offers archived projects too: they are exactly what this takes.
    #[arg(value_name = "PROJECT", add = crate::complete::candidates::projects_including_archived())]
    pub(crate) name: String,
}

/// List projects (maps to project.list).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("projects"))]
pub(crate) struct Projects {
    /// Include archived projects.
    #[arg(long)]
    pub(crate) all: bool,
}
