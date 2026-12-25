//! Issue #1086 — a note crosses the clipboard with its reference, in both
//! directions the way Word writes it: the reference is an
//! `<a style="mso-footnote-id:ftn1">` around the number, the note's text
//! stands at the end of the markup in a `<div style="mso-element:footnote"
//! id="ftn1">` and begins with such an `<a>` for its own number. Other
//! programs show both.
//!
//! Every reference pasted into the text of a document gets a note of its own
//! there. Where no note can be (a header, a note, a text box) the number stays
//! what everyone reads, and the notes' text is left out.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::html::{HtmlTarget, PastePlace, escape_text_into, find_ci, push_attr};
use crate::html_css::value_of;
use crate::html_hidden::element_end;
use crate::html_tags::{Tag, attr, next_tag, skip_past_close};
use crate::stories::{StoryRef, StoryRoot};
use crate::{
    Block, BlockPath, DocumentTree, InlineKind, LogicalPos, NoteAnchor, NoteKind, snap_offset,
};

/// Notes one fragment can bring.
const MAX_NOTES: usize = 10_000;

/// How Word spells a kind of note: in `mso-footnote-id` and in `ftn1`.
fn spelling(kind: NoteKind) -> [&'static str; 2] {
    match kind {
        NoteKind::Footnote => ["footnote", "ftn"],
        NoteKind::Endnote => ["endnote", "edn"],
    }
}

/// The note `kind` refers to, and whether its author gave it a mark.
pub(crate) fn referred(kind: &InlineKind) -> Option<(NoteAnchor, bool)> {
    let (note, id, custom) = match kind {
        InlineKind::FootnoteRef {
            id,
            custom_mark_follows,
        } => (NoteKind::Footnote, *id, *custom_mark_follows),
        InlineKind::EndnoteRef {
            id,
            custom_mark_follows,
        } => (NoteKind::Endnote, *id, *custom_mark_follows),
        _ => return None,
    };
    Some((NoteAnchor { kind: note, id }, custom))
}

/* ---- writing ----------------------------------------------------------- */

/// A note that goes along with a copy.
#[derive(Clone, Debug)]
pub struct CopiedNote {
    pub at: NoteAnchor,
    pub body: Vec<Block>,
}

impl CopiedNote {
    /// Whether one of `with` has more text than it has in `without`.
    pub fn say_more(with: &[Self], without: &[Self]) -> bool {
        let amounts = |notes: &[Self]| -> Vec<_> {
            let of = |note: &Self| crate::range_slice::amount(&note.body);
            notes.iter().map(of).collect()
        };
        amounts(with) != amounts(without)
    }
}

impl DocumentTree {
    /// The notes that `blocks`, a slice of this document, refers to: each as
    /// a copy of all of it has it, `with_hidden` with its hidden text.
    pub fn copied_notes(&self, blocks: &[Block], with_hidden: bool) -> Vec<CopiedNote> {
        fn refer(blocks: &[Block], out: &mut Vec<NoteAnchor>) {
            for block in blocks {
                match block {
                    Block::Paragraph(p) => {
                        let notes = p.inline_objects.iter().filter_map(|o| referred(&o.kind));
                        out.extend(notes.map(|(at, _)| at));
                    }
                    Block::Table(t) => {
                        for cell in t.rows.iter().flat_map(|r| &r.cells) {
                            refer(&cell.blocks, out);
                        }
                    }
                }
            }
        }
        let mut notes = Vec::new();
        refer(blocks, &mut notes);
        let mut seen = HashSet::new();
        notes.retain(|at| seen.insert(*at));
        notes.truncate(MAX_NOTES);
        let body = |at: NoteAnchor| {
            let story = StoryRef::of(StoryRoot::Note(at.kind, i32::try_from(at.id).ok()?));
            self.copied_story(&story, with_hidden)
        };
        let copy = |at| {
            Some(CopiedNote {
                at,
                body: body(at)?,
            })
        };
        notes.into_iter().filter_map(copy).collect()
    }

    /// The story at `at` as a copy of all of it has it, `with_hidden` with its
    /// hidden text.
    pub(crate) fn copied_story(&self, at: &StoryRef, with_hidden: bool) -> Option<Vec<Block>> {
        let story = self.story_tree(at)?;
        let start = LogicalPos {
            path: BlockPath::top(0),
            offset: 0,
        };
        let all = story.range_targets(&start, &story.end_of_document());
        let hidden = story.hidden_text().shown(with_hidden);
        Some(story.slice(&all, hidden))
    }
}

