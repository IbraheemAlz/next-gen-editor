//! Cross-references (issue #866): what the text can refer to, the `REF`,
//! `PAGEREF` and `NOTEREF` fields that do, and what such a field shows.
//!
//! A reference points at a bookmark (ECMA-376 §17.16.5.41, .42, .47). For a
//! heading, a list item, a caption or a note Word makes a hidden one,
//! `_Ref…`, over exactly the text the reference repeats; so does
//! [`DocumentTree::insert_reference`], and it uses the one that is there.
//!
//! One rule evaluates a reference when it is made and at every field
//! update: [`DocumentTree::updated_references`]. What it cannot tell (text
//! over several paragraphs, a switch it does not know, a page before the
//! first layout) keeps the cached result.

use crate::ReviewStamp;
use crate::captions::caption_number;
use crate::fields::StoryField;
use crate::nesting::for_each_paragraph_nested;
use crate::numbering::NumFmt;
use crate::style_ref::{StyleRef, StyledText};
use crate::text_input::is_break;
use crate::toc::{HeadingLevels, entry_text, entry_text_at};
use crate::{
    BlockPath, BookmarkRange, DocumentTree, Field, FieldInstruction, InlineKind, LogicalPos,
    NoteAnchor, NoteKind, PageLabels, Paragraph, SpanStyle, StoryRef, StoryRoot, TextDirection,
    VertAlign,
};
use std::cell::RefCell;
use std::collections::HashMap;

/// Something in the body a reference can name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReferenceTarget {
    pub kind: ReferenceKind,
    /// The paragraph, or the place of the note's mark in it.
    pub at: LogicalPos,
    /// What a list of targets shows: the number and the text.
    pub text: String,
    /// The level of a heading or a list item, from 1.
    pub level: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReferenceKind {
    NumberedItem,
    Heading,
    Footnote,
    Endnote,
    /// A caption, with its label.
    Caption(String),
}

/// What a reference repeats of what it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReferenceContent {
    /// The bookmarked text; a heading's, an item's, a whole caption.
    Text,
    /// The paragraph's number, with as much of the levels above it as the
    /// place of the reference needs.
    Number,
    /// The number as the paragraph shows it.
    NumberAlone,
    /// The number with every level above it.
    FullNumber,
    Page,
    /// "above" or "below".
    Position,
    /// "Figure 3".
    LabelAndNumber,
    CaptionText,
    /// A note's number, plain or as a note mark.
    NoteNumber,
    NoteMark,
}

/// What a reference needs to know that the document does not say.
#[derive(Default)]
pub struct ReferenceEnv {
    /// The page the text is on, as its number shows.
    pub pages: PageLabels,
    /// The number each note shows.
    pub notes: HashMap<NoteAnchor, String>,
}

/* Word's own words. */
const NO_SOURCE: &str = "Error! Reference source not found.";
const NO_BOOKMARK: &str = "Error! Bookmark not defined.";
const ITSELF: &str = "Error! Not a valid bookmark self-reference.";

/// The mark of a note is one object in the text.
const MARK_LEN: u32 = '\u{FFFC}'.len_utf8() as u32;

/// A reference field: the instruction, when it is one.
fn reference_code(f: &Field) -> Option<FieldInstruction> {
    if !f.is_local() || f.start >= f.end {
        return None;
    }
    let code = f.instruction_parsed();
    let known = matches!(
        code.keyword.as_str(),
        "REF" | "PAGEREF" | "NOTEREF" | "STYLEREF"
    );
    /* A table of contents keeps its own `PAGEREF`s. */
    let own = |name: &String| code.keyword == "PAGEREF" && name.starts_with("_Toc");
    (known && code.args.first().is_some_and(|n| !own(n))).then_some(code)
}

/// The note whose mark is the character at `at` of `p`.
fn note_at(p: &Paragraph, at: u32) -> Option<NoteAnchor> {
    let object = p.inline_objects.iter().find(|o| o.at == at)?;
    let (kind, id) = match &object.kind {
        InlineKind::FootnoteRef { id, .. } => (NoteKind::Footnote, *id),
        InlineKind::EndnoteRef { id, .. } => (NoteKind::Endnote, *id),
        _ => return None,
    };
    Some(NoteAnchor { kind, id })
}

fn arabic(text: &str) -> bool {
    text.chars()
        .any(|c| matches!(c, '\u{0600}'..='\u{06FF}' | '\u{0750}'..='\u{077F}'))
}

