//! Per-task AI token accounting (DESIGN.md §10, #11-#13):
//! the `token.add` mutation, its read surfaces (task.get, export), the D12
//! round trip, and the no-rev-bump rule that keeps async attribution from
//! breaking a client's `expected_rev`.
//!
//! Each module in `tokens/` holds one subject; what more than one of them needs
//! is in `tokens/support.rs`.

mod common;

#[path = "tokens/attribution.rs"]
mod attribution;
#[path = "tokens/export_import.rs"]
mod export_import;
#[path = "tokens/locate.rs"]
mod locate;
#[path = "tokens/locate_claims.rs"]
mod locate_claims;
#[path = "tokens/measurement.rs"]
mod measurement;
#[path = "tokens/otlp.rs"]
mod otlp;
#[path = "tokens/recompute.rs"]
mod recompute;
#[path = "tokens/recompute_conflicts.rs"]
mod recompute_conflicts;
#[path = "tokens/recompute_downgrade.rs"]
mod recompute_downgrade;
#[path = "tokens/recompute_order.rs"]
mod recompute_order;
#[path = "tokens/support.rs"]
mod support;
#[path = "tokens/task_done.rs"]
mod task_done;
#[path = "tokens/token_add.rs"]
mod token_add;
#[path = "tokens/token_correct.rs"]
mod token_correct;
#[path = "tokens/token_remove.rs"]
mod token_remove;
