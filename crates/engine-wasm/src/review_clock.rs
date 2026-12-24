//! Issue #831 — what time a change is recorded at. A command has ONE time, read
//! when it first records something, so all its records say the same.
//!
//! The worker asks for it behind the command ([`Engine::review_clock`]) and
//! keeps it in the command's row of the journal (`recordedAt`,
//! `ts/src/engine/journal-safe.ts`); a replay sends it in front of the command
//! (`SetReviewIdentity { next_only }`). So a crash recovery records at the
//! time the change was made, and finds it again: a change is named by its
//! author, its time and its text, so a decision that was made after it, in the
//! same stretch of the journal, met another name.

use std::cell::RefCell;

use super::now_iso8601;

#[derive(Default)]
pub(crate) struct CommandClock {
    /// The time of the running command, once it asked.
    now: RefCell<Option<String>>,
    /// The time the next command gets.
    next: Option<String>,
}

impl CommandClock {
    /// Another command begins.
    pub(crate) fn begin(&mut self) {
        *self.now.get_mut() = self.next.take();
    }

    pub(crate) fn set_next(&mut self, time: String) {
        self.next = Some(time).filter(|t| !t.is_empty());
    }

    pub(crate) fn now(&self) -> String {
        let mut now = self.now.borrow_mut();
        now.get_or_insert_with(now_iso8601).clone()
    }

    /// The time the command read, if it did.
    pub(crate) fn read(&self) -> Option<String> {
        self.now.borrow().clone()
    }
}
