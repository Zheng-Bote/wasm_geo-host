//! Lock helpers that never panic (constitution, strict rule 5).
//! A poisoned mutex only means another thread panicked while holding it; the guarded data in
//! the host are in-memory caches and counters, `media.db` stays the source of truth, so the
//! host continues with the inner value.
use std::sync::{Mutex, MutexGuard, PoisonError};

pub fn lock_unpoisoned<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn into_inner_unpoisoned<T>(m: Mutex<T>) -> T {
    m.into_inner().unwrap_or_else(PoisonError::into_inner)
}
