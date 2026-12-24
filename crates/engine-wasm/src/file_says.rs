//! Issue #127 — what the file says of itself (`docProps/core.xml`): who made
//! it and when, who saved it last and when, how often. An opened file keeps
//! what it says until a save has something new in it; a document made here
//! begins to say it with its first save. An old `.doc`, a text or a page of
//! HTML was made by somebody else at another time, and nobody here knows more.
//!
//! The time is the one the command brought (`SetRenderDate`), and only with
//! the distance of that clock from UTC, in which a file counts: without it a
//! save says nothing. The name is the one the user gave for comments and
//! changes: as long as they gave none, the file names nobody.

use super::*;
use engine::file_record::{FileRecord, Moment};
use serde::{Deserialize, Serialize};

/// Whom the engine signs with until somebody says who they are.
const NOBODY: &str = "You";

/// The record of the open document, in the crash snapshot too.
#[derive(Serialize, Deserialize, Debug, Clone, Default, PartialEq)]
#[serde(default)]
pub(crate) struct FileSays {
    record: FileRecord,
    /// The document was made here, it was in no file before.
    made: bool,
    /// A save here wrote it.
    written: bool,
    /// The document was changed since it was opened or saved: in a snapshot.
    changed: bool,
    /// [`Engine::mutation_seq`] when it was opened or saved.
    #[serde(skip)]
    seq: u64,
    /// How many minutes the clock in force is ahead of UTC.
    #[serde(skip)]
    pub(crate) utc_offset: Option<i32>,
    /// A save changed what the page may show (issue #1068).
    #[serde(skip)]
    to_paint: bool,
}

impl FileSays {
    /// What the next save writes; `None` as long as the file's own part, or
    /// none, is right.
    pub(crate) fn to_write(&self) -> Option<&FileRecord> {
        self.written.then_some(&self.record)
    }

    /// For a crash snapshot: what an opened file does not say itself. Whether
    /// the document was changed is seen from the snapshot having steps to
    /// `undo`, but a long document's has none, nor one that was protected.
    pub(crate) fn captured(&self, seq: u64, undo: bool) -> Option<FileSays> {
        let changed = self.changed || self.seq != seq;
        let says = self.made || self.written || changed != undo;
        says.then(|| FileSays {
            changed,
            ..self.clone()
        })
    }
}

impl Engine {
    /// Another document is open: it says what its file says.
    pub(crate) fn read_file_says(&mut self) {
        let package = self.undo.current().source_package.as_deref();
        let core = package.and_then(|p| {
            let get = |name: &str| p.entry(name);
            let name = format_docx::opc::part_names::PartNames::core_props_name(&get);
            format_docx::parts::core_props::parse_core_props_xml(p.entry(&name)?).ok()
        });
        self.file_says = FileSays {
            record: core.unwrap_or_default().record,
            seq: self.mutation_seq,
            utc_offset: self.file_says.utc_offset,
            ..FileSays::default()
        };
    }

    /// The document is a new one, made now.
    pub(crate) fn note_made(&mut self) {
        self.file_says.made = true;
        self.file_says.record.created = self.now();
    }

    /// What a snapshot kept; without that, `edited` says whether the document
    /// has a history.
    pub(crate) fn restore_file_says(&mut self, kept: Option<FileSays>, edited: bool) {
        self.file_says = match kept {
            Some(says) => FileSays {
                seq: self.mutation_seq,
                utc_offset: self.file_says.utc_offset,
                ..says
            },
            None => FileSays {
                changed: edited,
                ..self.file_says.clone()
            },
        };
    }

