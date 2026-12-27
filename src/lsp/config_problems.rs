//! What is wrong with the configuration, as the client gets to read it.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

/// The configuration problems found since the configuration was last loaded.
///
/// The configuration is resolved for every request and by the background index
/// worker, so a problem is met far more often than it is worth telling, and at
/// moments when no message can be sent. It is therefore recorded where it is met,
/// and what is new goes to the client with
/// [`send_config_problems`](super::RumdlLanguageServer::send_config_problems).
///
/// Clones share one list.
#[derive(Clone, Default)]
pub(crate) struct ConfigProblems(Arc<Mutex<Recorded>>);

#[derive(Default)]
struct Recorded {
    seen: HashSet<String>,
    unsent: Vec<String>,
}

impl ConfigProblems {
    /// Record a problem, unless it already was since the last [`Self::clear`].
    pub(super) fn add(&self, problem: String) {
        let mut recorded = self.lock();
        if recorded.seen.insert(problem.clone()) {
            log::warn!("{problem}");
            recorded.unsent.push(problem);
        }
    }

    /// Forget every problem. A reload can fix one and bring back another, so each
    /// is worth telling again.
    pub(super) fn clear(&self) {
        *self.lock() = Recorded::default();
    }

    /// The problems no earlier call returned, in the order they were found.
    pub(super) fn take_unsent(&self) -> Vec<String> {
        std::mem::take(&mut self.lock().unsent)
    }

    /// Every problem since the last [`Self::clear`], told or not.
    #[cfg(test)]
    pub(super) fn recorded(&self) -> Vec<String> {
        self.lock().seen.iter().cloned().collect()
    }

    fn lock(&self) -> MutexGuard<'_, Recorded> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}
