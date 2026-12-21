//! What another screen opens `pick` over.

/// The scope, and the task selected there (its number and UUID), which stays
/// selected when it is in the scope. `say_missing`: whether a task that is
/// not is said to be missing. From the dashboard's TASKS the task was the
/// reader's choice; from PROJECTS the project was, and a task outside it is
/// no news.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Ask {
    pub filter: Vec<String>,
    pub task: Option<(i64, String)>,
    pub say_missing: bool,
}
