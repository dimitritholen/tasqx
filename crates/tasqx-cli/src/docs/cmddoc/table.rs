//! `COMMAND_REF`: the command records, in groups of a file each, read in one order.

mod attached;
mod changes;
mod daily;
mod integration;
mod projects;
mod reading;
mod settings;
mod transfer;
mod working;

use super::CmdDoc;

/// The groups, in the order every page and help text lists the commands.
const GROUPS: &[&[CmdDoc]] = &[
    daily::DAILY,
    working::WORKING,
    changes::CHANGES,
    attached::ATTACHED,
    projects::PROJECTS,
    reading::READING,
    settings::SETTINGS,
    transfer::TRANSFER,
    integration::INTEGRATION,
];

/// Every command record, through [`CommandRef::iter`] or a `for` loop, in
/// the order of `GROUPS` and of each group's file.
#[derive(Clone, Copy)]
pub struct CommandRef;

impl CommandRef {
    /// The records, in order.
    pub fn iter(self) -> impl Iterator<Item = &'static CmdDoc> + Clone {
        self.into_iter()
    }
}

impl IntoIterator for CommandRef {
    type Item = &'static CmdDoc;
    type IntoIter = std::iter::FlatMap<
        std::slice::Iter<'static, &'static [CmdDoc]>,
        std::slice::Iter<'static, CmdDoc>,
        fn(&&'static [CmdDoc]) -> std::slice::Iter<'static, CmdDoc>,
    >;
    fn into_iter(self) -> Self::IntoIter {
        GROUPS.iter().flat_map(|group| group.iter())
    }
}
