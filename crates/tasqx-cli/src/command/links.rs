//! The verbs on what a task is tied to: `tag`, `untag`, `dep` and `undep`.

use clap::Args;

/// Attach one or more tags to a task (maps to tag.add).
///
/// The same operation `tasqx modify <ref> +tag` performs, spelled as its own
/// verb so the sugar is not the only way in — and so `untag` has a sibling
/// with the same argument shape.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("tag"))]
pub(crate) struct Tag {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Tag names, with or without the leading `+`.
    //
    // `value_name = "TAG"` is load-bearing, not cosmetic: it is what puts
    // this positional inside `every_tag_valued_arg_offers_tag_names`. The
    // derive would otherwise render `<TAGS>` off the plural field name and
    // the guard would silently not cover it.
    #[arg(
        value_name = "TAG",
        required = true,
        add = crate::complete::candidates::tags()
    )]
    pub(crate) tags: Vec<String>,
}

/// Remove one or more tags from a task (maps to tag.remove).
///
/// A tag the task does not carry is exit 4, not a quiet success — see the
/// `tag.remove` docs in the engine for why this differs from `undep`.
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("untag"))]
pub(crate) struct Untag {
    /// short_id or UUID.
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// Tag names, with or without the leading `+`.
    //
    // See `Tag::tags`: the `value_name` is what the tag-completion guard
    // keys on.
    #[arg(
        value_name = "TAG",
        required = true,
        add = crate::complete::candidates::tags()
    )]
    pub(crate) tags: Vec<String>,
}

/// Add a dependency: <ref> depends on <depends_on> (maps to dependency.add).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("dep"))]
pub(crate) struct Dep {
    /// The dependent task (short_id or UUID).
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// The task it depends on (short_id or UUID).
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) depends_on: String,
}

/// Remove a dependency (maps to dependency.remove).
#[derive(Args)]
#[command(after_help = crate::docs::cmddoc::after_help("undep"))]
pub(crate) struct Undep {
    /// The dependent task (short_id or UUID).
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) r#ref: String,
    /// The task it depended on (short_id or UUID).
    #[arg(add = crate::complete::candidates::task_ids())]
    pub(crate) depends_on: String,
}
