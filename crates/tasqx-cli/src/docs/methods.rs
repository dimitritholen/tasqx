//! What the guide says about each JSON API method.

use std::sync::LazyLock;

mod attached;
mod memory;
mod store;
mod tasks;
#[cfg(test)]
mod tests;

/// `(method, required params, returns)`.
pub(super) type Row = (&'static str, &'static [&'static str], &'static str);

/// The method table the JSON API page renders: `(method, required params,
/// returns)`. Single source, same reason as [`VERBS`]. Only the REQUIRED names
/// live here; the page lists every accepted name from `tasqx_core::PARAMS`. A
/// "one of" pair (`check_id` or `position`) lists both.
pub(super) static METHODS: LazyLock<Vec<Row>> = LazyLock::new(|| {
    [
        tasks::TASKS,
        attached::ATTACHED,
        memory::MEMORY,
        store::STORE,
    ]
    .concat()
});

/// The JSON API methods this guide documents — read straight off [`METHODS`].
/// Test-only, same reason as [`documented_verbs`].
#[cfg(test)]
pub(super) fn documented_methods() -> Vec<&'static str> {
    METHODS.iter().map(|(m, _, _)| *m).collect()
}