    /// Set the clock with `set`; it is `east` minutes ahead of UTC. The pages
    /// that waited for theirs ([`Self::saving`]) are painted with it.
    pub(crate) fn with_utc_offset(
        &mut self,
        east: Option<i32>,
        set: impl FnOnce(&mut Self) -> Event,
    ) -> Event {
        if east.is_some_and(|east| east.unsigned_abs() >= 24 * 60) {
            return Event::error_kind(
                bridge::ErrorKind::OutOfRange,
                "SetRenderDate: utc_offset is a day or more",
            );
        }
        let reply = set(self);
        if !matches!(reply, Event::Error { .. }) {
            self.file_says.utc_offset = east;
            if std::mem::take(&mut self.file_says.to_paint) {
                self.dirty.invalidate(full_page_rect(self.scale()));
                /* Behind a crash the fonts are still on their way. */
                let _ = self.maybe_repaint_result();
            }
        }
        reply
    }

    /// Issue #1068 — when the file was made, saved and printed last, as the
    /// clock in force shows it. Its distance from UTC is today's: a time of
    /// the other half of the year can be an hour off where the clock changes.
    pub(crate) fn file_times(&self) -> engine::FileTimes {
        let FileSays {
            record, utc_offset, ..
        } = &self.file_says;
        let shown = |m: Option<Moment>| Some(m?.on_clock((*utc_offset)?));
        engine::FileTimes {
            created: shown(record.created),
            saved: shown(record.saved),
            printed: shown(record.printed),
        }
    }

    /// The time the command brought.
    fn now(&self) -> Option<Moment> {
        let (hour, minute, second) = self.render_clock?;
        let time = [hour, minute, second.unwrap_or_default()];
        Moment::of_clock((self.render_date?, time), self.file_says.utc_offset?)
    }

    fn given_name(&self) -> Option<String> {
        let name = self.review_author.trim();
        (!name.is_empty() && name != NOBODY).then(|| name.to_owned())
    }

    /// Who made the document: its file says so, and one made here is by whoever
    /// writes it.
    pub(crate) fn document_author(&self) -> Option<String> {
        let says = &self.file_says;
        let said = self.undo.current().settings.author.clone();
        said.or_else(|| says.record.author.clone())
            .or_else(|| self.given_name().filter(|_| says.made))
    }

    /// Write a Word file with `save`, one save more than before when it has
    /// something new in it. A save that failed was none.
    ///
    /// Issue #1068 — SAVEDATE on the page is this save's then. But the clock in
    /// force is this save's as well, and TIME on the page is not: the pages wait
    /// for the clock they were painted with, which the shell puts back behind a
    /// save (`clockAfter` in `render-clock.ts`).
    pub(crate) fn saving(&mut self, save: impl FnOnce(&Self) -> Event) -> Event {
        let before = self.file_says.clone();
        self.note_save();
        let reply = save(self);
        if matches!(reply, Event::Error { .. }) {
            self.file_says = before;
        } else if self.file_says.record != before.record && self.undo.current().shows_file_times() {
            self.file_says.to_paint = true;
        }
        reply
    }

    fn note_save(&mut self) {
        let says = &self.file_says;
        let made = says.made;
        let changed = says.changed || says.seq != self.mutation_seq;
        let first = made && !says.written;
        let Some(now) = self.now().filter(|_| changed || first) else {
            return;
        };
        let author = self.document_author().filter(|_| made);
        let name = self.given_name();
        let seq = self.mutation_seq;
        let says = &mut self.file_says;
        let record = &mut says.record;
        record.author = author;
        record.created = record.created.or(made.then_some(now));
        record.saved = Some(now);
        record.saved_by = name;
        record.revision = Some(record.revision.unwrap_or_default().saturating_add(1));
        (says.written, says.changed, says.seq) = (true, false, seq);
    }

    /// The information a PDF gets, with the author of a document made here,
    /// whom no part of a package names yet.
    pub(crate) fn pdf_metadata(&self, doc: &DocumentTree) -> format_pdf::DocumentMetadata {
        let said = pdf_semantics::document_metadata(doc);
        format_pdf::DocumentMetadata {
            author: said.author.clone().or_else(|| self.document_author()),
            ..said
        }
    }
}