/// The two words of a reference in `here` for a place above it and one below
/// it, in the language of the text.
pub(crate) fn position_words(here: &Paragraph, there: &Paragraph) -> [&'static str; 2] {
    if here.props.direction == Some(TextDirection::Rtl)
        && (arabic(&here.text) || arabic(&there.text))
    {
        ["أعلاه", "أدناه"]
    } else {
        ["above", "below"]
    }
}

/// A numbered paragraph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) path: BlockPath,
    list: u32,
    level: u8,
    /// The number it shows.
    shown: String,
    /// Of it the numerals and what is between them: `2.1` of `Section 2.1:`.
    numerals: String,
    /// It spells the levels above it itself: "2.1".
    whole: bool,
}

/// [`Item::numerals`] of the number `shown`, spelled by the level's text
/// `spelling` (`Section %1.%2:`).
fn numerals_of(shown: &str, spelling: &str) -> String {
    let (Some(first), Some(last)) = (spelling.find('%'), spelling.rfind('%')) else {
        return shown.to_owned();
    };
    let before = spelling[..first].trim_start();
    let after = spelling.get(last + 2..).unwrap_or_default().trim_end();
    let own = shown.strip_prefix(before).unwrap_or(shown);
    own.strip_suffix(after).unwrap_or(own).trim().to_owned()
}

/// `p` at `path` with the number it shows; `None` without one, or for a
/// bullet.
pub(crate) fn numbered(doc: &DocumentTree, path: &BlockPath, p: &Paragraph) -> Option<Item> {
    let item = p.list_item?;
    let level = doc.numbering.level_for(item.num_id, item.ilvl)?;
    let shown = p.resolved_marker.as_deref()?.trim();
    if shown.is_empty() || matches!(level.num_fmt, NumFmt::Bullet | NumFmt::None) {
        return None;
    }
    Some(Item {
        path: path.clone(),
        list: item.num_id,
        level: item.ilvl,
        shown: shown.to_owned(),
        numerals: numerals_of(shown, &level.lvl_text),
        whole: (1..=item.ilvl).any(|n| level.lvl_text.contains(&format!("%{n}"))),
    })
}

/// What every reference of one pass looks up: the bookmarks by their name
/// in lower case, the numbers of the body's lists, and the texts in the styles
/// that were asked for so far (`None`: there is no such style).
pub(crate) struct Places {
    marks: HashMap<String, (StoryRef, BookmarkRange)>,
    items: Vec<Item>,
    pub(crate) styles: RefCell<HashMap<String, Option<Vec<StyledText>>>>,
}

impl Places {
    pub(crate) fn of(doc: &DocumentTree) -> Self {
        let mut marks = HashMap::new();
        for (story, mark) in doc.all_bookmarks() {
            marks
                .entry(mark.name.to_lowercase())
                .or_insert((story, mark));
        }
        let mut items = Vec::new();
        for_each_paragraph_nested(doc.blocks.iter(), &mut |path, p| {
            items.extend(numbered(doc, &path, p));
        });
        Self {
            marks,
            items,
            styles: RefCell::default(),
        }
    }

    /// The item at `path` with the ones it stands under, outermost first.
    pub(crate) fn chain(&self, path: &BlockPath) -> Vec<&Item> {
        let Some(at) = self.items.iter().position(|i| i.path == *path) else {
            return Vec::new();
        };
        let own = &self.items[at];
        let mut out = vec![own];
        let mut level = own.level;
        for item in self.items[..at].iter().rev() {
            if item.list == own.list && item.level < level {
                level = item.level;
                out.push(item);
            }
        }
        out.reverse();
        out
    }
}

