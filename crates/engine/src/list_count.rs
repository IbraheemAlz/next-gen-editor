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
use crate::{Block, DocumentTree, Indent, ListItem, Paragraph};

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
pub fn render_marker(
    defs: &NumberingDefinitions,
    num_id: u32,
    ilvl: u8,
    numbers: &[Option<i32>],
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
        out.push_str(&format.spell(number.unwrap_or(0)));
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
/// of paragraph list bindings, one pair per input item (`(None, None)` for
/// a paragraph in no list). Shared by [`resolve_markers_in_place`] (stamps
/// unconditionally) and `DocumentTree::with_list_markers_refreshed`
/// (diff-applies, so untouched paragraphs keep their `im::Vector`
/// structural sharing).
///
/// The level's `<w:ind>` (start + hanging gutter) rides along with the
/// marker text: that geometry is what separates a visible, indented
/// list from a bullet glyph painted under the first text glyph. Layout
/// falls back to it when the paragraph carries no direct indent.
pub fn compute_markers(
    items: &[Option<ListItem>],
    defs: &NumberingDefinitions,
) -> Vec<(Option<String>, Option<Indent>)> {
    let mut counter = ListCounter::default();
    items
        .iter()
        .map(|item| {
            let Some(item) = *item else {
                return (None, None);
            };
            let ListItem { num_id, ilvl } = item;
            let marker = counter
                .count(defs, item)
                .and_then(|numbers| render_marker(defs, num_id, ilvl, numbers));
            (marker, defs.level_for(num_id, ilvl).map(|l| l.indent))
        })
        .collect()
}

/// Sprint 13 (#12) — stamp [`Paragraph::resolved_marker`] and
/// `resolved_list_indent` on every paragraph of one story, given in
/// document order ([`compute_markers`]).
pub fn resolve_markers_in_place(paragraphs: &mut [&mut Paragraph], defs: &NumberingDefinitions) {
    let items: Vec<Option<ListItem>> = paragraphs.iter().map(|p| p.list_item).collect();
    let stamps = compute_markers(&items, defs);
    for (para, (marker, indent)) in paragraphs.iter_mut().zip(stamps) {
        para.resolved_marker = marker;
        para.resolved_list_indent = indent;
    }
}

impl DocumentTree {
    /// Stamp the items of every story again, text boxes included: the
    /// definitions changed under them (a session recovered by a build that
    /// reads more of the file, issue #887).
    pub fn restamp_lists(&mut self) {
        let defs = self.numbering.clone();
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
            resolve_story_markers(story, &defs);
        }
        self.blocks = body.into_iter().collect();
    }
}

/// [`resolve_markers_in_place`] over a whole story's blocks: its own
/// paragraphs and its table cells' at any depth, in document order (issue
/// #509). A text box is a story of its own, numbered on its own (issue
/// #758), exactly as it is when it is edited. The `.docx` reader's call, per
/// part.
pub fn resolve_story_markers(blocks: &mut [Block], defs: &NumberingDefinitions) {
    let mut paragraphs = crate::rendered_paragraphs_mut(blocks.iter_mut());
    resolve_markers_in_place(&mut paragraphs, defs);
    for object in paragraphs.iter_mut().flat_map(|p| &mut p.inline_objects) {
        for story in object.stories_mut() {
            resolve_story_markers(&mut story.body, defs);
        }
    }
}