/// The number of the note `at`, in the text or (`own`) in front of the note:
/// `shown`, or nothing where the author's own mark follows.
pub(crate) fn push_number(at: NoteAnchor, own: bool, shown: Option<&str>, out: &mut String) {
    let ([word, short], id) = (spelling(at.kind), at.id);
    let name = format!("_{short}{id}");
    let reference = format!("_{short}ref{id}");
    let (to, from) = if own {
        (reference, name)
    } else {
        (name, reference)
    };
    let look = "color:inherit;text-decoration:none";
    out.push_str("<a");
    push_attr(out, "style", &format!("mso-{word}-id:{short}{id};{look}"));
    push_attr(out, "href", &format!("#{to}"));
    push_attr(out, "name", &from);
    out.push('>');
    if let Some(shown) = shown {
        out.push_str("<sup style=\"mso-special-character:footnote\">");
        escape_text_into(shown, out);
        out.push_str("</sup>");
    }
    out.push_str("</a>");
}

/// The text of `notes` at the end of the markup, each written by `inside`.
pub(crate) fn push_notes(
    notes: &[CopiedNote],
    out: &mut String,
    mut inside: impl FnMut(&CopiedNote, &mut String),
) {
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        let [word, short] = spelling(kind);
        let mut of_kind = notes.iter().filter(|n| n.at.kind == kind).peekable();
        if of_kind.peek().is_none() {
            continue;
        }
        out.push_str(&format!("<div style=\"mso-element:{word}-list\">"));
        for note in of_kind {
            let id = note.at.id;
            out.push_str(&format!(
                "<div style=\"mso-element:{word}\" id=\"{short}{id}\">"
            ));
            inside(note, out);
            out.push_str("</div>");
        }
        out.push_str("</div>");
    }
}

/* ---- reading ----------------------------------------------------------- */

/// The notes at the end of some markup.
#[derive(Default)]
pub(crate) struct NoteTexts<'h> {
    /// The markup of each, by the name its reference gives it.
    found: HashMap<String, (NoteKind, &'h str)>,
    /// The elements that hold them, by where they begin: the end of each.
    lists: HashMap<usize, usize>,
}

impl<'h> NoteTexts<'h> {
    pub(crate) fn of(html: &'h str) -> Self {
        let mut notes = NoteTexts::default();
        if find_ci(html, "mso-element").is_none() {
            return notes;
        }
        let (mut at, mut listed) = (0, 0);
        while let Some(tag) = next_tag(html, at) {
            at = tag.after;
            if tag.end || tag.name != "div" {
                continue;
            }
            let css = attr(tag.body, "style").unwrap_or_default();
            let (kind, list) = match value_of(&css, "mso-element") {
                Some("footnote") => (NoteKind::Footnote, false),
                Some("endnote") => (NoteKind::Endnote, false),
                Some("footnote-list") => (NoteKind::Footnote, true),
                Some("endnote-list") => (NoteKind::Endnote, true),
                _ => continue,
            };
            let within = tag.at < listed;
            if list && within {
                continue;
            }
            /* Broken markup must not cost the text behind it. */
            let Some(end) = element_end(html, tag.after, "div") else {
                return NoteTexts::default();
            };
            if !within {
                listed = end;
                notes.lists.insert(tag.at, end);
            }
            if list {
                continue;
            }
            at = end;
            let inside = &html[tag.after..end];
            let text = &inside[..inside.rfind("</").unwrap_or(0)];
            if let Some(name) = attr(tag.body, "id").filter(|_| notes.found.len() < MAX_NOTES) {
                notes.found.entry(name.into()).or_insert((kind, text));
            }
        }
        notes
    }
}

/// A note a paste brought, under the id its reference has.
#[derive(Clone, Debug)]
pub struct PastedNote {
    pub at: NoteAnchor,
    pub body: Vec<Block>,
}

/// What the notes of one fragment have come to.
#[derive(Default)]
pub(crate) struct Notes {
    /// The note whose text is being read, until its own number is met.
    within: Option<(String, NoteKind)>,
    /// Those that have a reference here, by their names in the fragment.
    taken: BTreeMap<String, NoteAnchor>,
    /// The id the next one of a kind gets.
    next: HashMap<NoteKind, u32>,
    read: Vec<PastedNote>,
}

impl Notes {
    pub(crate) fn finish(self) -> Vec<PastedNote> {
        self.read
    }
}