impl DocumentTree {
    /// Everything in the body a reference can name, in document order; the
    /// bookmarks are [`Self::bookmarks`].
    pub fn reference_targets(&self, notes: &HashMap<NoteAnchor, String>) -> Vec<ReferenceTarget> {
        let levels = HeadingLevels::of(self);
        let hidden = self.hidden_text();
        let mut out = Vec::new();
        for_each_paragraph_nested(self.blocks.iter(), &mut |path, p| {
            let at = |offset| LogicalPos::new(path.clone(), offset);
            let text = entry_text_at(self, &path, p, &hidden);
            let number = numbered(self, &path, p);
            let with_number = match &number {
                Some(item) => format!("{} {text}", item.shown),
                None => text.clone(),
            };
            if let Some(item) = number {
                out.push(ReferenceTarget {
                    kind: ReferenceKind::NumberedItem,
                    at: at(0),
                    text: with_number.clone(),
                    level: item.level + 1,
                });
            }
            if let Some(level) = levels.level(p)
                && !text.is_empty()
            {
                out.push(ReferenceTarget {
                    kind: ReferenceKind::Heading,
                    at: at(0),
                    text: with_number,
                    level,
                });
            }
            if let Some((_, label)) = caption_number(p) {
                out.push(ReferenceTarget {
                    kind: ReferenceKind::Caption(label),
                    at: at(0),
                    text: text.clone(),
                    level: 1,
                });
            }
            for o in &p.inline_objects {
                let Some(anchor) = note_at(p, o.at) else {
                    continue;
                };
                let (kind, stories) = match anchor.kind {
                    NoteKind::Footnote => (ReferenceKind::Footnote, &self.footnote_stories),
                    NoteKind::Endnote => (ReferenceKind::Endnote, &self.endnote_stories),
                };
                let mark = notes.get(&anchor).cloned().unwrap_or_default();
                let note = i32::try_from(anchor.id)
                    .ok()
                    .and_then(|id| stories.get(&id));
                let body = note
                    .and_then(|s| s.body.iter().find_map(|b| b.as_paragraph()))
                    .map_or_else(String::new, |p| entry_text(p, &hidden));
                out.push(ReferenceTarget {
                    kind,
                    at: at(o.at),
                    text: format!("{mark} {body}").trim().to_owned(),
                    level: 1,
                });
            }
        });
        out
    }

    /// The bytes of the target at `at` that `content` repeats.
    fn referred(&self, at: &LogicalPos, content: ReferenceContent) -> Option<(u32, u32)> {
        let p = self.paragraph_at_path(&at.path)?;
        let len = p.text.len() as u32;
        let note = note_at(p, at.offset).map(|_| (at.offset, at.offset + MARK_LEN));
        let range = match content {
            ReferenceContent::NoteNumber | ReferenceContent::NoteMark => note?,
            ReferenceContent::LabelAndNumber => (0, caption_number(p)?.0.end),
            ReferenceContent::CaptionText => {
                let from = caption_number(p)?.0.end;
                let rest = p.text.get(from as usize..)?;
                let gap = rest.len() - rest.trim_start().len();
                (from + gap as u32, len)
            }
            ReferenceContent::Page | ReferenceContent::Position => note.unwrap_or((0, len)),
            _ => (0, len),
        };
        (range.0 < range.1).then_some(range)
    }

    /// The document with a bookmark over what `content` repeats of the
    /// target at `at`, and its name: a `_Ref…` one that is there, else new.
    /// `None` when nothing is there, or it has no such content.
    pub fn with_reference_mark(
        &self,
        at: &LogicalPos,
        content: ReferenceContent,
    ) -> Option<(Self, String)> {
        let (start, end) = self.referred(at, content)?;
        let place = |offset| LogicalPos::new(at.path.clone(), offset);
        let (start, end) = (place(start), place(end));
        let there = self
            .bookmarks()
            .into_iter()
            .find(|b| b.name.starts_with("_Ref") && b.start == start && b.end == end);
        if let Some(b) = there {
            return Some((self.clone(), b.name));
        }
        let name = self.fresh_bookmark_name("_Ref");
        let doc = self.with_bookmark(&StoryRef::body(), &name, &start, &end)?;
        Some((doc, name))
    }

    /// A reference to the bookmark `name` at `at` of `story` that repeats
    /// `content` of it, a link with `link`, recorded with `review`. Answers
    /// the place behind it; `None` when `at` is in no text.
    pub fn with_reference_field(
        &self,
        (story, at): (&StoryRef, &LogicalPos),
        name: &str,
        (content, link): (ReferenceContent, bool),
        env: &ReferenceEnv,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let (keyword, switch) = match content {
            ReferenceContent::Page => ("PAGEREF", ""),
            ReferenceContent::NoteNumber => ("NOTEREF", ""),
            ReferenceContent::NoteMark => ("NOTEREF", " \\f"),
            ReferenceContent::Number => ("REF", " \\r"),
            ReferenceContent::NumberAlone => ("REF", " \\n"),
            ReferenceContent::FullNumber => ("REF", " \\w"),
            ReferenceContent::Position => ("REF", " \\p"),
            _ => ("REF", ""),
        };
        let link = if link { " \\h" } else { "" };
        let instruction = format!("{keyword} {name}{switch}{link}");
        let code = FieldInstruction::parse(&instruction);
        let shown = self
            .reference_value(story, at, &code, env, &Places::of(self))
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| "0".to_owned());

