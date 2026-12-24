//! Issue #803 — how list items are counted and what their markers say. ONE
//! rule, for the `.docx` reader and for every list edit; the whole of it is
//! [`ListCounter::count`] + [`render_marker`].
//!
//! Word keeps one count per level of an `<w:abstractNum>`, not per
//! `<w:num>`: every num over the same definition continues the same count
//! ([MS-DOC] 2.4.6.4, *Determining Level Number of a Paragraph*: only the
//! `lsid` — the abstract definition — of a previous paragraph matters). In
//! document order, over the paragraphs of one story:
//!
//! 1. The levels above the item's own that have no number yet take their
//!    start and count as used (a list whose first item is on level 1 reads
//!    `1.1`, and its first level-0 item is then 2).
//! 2. The item's own level:
//!    - its num carries a `<w:startOverride>` for the level, and this is
//!      the num's first item on a level it overrides: that value. ONCE per
//!      num — a num first used on level 1 restarts level 1, and its next
//!      level-0 item continues the outer count;
//!    - else a running count goes on: + 1;
//!    - else the level starts anew: the num's `<w:startOverride>` when it
//!      has one (ECMA-376 §17.9.26: "as well as whenever it is
//!      restarted"), else the level's `<w:start>`.
//! 3. The levels below that restart after this one lose their number:
//!    all of them, unless their `<w:lvlRestart>` (§17.9.10) says never (0)
//!    or only after a shallower level.
//!
//! `<w:start>` and `<w:lvlRestart>` are the abstract level's: Word ignores
//! them inside an override's `<w:lvl>` (MS-OI29500 §17.9.25 b, §17.9.10 b),
//! which changes how a level looks, never where it counts.
//!
//! The standard does not say when a num's override is spent. "Once per num,
//! at its first item" is what Word's own page rendering shows (nums A, B,
//! C = start 1, D = start 7 over one definition; A A B B C C A C D B reads
//! 1 2 3 4 1 2 3 4 7 8), what [MS-DOC] step 10 describes (a num "not
//! encountered before") and what Open-Xml-PowerTools' `ListItemRetriever`
//! does.

use std::collections::{HashMap, HashSet};

use text_pipeline::SymbolFont;

use crate::numbering::{NumFmt, NumberingDefinitions};
use crate::{Block, DateLanguage, DocumentTree, Indent, ListItem, Paragraph};

/// The running counts of one story (module docs).
#[derive(Debug, Default)]
pub struct ListCounter {
    /// `abstractNumId` → the number of each of its levels, by `ilvl`;
    /// `None` = the level starts anew at its next item.
    counts: HashMap<u32, Vec<Option<i32>>>,
    /// The nums whose start overrides are spent.
    restarted: HashSet<u32>,
}

impl ListCounter {
    /// Count the next item of the story and return the numbers of its
    /// list's levels, its own (`ilvl`) and those above it always set.
    /// `None` — and nothing is counted — for a num the document does not
    /// define.
    pub fn count(
        &mut self,
        defs: &NumberingDefinitions,
        ListItem { num_id, ilvl }: ListItem,
    ) -> Option<&[Option<i32>]> {
        let num = defs.num_instances.get(&num_id)?;
        let numbers = self.counts.entry(num.abstract_num_id).or_default();
        let own = usize::from(ilvl);
        if numbers.len() <= own {
            numbers.resize(own + 1, None);
        }
        for (level, number) in numbers[..own].iter_mut().enumerate() {
            number.get_or_insert_with(|| defs.level_start(num_id, level as u8));
        }
        let start = num.start_override(ilvl);
        let restarts = start.is_some() && self.restarted.insert(num_id);
        numbers[own] = Some(match (numbers[own], start) {
            (_, Some(start)) if restarts => start,
            /* Issue #422 — a start is untrusted: saturate. */
            (Some(n), _) => n.saturating_add(1),
            (None, Some(start)) => start,
            (None, None) => defs.level_start(num_id, ilvl),
        });
        for (level, number) in numbers.iter_mut().enumerate().skip(own + 1) {
            if defs.level_restarts_after(num_id, level as u8, ilvl) {
                *number = None;
            }
        }
        Some(numbers)
    }
}

/// Issue #1015: far more characters than a marker anybody reads. Every item
/// keeps its own marker, and the template comes from the file: some kilobytes
/// of `%1` over a long list would fill the memory.
const MAX_MARKER_CHARS: usize = 255;