/// The kind and the name of the note whose number `tag` begins.
pub(crate) fn number_of(tag: &Tag<'_>) -> Option<(NoteKind, String)> {
    if tag.name != "a" || tag.closed || !tag.body.contains("mso-") {
        return None;
    }
    let css = attr(tag.body, "style")?;
    let named = |kind| {
        let property = format!("mso-{}-id", spelling(kind)[0]);
        Some((kind, value_of(&css, &property)?.trim().to_owned()))
    };
    named(NoteKind::Footnote).or_else(|| named(NoteKind::Endnote))
}

/// Behind the element that `tag` begins when it shows a number the program
/// counted. `None`: the author of the note chose its mark.
pub(crate) fn behind_counted(html: &str, tag: &Tag<'_>) -> Option<usize> {
    /* More than Word needs for one. */
    const LOOKED_AT: usize = 4096;
    let near = snap_offset(html, tag.after.saturating_add(LOOKED_AT) as u32) as usize;
    let behind = skip_past_close(&html[..near], tag.after, "a")?;
    html[tag.after..behind]
        .contains("mso-special-character")
        .then_some(behind)
}

impl HtmlTarget<'_> {
    /// Behind the notes that `tag` begins: they are read with their
    /// references, or left out where no note can be. `None`: no reference
    /// names them, so they are text like any other.
    pub(crate) fn behind_notes(&self, tag: &Tag<'_>, texts: &NoteTexts<'_>) -> Option<usize> {
        let end = *texts.lists.get(&tag.at)?;
        (self.place != PastePlace::Body || !self.notes.taken.is_empty()).then_some(end)
    }

    /// What the number of a note stands for here, `custom` when its author
    /// chose the mark that follows. `None`: it is only text.
    pub(crate) fn note_number(
        &mut self,
        (kind, name): (NoteKind, String),
        custom: impl FnOnce() -> bool,
        texts: &NoteTexts<'_>,
    ) -> Option<InlineKind> {
        if let Some((_, kind)) = self.notes.within.take_if(|(own, _)| *own == name) {
            return (!custom()).then_some(InlineKind::NoteSelfRef { kind });
        }
        let known = texts.found.get(&name).is_some_and(|(k, _)| *k == kind);
        if self.place != PastePlace::Body || !known || self.notes.taken.contains_key(&name) {
            return None;
        }
        let doc = self.document()?;
        let next = self.notes.next.entry(kind);
        let next = next.or_insert_with(|| doc.fresh_note_id(kind));
        let id = *next;
        *next = i32::try_from(id).ok()?.checked_add(1)? as u32;
        self.notes.taken.insert(name, NoteAnchor { kind, id });
        let custom_mark_follows = custom();
        Some(match kind {
            NoteKind::Footnote => InlineKind::FootnoteRef {
                id,
                custom_mark_follows,
            },
            NoteKind::Endnote => InlineKind::EndnoteRef {
                id,
                custom_mark_follows,
            },
        })
    }

    /// Read the text of every note that got a reference, with `read`.
    pub(crate) fn read_notes(
        &mut self,
        texts: &NoteTexts<'_>,
        mut read: impl FnMut(&str, &mut Self) -> Vec<Block>,
    ) {
        let place = std::mem::replace(&mut self.place, PastePlace::Note);
        for (name, at) in std::mem::take(&mut self.notes.taken) {
            let html = texts.found.get(&name).map_or("", |(_, html)| *html);
            self.notes.within = Some((name, at.kind));
            let mut body = read(html, self);
            if !matches!(body.last(), Some(Block::Paragraph(_))) {
                let line = self.document().map(DocumentTree::new_paragraph);
                body.push(Block::Paragraph(line.unwrap_or_default()));
            }
            self.notes.read.push(PastedNote { at, body });
        }
        self.notes.within = None;
        self.place = place;
    }
}

impl DocumentTree {
    /// This document with the notes a paste brought, `review` recording their
    /// text as new.
    pub fn with_pasted_notes(
        &self,
        notes: &[PastedNote],
        review: Option<crate::ReviewStamp<'_>>,
    ) -> Self {
        let mut next = self.clone();
        for note in notes {
            let mut body = note.body.clone();
            if let Some(by) = review {
                crate::tracked::stamp_container_inserted(&mut body, by.author, by.date);
            }
            next.set_note_story(note.at.kind, note.at.id as i32, body);
        }
        next
    }
}
