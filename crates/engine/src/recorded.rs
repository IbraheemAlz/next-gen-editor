//! What the recorded changes of properties share (`<w:pPrChange>`,
//! `<w:sectPrChange>`, `<w:tblPrChange>`, …): each holds, inside the
//! properties as they are, the properties as they were, and who changed them.

use std::cell::Cell;

use serde::{Deserialize, Deserializer};

use crate::{Revision, RevisionKind};

/// Issue #662 — who records a change made in the editor, and when: its
/// `w:author` / `w:date`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReviewStamp<'a> {
    pub author: &'a str,
    pub date: &'a str,
}

impl ReviewStamp<'_> {
    /// The record of a change of properties: of no text, so `start` / `end`
    /// are unused, and no `w:id` yet (the writer finds one).
    pub(crate) fn format_change(self) -> Revision {
        Revision {
            start: 0,
            end: 0,
            kind: RevisionKind::FormatChange,
            author: self.author.to_owned(),
            date: self.date.to_owned(),
            id: None,
            prev_attrs: None,
            move_name: None,
        }
    }
}

thread_local! {
    /// Set while the properties a record holds are being decoded.
    static DECODING: Cell<bool> = const { Cell::new(false) };
}

/// Issue #378 — `#[serde(deserialize_with)]` for a field that holds a
/// recorded change: recorded properties hold no change of their own (the
/// reader reads none, no command makes one), so one nested in them can only
/// come from a corrupt or hostile snapshot. It is skipped as an untyped value
/// (`IgnoredAny`, a few hundred bytes of stack per container, bounded by
/// `snapshot::MAX_PAYLOAD_DEPTH`) and decodes as `None`: the type's own
/// recursion (properties → change → properties → …) never reaches a second
/// typed level, so neither the decoder nor the `Clone` / `Drop` / serde glue
/// after it walks a chain.
pub(crate) fn de_change<'de, D, T>(deserializer: D) -> Result<Option<Box<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    if DECODING.get() {
        serde::de::IgnoredAny::deserialize(deserializer)?;
        return Ok(None);
    }
    /* Cleared however the inner decode ends (an error unwinds through
    here as a returned `Err`, a panic through the guard's drop). */
    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            DECODING.set(false);
        }
    }
    DECODING.set(true);
    let _reset = Reset;
    Option::<Box<T>>::deserialize(deserializer)
}