        let tree = if story.is_body() {
            self.clone()
        } else {
            self.story_tree(story)?
        };
        let start = tree.paragraph_at_path(&at.path)?.snap_offset(at.offset);
        let place = LogicalPos::new(at.path.clone(), start);
        let filled = match review {
            Some(s) => {
                tree.tracked_insert_text(place.clone(), &shown, s.author.into(), s.date.into())
            }
            None => tree.insert_text(place.clone(), &shown),
        };
        let filled = filled.with_shown_text(&place, shown.len());
        let end = start + shown.len() as u32;
        let filled = filled.with_paragraph(&at.path, |p| {
            p.fields.push(Field {
                start,
                end,
                instruction,
                span: None,
                source: None,
            });
            crate::fields::sort_fields(&mut p.fields);
        })?;
        let filled = match content {
            ReferenceContent::NoteMark => filled.apply_style(
                LogicalPos::new(at.path.clone(), start),
                LogicalPos::new(at.path.clone(), end),
                SpanStyle {
                    vert_align: Some(VertAlign::Superscript),
                    ..Default::default()
                },
            ),
            _ => filled,
        };
        let out = if story.is_body() {
            filled
        } else {
            self.with_story_blocks(story, filled.blocks.iter().cloned().collect())?
        };
        Some((out, LogicalPos::new(at.path.clone(), end)))
    }

    /// Every reference shows what it refers to now; `None` when all do. The
    /// `STYLEREF`s come first: the chapter's number of a caption is one, and
    /// what refers to that caption repeats it.
    pub fn updated_references(&self, env: &ReferenceEnv) -> Option<Self> {
        if !self.has_references(|_| true) {
            return None;
        }
        let update = |doc: &Self, titles: bool| {
            let places = Places::of(doc);
            doc.with_field_results(|site: StoryField<'_>| {
                let code = reference_code(site.field)?;
                let at = LogicalPos::new(site.path.clone(), site.field.start);
                ((code.keyword == "STYLEREF") == titles)
                    .then(|| doc.reference_value(site.story, &at, &code, env, &places))?
            })
        };
        let titled = self.has_references(|keyword| keyword == "STYLEREF");
        let titled = titled.then(|| update(self, true)).flatten();
        update(titled.as_ref().unwrap_or(self), false).or(titled)
    }

    /// Whether a reference with a keyword `which` takes stands anywhere:
    /// only a `PAGEREF` needs a layout.
    pub fn has_references(&self, which: impl Fn(&str) -> bool) -> bool {
        let mut found = false;
        for (_, blocks) in self.stories() {
            for_each_paragraph_nested(blocks, &mut |_, p| {
                found |= p
                    .fields
                    .iter()
                    .filter_map(reference_code)
                    .any(|c| which(&c.keyword));
            });
        }
        found
    }

    /// What the reference `code` at `at` of `story` shows; `None` when that
    /// cannot be told.
    fn reference_value(
        &self,
        story: &StoryRef,
        at: &LogicalPos,
        code: &FieldInstruction,
        env: &ReferenceEnv,
        places: &Places,
    ) -> Option<String> {
        if code.keyword == "STYLEREF" {
            let asked = StyleRef::of(code)?;
            let (path, offset) = self.place_in_body(story, at)?;
            return places.styled(self, &asked, (&path, offset), story.is_body());
        }
        let name = code.args.first()?;
        let Some((home, mark)) = places.marks.get(&name.to_lowercase()) else {
            let missing = if code.keyword == "REF" {
                NO_SOURCE
            } else {
                NO_BOOKMARK
            };
            return Some(missing.to_owned());
        };
        /* A format that changes the letters, a note to carry along, a
        separator: not ours to guess. */
        let plain = code.switches.iter().all(|s| match s.name.as_str() {
            "h" | "p" | "n" | "r" | "w" | "f" | "t" => true,
            "*" => s.arg.as_deref().is_some_and(|a| {
                a.eq_ignore_ascii_case("MERGEFORMAT") || a.eq_ignore_ascii_case("CHARFORMAT")
            }),
            _ => false,
        });
        if !plain {
            return None;
        }
        let has = |s: &str| code.has_switch(s);
        let position = || {
            if home != story {
                return None;
            }
            let here = self.story_paragraph(story, &at.path)?;
            let there = self.story_paragraph(home, &mark.start.path)?;
            let words = position_words(&here, &there);
            let order = mark.start.path.cmp_doc_order(&at.path);
            let order = order.then(mark.start.offset.cmp(&at.offset));
            Some(words[usize::from(order.is_gt())].to_owned())
        };
        let value = match code.keyword.as_str() {
            "PAGEREF" => {
                if has("p") || !home.is_body() {
                    return None;
                }
                return env.pages.at(&mark.start).map(str::to_owned);
            }
            "NOTEREF" => {
                let p = self.story_paragraph(home, &mark.start.path)?;
                let note = p
                    .inline_objects
                    .iter()
                    .filter(|o| (mark.start.offset..mark.end.offset).contains(&o.at))
                    .find_map(|o| note_at(&p, o.at));
                match note {
                    Some(note) => env.notes.get(&note)?.clone(),
                    None => return Some(NO_BOOKMARK.to_owned()),
                }
            }
            _ if has("n") || has("r") || has("w") => {
                let here = if has("r") && story.is_body() {
                    places.chain(&at.path)
                } else {
                    Vec::new()
                };
                referred_number(code, places, (home, mark), &here)
            }
            _ if has("p") => return position(),
            _ if has("f") => return None,
            _ if home == story
                && mark.start.path == at.path
                && (mark.start.offset..mark.end.offset).contains(&at.offset) =>
            {
                return Some(ITSELF.to_owned());
            }
            _ => return self.referred_text(home, mark),
        };
        if has("p") {
            return Some(format!("{value} {}", position()?));
        }
        Some(value)
    }

    /// Where in the body the place `at` of `story` belongs: a note to its mark,
    /// a text box to its anchor. `None` for a header or a footer.
    pub(crate) fn place_in_body(
        &self,
        story: &StoryRef,
        at: &LogicalPos,
    ) -> Option<(BlockPath, u32)> {
        match (&story.root, story.boxes.first()) {
            (StoryRoot::Body, None) => Some((at.path.clone(), at.offset)),
            (StoryRoot::Body, Some((host, anchor))) => Some((host.clone(), *anchor)),
            (StoryRoot::Note(kind, id), _) => {
                let note = (*kind, u32::try_from(*id).ok()?);
                let mut found = None;
                for_each_paragraph_nested(self.blocks.iter(), &mut |path, p| {
                    if found.is_none() {
                        let own = |o: &&crate::InlineObject| {
                            note_at(p, o.at).is_some_and(|n| (n.kind, n.id) == note)
                        };
                        found = p.inline_objects.iter().find(own).map(|o| (path, o.at));
                    }
                });
                found
            }
            (StoryRoot::Header(_) | StoryRoot::Footer(_), _) => None,
        }
    }

    /// The bookmarked text a reader sees, when it is of one paragraph.
    fn referred_text(&self, home: &StoryRef, mark: &BookmarkRange) -> Option<String> {
        if mark.start.path != mark.end.path {
            return None;
        }
        let p = self.story_paragraph(home, &mark.start.path)?;
        let hidden = self.hidden_text();
        let shown = if home.is_body() {
            hidden.visible_at(self, &mark.start.path, &p)
        } else {
            hidden.visible(&p)
        };
        let (from, to) = (
            shown.to_visible(mark.start.offset) as usize,
            shown.to_visible(mark.end.offset) as usize,
        );
        let text: String = shown
            .text
            .get(from..to)?
            .chars()
            .filter(|c| *c != '\u{FFFC}')
            .map(|c| if is_break(c) { ' ' } else { c })
            .collect();
        /* An emptied bookmark: Word's answer is the same as for none. */
        Some(if text.trim().is_empty() {
            NO_SOURCE.to_owned()
        } else {
            text
        })
    }
}

