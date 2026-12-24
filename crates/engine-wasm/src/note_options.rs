//! Issue #1339 — how notes are numbered, on the wire: the command that says it,
//! and what the dialog shows of the caret's section. What a choice does is the
//! model's (`engine::note_options`).

use super::list_format::number_format;
use super::*;
use bridge::LineNumberRestart as Restart;
use engine::numbering::NumFmt;
use engine::{
    MAX_NOTE_START, NoteKind, NoteNumRestart, NoteNumbering, PageNumFormat, SectionScope,
};

const RESTARTS: [(Restart, NoteNumRestart); 3] = [
    (Restart::Continuous, NoteNumRestart::Continuous),
    (Restart::EachSection, NoteNumRestart::EachSect),
    (Restart::EachPage, NoteNumRestart::EachPage),
];

/// `numbering` as the model takes it, or why it is none.
fn read(
    kind: NoteKind,
    numbering: bridge::NoteNumbering,
) -> Result<NoteNumbering, (bridge::ErrorKind, String)> {
    let bridge::NoteNumbering {
        format,
        pattern,
        start_at: start,
        restart,
    } = numbering;
    let wrong = |why: String| (bridge::ErrorKind::InvalidArgument, why);
    let (format, pattern) = match number_format(&format, pattern).map_err(wrong)? {
        NumFmt::Custom(pattern) => (PageNumFormat::Decimal, Some(pattern)),
        format => (PageNumFormat::from_token(format.token()), None),
    };
    if !(1..=MAX_NOTE_START).contains(&start) {
        let why = format!("the first number is one of 1 to {MAX_NOTE_START}");
        return Err((bridge::ErrorKind::OutOfRange, why));
    }
    let known = RESTARTS.iter().find(|(wire, _)| *wire == restart);
    let restart = known.map_or_else(Default::default, |(_, restart)| *restart);
    if kind == NoteKind::Endnote && restart == NoteNumRestart::EachPage {
        return Err(wrong("endnotes do not count anew on every page".into()));
    }
    Ok(NoteNumbering {
        format,
        pattern,
        start,
        restart,
    })
}

impl Engine {
    /// `Command::SetNoteNumbering`.
    pub(crate) fn do_set_note_numbering(
        &mut self,
        endnotes: bool,
        numbering: bridge::NoteNumbering,
        whole_document: bool,
    ) -> Event {
        const NAME: &str = "SetNoteNumbering";
        let kind = if endnotes {
            NoteKind::Endnote
        } else {
            NoteKind::Footnote
        };
        let numbering = match read(kind, numbering) {
            Ok(numbering) => numbering,
            Err((why, detail)) => return Event::error_kind(why, format!("{NAME}: {detail}")),
        };
        let scope = if whole_document {
            SectionScope::Document
        } else {
            match self.section_scope(NAME, None) {
                Ok(scope) => scope,
                Err(e) => return *e,
            }
        };
        let doc = self.undo.current();
        let doc = doc.try_set_note_numbering(&scope, kind, &numbering, self.tracking_changes);
        let before = self.undo.revision();
        let reply = self.commit_page_setup(doc);
        self.said_when_changed(before, "Note numbering changed", reply)
    }

    /// How the notes of `section` are numbered, unless as Word does it by
    /// itself.
    pub(crate) fn note_numbering_shown(
        &self,
        kind: NoteKind,
        section: &engine::Section,
    ) -> Option<bridge::NoteNumbering> {
        let doc = self.undo.current();
        let shown = doc.resolved_note_props(kind, Some(section)).numbering();
        if shown == NoteNumbering::usual(kind) {
            return None;
        }
        let known = RESTARTS.iter().find(|(_, model)| *model == shown.restart);
        Some(bridge::NoteNumbering {
            format: match shown.pattern {
                Some(_) => "custom".to_owned(),
                None => shown.format.token().to_owned(),
            },
            pattern: shown.pattern,
            start_at: shown.start,
            restart: known.map_or(Restart::Continuous, |(wire, _)| *wire),
        })
    }
}
