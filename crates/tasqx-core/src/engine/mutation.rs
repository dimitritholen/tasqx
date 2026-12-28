//! One serialized write: `BEGIN IMMEDIATE` through commit or rollback.

use super::*;

/// Owns one serialized mutation from `BEGIN IMMEDIATE` through commit. The
/// concrete transaction remains directly usable through `Deref`, while the
/// type makes lock ownership visible in every mutating handler signature.
pub(super) struct MutationContext<'conn> {
    transaction: Transaction<'conn>,
    step: storage::Uncommitted,
}

impl<'conn> std::ops::Deref for MutationContext<'conn> {
    type Target = Transaction<'conn>;

    fn deref(&self) -> &Self::Target {
        &self.transaction
    }
}

impl MutationContext<'_> {
    pub(super) fn commit(self) -> Result<(), ApiError> {
        // `event.steps` runs a redo to see whether it goes (D394).
        if storage::rehearsing() {
            return self.rollback();
        }
        self.transaction.commit()?;
        self.step.commit();
        Ok(())
    }

    /// `store.import`'s `dry_run` (D184): every write ran, nothing is kept.
    pub(super) fn rollback(self) -> Result<(), ApiError> {
        self.transaction.rollback().map_err(ApiError::from)
    }
}

impl Engine {
    /// Begin a mutating transaction with `BEGIN IMMEDIATE` so the write lock is
    /// taken up front. This lets `busy_timeout` actually serialize racing
    /// one-shot writers instead of one hitting `SQLITE_BUSY_SNAPSHOT` on a
    /// deferred read-then-write upgrade (DESIGN §2: writers wait, don't error).
    /// Keeps the `&self` shape via `new_unchecked`.
    pub(super) fn begin_mutation(&self) -> Result<MutationContext<'_>, ApiError> {
        Ok(MutationContext {
            transaction: Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?,
            step: storage::Uncommitted::begin(),
        })
    }
}