/// The number of the paragraph `mark` is in: alone (`\n`), with every level
/// above it (`\w`), or with the ones the reference does not stand under
/// itself (`\r`; `here` are the reference's own). Word shows `0` for a
/// paragraph without a number.
fn referred_number(
    code: &FieldInstruction,
    places: &Places,
    (home, mark): (&StoryRef, &BookmarkRange),
    here: &[&Item],
) -> String {
    let chain = if home.is_body() {
        places.chain(&mark.start.path)
    } else {
        Vec::new()
    };
    spelled_number(&chain, here, code.has_switch("n"), code.has_switch("t"))
}

/// The number at the end of `chain`: `alone`, or with those above it that are
/// not in `here`. `numerals`: without the words around it. `0` where there is
/// none.
pub(crate) fn spelled_number(
    chain: &[&Item],
    here: &[&Item],
    alone: bool,
    numerals: bool,
) -> String {
    let Some(own) = chain.len().checked_sub(1) else {
        return "0".to_owned();
    };
    let shared = chain
        .iter()
        .zip(here)
        .take_while(|(a, b)| a.path == b.path)
        .count();
    let from = if alone { own } else { shared.min(own) };
    let mut out = String::new();
    for item in &chain[from..] {
        if item.whole {
            out.clear();
        }
        out.push_str(if numerals {
            &item.numerals
        } else {
            &item.shown
        });
    }
    out.trim_end_matches('.').to_owned()
}

#[cfg(test)]
#[path = "references_tests.rs"]
mod tests;
