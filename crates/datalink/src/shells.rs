//! The shells one renderer connection has open on the machine.
//!
//! They belong to the connection, not to the app: a window that closes or reloads
//! takes its shells with it, so none is left running on the machine with nobody to
//! see it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use disrupt_machine::Shell;

/// The most shells one connection may have open at once.
pub(crate) const MOST_SHELLS: usize = 8;

/// The shells one connection has open, by the number it was given for each.
#[derive(Clone, Default)]
pub(crate) struct Shells(Arc<Mutex<Open>>);

#[derive(Default)]
struct Open {
    /// The number the next shell is given. Never reused, so a request for a shell
    /// that has ended cannot reach a newer one.
    next: u32,
    shells: HashMap<u32, Arc<Shell>>,
}

impl Shells {
    /// Keeps `shell` and gives back its number, or `None` when the connection has as
    /// many open as it may, in which case `shell` is closed. A shell being closed
    /// does not count.
    pub(crate) fn add(&self, shell: Shell) -> Option<u32> {
        let mut open = self.lock();
        let running = open.shells.values().filter(|s| !s.is_closing()).count();
        if running >= MOST_SHELLS {
            shell.close();
            return None;
        }
        open.next += 1;
        let number = open.next;
        open.shells.insert(number, Arc::new(shell));
        Some(number)
    }

    /// The shell numbered `number`, while it is open.
    pub(crate) fn get(&self, number: u32) -> Option<Arc<Shell>> {
        self.lock().shells.get(&number).cloned()
    }

    /// Forgets the shell numbered `number`, once a read has seen it end.
    pub(crate) fn remove(&self, number: u32) -> Option<Arc<Shell>> {
        self.lock().shells.remove(&number)
    }

    /// Closes every shell, as the connection ends.
    pub(crate) fn close_all(&self) {
        let shells: Vec<_> = self.lock().shells.drain().collect();
        for (_, shell) in shells {
            shell.close();
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Open> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Closes a connection's shells when dropped, however the connection ends.
pub(crate) struct CloseOnDrop(pub(crate) Shells);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        self.0.close_all();
    }
}
