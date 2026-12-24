//! Documents that keep no names: `<w:removePersonalInformation/>` and
//! `<w:removeDateAndTime/>` in `word/settings.xml` (ECMA-376 Part 1
//! §17.15.1.73 / .74; Word's Document Inspector sets both).
//!
//! What the editor made, a tracked change or a comment, is written into such a
//! document by "Author" and without a time, as Word does on every save. What
//! the file already says about others keeps its bytes. The editor itself goes
//! on showing who it was until the document is closed.

use crate::parts::settings::SettingsPart;
use engine::Revision;
use std::cell::Cell;

/// Whom Word names in the place of a person.
const NOBODY: &str = "Author";

/// What the document being saved does not keep: names, times.
type Withheld = (bool, bool);

thread_local! {
    static WITHHELD: Cell<Withheld> = const { Cell::new((false, false)) };
}

/// Holds what was published for one save.
#[must_use]
pub struct Scope(Withheld);

impl Drop for Scope {
    fn drop(&mut self) {
        WITHHELD.set(self.0);
    }
}

/// From here to the end of the scope, a document with these `settings` is
/// written.
pub fn publish(settings: &SettingsPart) -> Scope {
    Scope(WITHHELD.replace((
        settings.remove_personal_information,
        settings.remove_date_and_time,
    )))
}

/// Who and when a comment made here is written with.
pub fn signature<'a>(author: &'a str, date: &'a str) -> (&'a str, &'a str) {
    let (names, times) = WITHHELD.get();
    (
        if names && !author.is_empty() {
            NOBODY
        } else {
            author
        },
        if times { "" } else { date },
    )
}

/// The document names nobody who worked on it.
pub fn names_withheld() -> bool {
    WITHHELD.get().0
}

/// Who and when a change is written with. One with an id is the file's own.
pub fn signature_of(change: &Revision) -> (&str, &str) {
    match change.id {
        Some(_) => (&change.author, &change.date),
        None => signature(&change.author, &change.date),
    }
}
