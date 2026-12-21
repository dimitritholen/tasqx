//! D196's semantic index: reconcile, the guard, the lock, the cache, and
//! every write path leaving the index right by doing only its own SQL.

#[cfg(test)]
mod fixtures;
#[cfg(test)]
mod freshness;
#[cfg(test)]
mod ranking;
#[cfg(test)]
mod refused_writes;
#[cfg(test)]
mod storing;
