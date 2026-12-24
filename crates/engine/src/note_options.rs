//! Issue #1339 — how the notes of a document are numbered, chosen by command:
//! the format, the first number, where the count begins again.
//!
//! A file says it in two places: every section for itself, and `settings.xml`
//! for what a section does not say ([`DocumentTree::resolved_note_props`]).
//! A choice for the whole document goes into both, as Word writes one: whoever
//! reads one of them alone shows the same numbers. In review mode only the
//! sections take it, because only they have a record to be rejected by
//! ([`crate::SectionChange`]).

use crate::counter_format::spell_pattern;
use crate::{
    DateLanguage, DocumentTree, NoteKind, NoteNumRestart, NotePosition, NoteProps, PageNumFormat,
    ResolvedNoteProps, SectionProps, SectionScope,
};

/// The largest first number of a kind of notes ([MS-DOC] 2.6.4).
pub const MAX_NOTE_START: u32 = 16_383;

/// How one kind of notes is numbered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteNumbering {
    pub format: PageNumFormat,
    /// Wins over `format` ([`NoteProps::num_pattern`]).
    pub pattern: Option<String>,
    pub start: u32,
    pub restart: NoteNumRestart,
}

impl NoteNumbering {
    /// What Word does where nothing is said: 1, 2, 3 and i, ii, iii, through
    /// the whole document.
    pub fn usual(kind: NoteKind) -> Self {
        NoteProps::default().resolved(kind).numbering()
    }

    /// The same marks? Beside a pattern the format is only what is fallen back
    /// to.
    fn writes_like(&self, other: &Self) -> bool {
        match (&self.pattern, &other.pattern) {
            (Some(own), Some(other)) => own == other,
            (None, None) => self.format == other.format,
            _ => false,
        }
    }

    /// Make `props`, which show `shown`, say this.
    fn say_in(&self, props: &mut NoteProps, shown: &Self) {
        if !self.writes_like(shown) {
            props.num_format = Some(self.format);
            props.num_pattern.clone_from(&self.pattern);
        }
        if self.start != shown.start {
            props.num_start = Some(self.start);
        }
        if self.restart != shown.restart {
            props.num_restart = Some(self.restart);
        }
    }
}

impl NoteProps {
    /// These properties of the notes of `kind`, Word's own values where they
    /// say nothing. A bullet counts in decimal (MS-OI29500 §17.11.17,
    /// §17.11.18).
    pub fn resolved(&self, kind: NoteKind) -> ResolvedNoteProps {
        let (position, format) = match kind {
            NoteKind::Footnote => (NotePosition::PageBottom, PageNumFormat::Decimal),
            NoteKind::Endnote => (NotePosition::DocEnd, PageNumFormat::LowerRoman),
        };
        ResolvedNoteProps {
            position: self.position.unwrap_or(position),
            num_format: match self.num_format.unwrap_or(format) {
                PageNumFormat::Bullet => PageNumFormat::Decimal,
                format => format,
            },
            num_pattern: self.num_pattern.clone(),
            num_start: self.num_start.unwrap_or(1).max(1),
            num_restart: self.num_restart.unwrap_or_default(),
        }
    }
}

impl ResolvedNoteProps {
    /// The mark of the note that counts as number `n`.
    pub fn mark(&self, n: u32, language: DateLanguage) -> String {
        match &self.num_pattern {
            Some(pattern) => spell_pattern(pattern, n.into(), language),
            None => self.num_format.render(n, language),
        }
    }

    pub fn numbering(&self) -> NoteNumbering {
        NoteNumbering {
            format: self.num_format,
            pattern: self.num_pattern.clone(),
            start: self.num_start,
            restart: self.num_restart,
        }
    }
}

impl SectionProps {
    fn note_props_mut(&mut self, kind: NoteKind) -> &mut NoteProps {
        match kind {
            NoteKind::Footnote => &mut self.footnote_props,
            NoteKind::Endnote => &mut self.endnote_props,
        }
    }
}

impl DocumentTree {
    /// What the document says of the notes of `kind` for all its sections.
    pub fn note_props(&self, kind: NoteKind) -> &NoteProps {
        match kind {
            NoteKind::Footnote => &self.footnote_props,
            NoteKind::Endnote => &self.endnote_props,
        }
    }

    /// Number the notes of `kind` in the sections of `scope` like this.
    /// `None` when they are numbered so already. `reviewed`: the change is one
    /// to be accepted or rejected.
    pub fn try_set_note_numbering(
        &self,
        scope: &SectionScope,
        kind: NoteKind,
        numbering: &NoteNumbering,
        reviewed: bool,
    ) -> Option<Self> {
        let below = self.note_props(kind).clone();
        let shows = |own: &NoteProps, below: &NoteProps| {
            let props = own.inherit_from(below).resolved(kind);
            props.numbering()
        };
        self.try_update_sections_in(scope, |section| {
            let own = section.note_props_mut(kind);
            numbering.say_in(own, &shows(own, &below));
        })?;
        let mut next = self.clone();
        let whole = *scope == SectionScope::Document;
        if whole && !reviewed {
            let shown = shows(&below, &NoteProps::default());
            let props = match kind {
                NoteKind::Footnote => &mut next.footnote_props,
                NoteKind::Endnote => &mut next.endnote_props,
            };
            numbering.say_in(props, &shown);
        }
        let below = next.note_props(kind).clone();
        let sections = next.try_update_sections_in(scope, |section| {
            let own = section.note_props_mut(kind);
            numbering.say_in(own, &shows(own, &below));
            if whole {
                numbering.say_in(own, &shows(own, &NoteProps::default()));
            }
        });
        Some(sections.unwrap_or(next))
    }
}