/// The marker of an item of `num_id` at level `ilvl` whose list's levels
/// have `numbers` ([`ListCounter::count`]), at most [`MAX_MARKER_CHARS`]
/// long; `None` for a level the document does not define.
///
/// `<w:lvlText>` is the template: `%1`…`%9` quote the number of level
/// 0…8 as that level spells it ([`NumFmt::spell`]) — decimal
/// (`decimalZero` stays) when the item's level is `<w:isLgl>` — and
/// everything else is literal. A bullet's
/// text is literal whole (MS-OI29500 §17.9.17 a); a level with no number
/// sequence (bullet, `none`) quotes as nothing ([MS-DOC] LVL); a template
/// that quotes a level BELOW its own is void (MS-OI29500 §17.9.11 c).
/// `language` is asked only for a number in words (issue #889).
pub fn render_marker(
    defs: &NumberingDefinitions,
    ListItem { num_id, ilvl }: ListItem,
    numbers: &[Option<i32>],
    language: impl Fn() -> DateLanguage,
) -> Option<String> {
    let level = defs.level_for(num_id, ilvl)?;
    if level.num_fmt == NumFmt::Bullet {
        let text = level.lvl_text.chars().take(MAX_MARKER_CHARS).collect();
        return Some(marker_in_font(level.marker_font.as_deref(), text));
    }
    let mut out = String::new();
    let mut chars = level.lvl_text.chars().peekable();
    while let Some(c) = chars.next() {
        /* In bytes, so never short of the bound; the cut is below. */
        if out.len() > MAX_MARKER_CHARS * 4 {
            break;
        }
        let quoted = match (c, chars.peek()) {
            ('%', Some(digit @ '1'..='9')) => *digit as u8 - b'1',
            _ => {
                out.push(c);
                continue;
            }
        };
        chars.next();
        if quoted > ilvl {
            out.clear();
            break;
        }
        let format = defs
            .level_for(num_id, quoted)
            .map_or(&NumFmt::Decimal, |l| &l.num_fmt);
        let format = match format {
            NumFmt::Bullet | NumFmt::None => continue,
            NumFmt::DecimalZero => format,
            _ if level.is_legal => &NumFmt::Decimal,
            _ => format,
        };
        let number = numbers.get(usize::from(quoted)).copied().flatten();
        let language = match format.has_words() {
            true => language(),
            false => DateLanguage::default(),
        };
        out.push_str(&format.spell(number.unwrap_or(0), language));
    }
    if let Some((end, _)) = out.char_indices().nth(MAX_MARKER_CHARS) {
        out.truncate(end);
        out.shrink_to_fit();
    }
    Some(marker_in_font(level.marker_font.as_deref(), out))
}

/// Issue #730 — a rendered marker as the level's font draws it: when
/// `font` is one of Word's symbol faces (Symbol, Wingdings, Wingdings 2 /
/// 3) every code of its page reads as the Unicode character it stands for
/// (`U+F0B7` in Symbol → `•`; `text_pipeline::symbol_fonts`, the ONE
/// table), any other face leaves the marker alone. So a marker is stamped
/// ([`crate::Paragraph::resolved_marker`]) already readable: layout, the
/// PDF structure tree and the text a reader copies all see `•`, while the
/// level's `lvlText` — the stored text — stays as the document wrote it.
pub fn marker_in_font(font: Option<&str>, marker: String) -> String {
    let Some(symbol_font) = font.and_then(SymbolFont::of_family) else {
        return marker;
    };
    match symbol_font.map_text(&marker) {
        std::borrow::Cow::Borrowed(_) => marker,
        std::borrow::Cow::Owned(mapped) => mapped,
    }
}

/// Issue #50 — the `(marker, indent)` stamps of a document-ordered sequence
/// of paragraphs, one pair each (`(None, None)` for a paragraph in no list).
/// `language` says what language an item is in
/// ([`DocumentTree::marker_language`]). Shared by [`resolve_markers_in_place`] (stamps
/// unconditionally) and `DocumentTree::with_list_markers_refreshed`
/// (diff-applies, so untouched paragraphs keep their `im::Vector`
/// structural sharing).
///
/// The level's `<w:ind>` (start + hanging gutter) rides along with the
/// marker text: that geometry is what separates a visible, indented
/// list from a bullet glyph painted under the first text glyph. Layout
/// falls back to it when the paragraph carries no direct indent.
pub fn compute_markers<'a>(
    paragraphs: impl IntoIterator<Item = &'a Paragraph>,
    defs: &NumberingDefinitions,
    language: impl Fn(&Paragraph) -> DateLanguage,
) -> Vec<(Option<String>, Option<Indent>)> {
    let mut counter = ListCounter::default();
    let stamp = |p: &Paragraph| {
        let Some(item) = p.list_item else {
            return (None, None);
        };
        let marker = counter
            .count(defs, item)
            .and_then(|numbers| render_marker(defs, item, numbers, || language(p)));
        let level = defs.level_for(item.num_id, item.ilvl);
        (marker, level.map(|l| l.indent))
    };
    paragraphs.into_iter().map(stamp).collect()
}

/// [`compute_markers`] of bare items, for the tests of how lists count.
#[cfg(test)]
pub(crate) fn compute_item_markers(
    items: &[Option<ListItem>],
    defs: &NumberingDefinitions,
) -> Vec<(Option<String>, Option<Indent>)> {
    let paragraph = |list_item: &Option<ListItem>| Paragraph {
        list_item: *list_item,
        ..Paragraph::default()
    };
    let paragraphs: Vec<Paragraph> = items.iter().map(paragraph).collect();
    compute_markers(&paragraphs, defs, |_| DateLanguage::default())
}

/// Sprint 13 (#12) — stamp [`Paragraph::resolved_marker`] and
/// `resolved_list_indent` on every paragraph of one story, given in
/// document order ([`compute_markers`]). Answers whether one of them changed.
pub fn resolve_markers_in_place(
    paragraphs: &mut [&mut Paragraph],
    defs: &NumberingDefinitions,
    language: impl Fn(&Paragraph) -> DateLanguage,
) -> bool {
    let stamps = compute_markers(paragraphs.iter().map(|p| &**p), defs, language);
    let mut changed = false;
    for (para, (marker, indent)) in paragraphs.iter_mut().zip(stamps) {
        changed |= para.resolved_marker != marker || para.resolved_list_indent != indent;
        para.resolved_marker = marker;
        para.resolved_list_indent = indent;
    }
    changed
}

impl DocumentTree {
    /// Stamp the items of every story again, text boxes included: the
    /// definitions changed under them (a session recovered by a build that
    /// reads more of the file, issue #887), or their numbers are words and
    /// the styles that say in which language have only been read now (the
    /// `.docx` reader, issue #889).
    pub fn restamp_lists(&mut self) {
        let defs = self.numbering.clone();
        let read = self.clone();
        if defs.num_instances.is_empty() {
            return;
        }
        let mut body: Vec<Block> = self.blocks.iter().cloned().collect();
        let bands = self.headers.values_mut().chain(self.footers.values_mut());
        let notes = self
            .footnote_stories
            .values_mut()
            .chain(self.endnote_stories.values_mut())
            .map(|note| &mut note.body);
        for story in bands.chain(notes).chain([&mut body]) {
            resolve_story_markers(story, &defs, |p| read.marker_language(p));
        }
        self.blocks = body.into_iter().collect();
    }

    /// [`Self::restamp_lists`] of every story but the body's own paragraphs: a
    /// style put items into a list, or took them out (issue #1224). A block
    /// without a text box stays the one it was.
    pub(crate) fn restamp_other_stories(&mut self) {
        let defs = self.numbering.clone();
        if defs.num_instances.is_empty() {
            return;
        }
        let read = self.clone();
        let language = |p: &Paragraph| read.marker_language(p);
        for (i, block) in read.blocks.iter().enumerate() {
            let mut boxes = false;
            crate::for_each_paragraph_nested([block], &mut |_, p| {
                boxes |= p
                    .inline_objects
                    .iter()
                    .any(|o| o.stories().next().is_some());
            });
            if boxes {
                let mut stamped = block.clone();
                let own = std::slice::from_mut(&mut stamped);
                let mut paragraphs = crate::rendered_paragraphs_mut(own.iter_mut());
                if stamp_text_boxes(&mut paragraphs, &defs, language) {
                    self.blocks.set(i, stamped);
                }
            }
        }
        let bands = self.headers.values_mut().chain(self.footers.values_mut());
        for story in bands {
            resolve_story_markers(story, &defs, language);
        }
        for notes in [&mut self.footnote_stories, &mut self.endnote_stories] {
            if !notes.is_empty() {
                for note in notes.values_mut() {
                    resolve_story_markers(&mut note.body, &defs, language);
                }
            }
        }
    }
}

/// [`resolve_markers_in_place`] over a whole story's blocks: its own
/// paragraphs and its table cells' at any depth, in document order (issue
/// #509). A text box is a story of its own, numbered on its own (issue
/// #758), exactly as it is when it is edited. The `.docx` reader's call, per
/// part. Answers whether a marker changed.
pub fn resolve_story_markers(
    blocks: &mut [Block],
    defs: &NumberingDefinitions,
    language: impl Fn(&Paragraph) -> DateLanguage + Copy,
) -> bool {
    let mut paragraphs = crate::rendered_paragraphs_mut(blocks.iter_mut());
    let own = resolve_markers_in_place(&mut paragraphs, defs, language);
    stamp_text_boxes(&mut paragraphs, defs, language) || own
}

/// [`resolve_story_markers`] of the text boxes anchored in `paragraphs`.
fn stamp_text_boxes(
    paragraphs: &mut [&mut Paragraph],
    defs: &NumberingDefinitions,
    language: impl Fn(&Paragraph) -> DateLanguage + Copy,
) -> bool {
    let mut changed = false;
    for object in paragraphs.iter_mut().flat_map(|p| &mut p.inline_objects) {
        for story in object.stories_mut() {
            changed |= resolve_story_markers(&mut story.body, defs, language);
        }
    }
    changed
}
