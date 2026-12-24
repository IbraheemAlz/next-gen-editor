//! Issues #686 / #687 — the restore-side repair of every BYTE OFFSET a
//! document addresses its text with.
//!
//! A paragraph carries five offset tables beside its `text`: the style
//! spans ([`Paragraph::spans`], `StyleRun { start, end }`), the inline
//! objects ([`Paragraph::inline_objects`], each anchored on the U+FFFC
//! sentinel at `at`), the tracked-change revisions, the hyperlinks and the
//! field overlays; the tree adds its comment anchors
//! ([`DocumentTree::comment_ranges`], `(block path, offset)`). Every edit
//! path keeps them in step with the text (`text_remap`, `block_remap`), the
//! `.docx` reader builds them from the text it reads — but a crash-recovery
//! snapshot is installed from bytes nothing built: a `StyleRun.end` past
//! the text or inside a multi-byte character reached the layout's width
//! probe and the HTML serializer (`html.rs` `emit_paragraph` slices
//! `p.text[start..end]` with it), so the next paint or copy trapped the
//! worker, and crash recovery restored the same snapshot again.
//!
//! [`DocumentTree::repair_text_offsets`] is the restore door's repair, ONE
//! pass beside `repair_bounds` (#503) over every paragraph the tree holds -
//! body, table cells at any depth, text-box stories at any depth, headers,
//! footers, notes (an explicit worklist: no recursion, no depth cap) - plus
//! the comment anchors. It supersedes the revision-only
//! `repair_revision_ranges` (#283), which skipped text-box stories and
//! tables nested past `MAX_REVISION_TABLE_DEPTH` (#687). The rules:
//!
//! - **spans**: both ends clamped to the text and snapped DOWN to a char
//!   boundary; sorted by start; a span overlapping its predecessor starts
//!   where that one ends; an empty span is dropped (the model's "sorted,
//!   non-overlapping, non-empty" rule the serializer and layout walk by);
//! - **inline objects**: an object whose `at` is not the start of a
//!   U+FFFC is DROPPED, and so is a second object on one sentinel. The
//!   alternative - inserting the sentinel the reader would have written -
//!   edits the text, and every other table here (spans, revisions, links,
//!   fields, comment anchors, the source markup's `text_len`) is keyed by
//!   byte offsets the insertion would shift: a repair must not move what
//!   it is repairing. Nothing visible is lost either: layout only draws an
//!   object where it meets its sentinel. (An orphan sentinel with no object
//!   is #619's business; it slices safely.)
//! - **revisions / hyperlinks**: clamped and snapped like spans; an empty
//!   one is dropped (the #283 rule, unchanged for revisions);
//! - **fields**: clamped and snapped, `start <= end`; an EMPTY field is
//!   kept (a TOC tail or an empty cached result is legal);
//! - **comment anchors**: a range whose start or end path addresses no
//!   body paragraph is dropped; offsets are snapped into their paragraph.
//!
//! [`check_text_offsets`] is the executable form of the same rules,
//! asserted by `Engine::check_invariants_for_fuzzing` (so `snapshot_decode`
//! catches a restore that leaves one behind, and `rpc_command` a command
//! that does). A tree the engine or the reader built repairs to `0` and
//! is not copied.

use std::rc::Rc;

use crate::text_input::OBJECT_SENTINEL;
use crate::text_remap::RangeOverlay;
use crate::{Block, DocumentTree, Field, InlineObject, Paragraph, PathStep, StyleRun, snap_offset};

/// `true` when `[start, end)` is a non-empty range inside `text` whose ends
/// are char boundaries (`is_char_boundary` is `false` past the end).
fn range_holds(text: &str, start: u32, end: u32) -> bool {
    start < end && text.is_char_boundary(start as usize) && text.is_char_boundary(end as usize)
}

/// `true` when a U+FFFC starts at byte `at` of `text`.
fn sentinel_at(text: &str, at: u32) -> bool {
    text.get(at as usize..)
        .is_some_and(|t| t.starts_with(OBJECT_SENTINEL))
}

/* ---- the per-paragraph rules ----------------------------------------- */

fn spans_hold(text: &str, spans: &[StyleRun]) -> Result<(), String> {
    let mut prev_end = 0;
    for s in spans {
        if !range_holds(text, s.start, s.end) || s.start < prev_end {
            return Err(format!(
                "style span [{}, {}) is empty, overlaps the previous one (ending at \
                 {prev_end}), lies past the {}-byte text or splits a UTF-8 character",
                s.start,
                s.end,
                text.len()
            ));
        }
        prev_end = s.end;
    }
    Ok(())
}

fn objects_hold(text: &str, objects: &[InlineObject]) -> Result<(), String> {
    let mut prev: Option<u32> = None;
    for o in objects {
        if !sentinel_at(text, o.at) || prev.is_some_and(|p| o.at <= p) {
            return Err(format!(
                "inline object at byte {} is not on its own U+FFFC in ascending order \
                 (text {} bytes)",
                o.at,
                text.len()
            ));
        }
        prev = Some(o.at);
    }
    Ok(())
}

fn overlays_hold<T: RangeOverlay>(what: &str, text: &str, items: &[T]) -> Result<(), String> {
    for item in items {
        let (start, end) = item.range();
        if !range_holds(text, start, end) {
            return Err(format!(
                "{what} [{start}, {end}) is empty, past the {}-byte text or splits a \
                 UTF-8 character",
                text.len()
            ));
        }
    }
    Ok(())
}

fn fields_hold(text: &str, fields: &[Field]) -> Result<(), String> {
    for f in fields {
        let ok = f.start <= f.end
            && text.is_char_boundary(f.start as usize)
            && text.is_char_boundary(f.end as usize);
        if !ok {
            return Err(format!(
                "field {:?} [{}, {}) is inverted, past the {}-byte text or splits a \
                 UTF-8 character",
                f.instruction,
                f.start,
                f.end,
                text.len()
            ));
        }
    }
    Ok(())
}

/// Every offset table of `p` holds its rule; `Err` names the first
/// offender.
fn paragraph_offsets_hold(p: &Paragraph) -> Result<(), String> {
    let text = &p.text;
    spans_hold(text, &p.spans)?;
    objects_hold(text, &p.inline_objects)?;
    overlays_hold("revision", text, &p.revisions)?;
    overlays_hold("hyperlink", text, &p.hyperlinks)?;
    fields_hold(text, &p.fields)
}

/// `(start, end)` clamped to `text` and snapped down to char boundaries.
fn snapped(text: &str, start: u32, end: u32) -> (u32, u32) {
    (snap_offset(text, start), snap_offset(text, end))
}

fn repair_spans(text: &str, spans: &mut Vec<StyleRun>) -> u32 {
    if spans_hold(text, spans).is_ok() {
        return 0;
    }
    let mut tagged: Vec<(bool, StyleRun)> = std::mem::take(spans)
        .into_iter()
        .map(|mut s| {
            let (a, b) = snapped(text, s.start, s.end);
            let moved = (a, b) != (s.start, s.end);
            (s.start, s.end) = (a, b);
            (moved, s)
        })
        .collect();
    /* Stable: of two spans starting together, the first listed wins. */
    crate::sort::by_key(&mut tagged, |(_, s)| s.start);
    let mut n = 0;
    let mut prev_end = 0;
    for (mut moved, mut s) in tagged {
        if s.start < prev_end {
            s.start = prev_end;
            moved = true;
        }
        if s.end <= s.start {
            n += 1;
            continue;
        }
        n += u32::from(moved);
        prev_end = s.end;
        spans.push(s);
    }
    n
}

fn repair_objects(text: &str, objects: &mut Vec<InlineObject>) -> u32 {
    if objects_hold(text, objects).is_ok() {
        return 0;
    }
    let before = objects.len();
    /* Stable: of two objects on one sentinel, the first listed stays. */
    crate::sort::by_key(objects, |o| o.at);
    let mut prev: Option<u32> = None;
    objects.retain(|o| {
        let keep = sentinel_at(text, o.at) && prev != Some(o.at);
        if keep {
            prev = Some(o.at);
        }
        keep
    });
    (before - objects.len()) as u32
}

fn repair_overlays<T: RangeOverlay>(text: &str, items: &mut Vec<T>) -> u32 {
    if overlays_hold("", text, items).is_ok() {
        return 0;
    }
    let mut n = 0;
    items.retain_mut(|item| {
        let (start, end) = item.range();
        let (a, b) = snapped(text, start, end);
        if a >= b {
            n += 1;
            return false;
        }
        if (a, b) != (start, end) {
            item.set_range(a, b);
            n += 1;
        }
        true
    });
    n
}

fn repair_fields(text: &str, fields: &mut [Field]) -> u32 {
    let mut n = 0;
    for f in fields {
        let (a, b) = snapped(text, f.start, f.end);
        let a = a.min(b);
        if (a, b) != (f.start, f.end) {
            (f.start, f.end) = (a, b);
            n += 1;
        }
    }
    n
}

/// Hold every offset table of `p` to its rule (module doc); the number of
/// entries moved or dropped.
fn repair_paragraph(p: &mut Paragraph) -> u32 {
    if paragraph_offsets_hold(p).is_ok() {
        return 0;
    }
    let text = &p.text;
    repair_spans(text, &mut p.spans)
        + repair_objects(text, &mut p.inline_objects)
        + repair_overlays(text, &mut p.revisions)
        + repair_overlays(text, &mut p.hyperlinks)
        + repair_fields(text, &mut p.fields)
}

/* ---- the walks --------------------------------------------------------- */

/// Every paragraph reachable from `roots` - table cells and text-box
/// stories at any depth - repaired. An explicit worklist, not recursion:
/// a hostile tree's depth cannot run the walker off the stack. A dropped
/// object's text-box story goes with it (the walk follows the SURVIVING
/// objects only).
fn repair_blocks<'a>(roots: impl Iterator<Item = &'a mut Block>) -> u32 {
    let mut n = 0;
    let mut stack: Vec<&'a mut Block> = roots.collect();
    while let Some(block) = stack.pop() {
        match block {
            Block::Paragraph(p) => {
                n += repair_paragraph(p);
                for io in p.inline_objects.iter_mut() {
                    for story in io.stories_mut() {
                        stack.extend(story.body.iter_mut());
                    }
                }
            }
            Block::Table(t) => {
                for row in t.rows.iter_mut() {
                    for cell in row.cells.iter_mut() {
                        stack.extend(cell.blocks.iter_mut());
                    }
                }
            }
        }
    }
    n
}

/// One pending block of [`check_blocks`]: where it lives (the story, and
/// the text box hops into it) and its path inside that container.
struct Pending<'a> {
    story: Rc<str>,
    steps: Vec<PathStep>,
    block: &'a Block,
}

/// `holds` over every paragraph reachable from `roots`
/// (cells and text boxes at any depth, a worklist like [`repair_blocks`]).
fn check_blocks<'a>(
    story: &str,
    roots: impl IntoIterator<Item = &'a Block>,
    holds: Rule,
) -> Result<(), String> {
    let story: Rc<str> = Rc::from(story);
    let mut stack: Vec<Pending<'a>> = roots
        .into_iter()
        .enumerate()
        .map(|(i, block)| Pending {
            story: story.clone(),
            steps: vec![PathStep::Block(i as u32)],
            block,
        })
        .collect();
    while let Some(Pending {
        story,
        steps,
        block,
    }) = stack.pop()
    {
        match block {
            Block::Paragraph(p) => {
                if let Err(why) = holds(p) {
                    return Err(format!("issue #686: {story} paragraph {steps:?}: {why}"));
                }
                for io in &p.inline_objects {
                    for tb in io.stories() {
                        let inner: Rc<str> =
                            Rc::from(format!("{story} > text box {steps:?}@{}", io.at));
                        stack.extend(tb.body.iter().enumerate().map(|(i, block)| Pending {
                            story: inner.clone(),
                            steps: vec![PathStep::Block(i as u32)],
                            block,
                        }));
                    }
                }
            }
            Block::Table(t) => {
                for (ri, row) in t.rows.iter().enumerate() {
                    for (ci, cell) in row.cells.iter().enumerate() {
                        for (bi, block) in cell.blocks.iter().enumerate() {
                            let mut inner = steps.clone();
                            inner.push(PathStep::Cell {
                                row: ri as u32,
                                col: ci as u32,
                            });
                            inner.push(PathStep::Block(bi as u32));
                            stack.push(Pending {
                                story: story.clone(),
                                steps: inner,
                                block,
                            });
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

/// The comment anchors of `doc` each address a body paragraph at both
/// ends, on a char boundary inside it.
fn check_comment_ranges(doc: &DocumentTree) -> Result<(), String> {
    for r in &doc.comment_ranges {
        for (end, pos) in [("start", &r.start), ("end", &r.end)] {
            let Some(p) = doc.paragraph_at_path(&pos.path) else {
                return Err(format!(
                    "issue #687: comment {} {end} {:?} addresses no body paragraph",
                    r.id, pos.path
                ));
            };
            if !p.text.is_char_boundary(pos.offset as usize) {
                return Err(format!(
                    "issue #687: comment {} {end} offset {} is past its {}-byte paragraph \
                     or splits a UTF-8 character",
                    r.id,
                    pos.offset,
                    p.text.len()
                ));
            }
        }
    }
    Ok(())
}

/// Issues #686 / #687 — every byte offset of `doc` holds the module's
/// rules: style spans, inline objects, revisions, hyperlinks and fields of
/// every paragraph (body, cells and text boxes at any depth, headers,
/// footers, notes) and the comment anchors. `Err` names the first
/// offender. Run by `Engine::check_invariants_for_fuzzing`.
pub fn check_text_offsets(doc: &DocumentTree) -> Result<(), String> {
    check_stories(doc, paragraph_offsets_hold)?;
    check_comment_ranges(doc)
}

/// Issue #619 — every U+FFFC in the text of `doc`, in any story, has an object
/// of its own, and every object a U+FFFC: whoever reads the text takes one for
/// the other. Not a part of [`check_text_offsets`]: what a restored snapshot
/// brings may hold a mark without an object.
pub fn check_object_marks(doc: &DocumentTree) -> Result<(), String> {
    check_stories(doc, |p| {
        objects_hold(&p.text, &p.inline_objects)?;
        let marks = p.text.matches(crate::text_input::OBJECT_SENTINEL).count();
        if marks == p.inline_objects.len() {
            return Ok(());
        }
        let objects = p.inline_objects.len();
        Err(format!("{marks} object marks for {objects} objects"))
    })
}

/// What a check asks of each paragraph.
type Rule = fn(&Paragraph) -> Result<(), String>;

fn check_stories(doc: &DocumentTree, holds: Rule) -> Result<(), String> {
    check_blocks("body", doc.blocks.iter(), holds)?;
    let mut parts: Vec<(&str, &String, &Vec<Block>)> = doc
        .headers
        .iter()
        .map(|(id, b)| ("header", id, b))
        .chain(doc.footers.iter().map(|(id, b)| ("footer", id, b)))
        .collect();
    crate::sort::by(&mut parts, |a, b| (a.0, a.1).cmp(&(b.0, b.1)));
    for (kind, id, blocks) in parts {
        check_blocks(&format!("{kind} {id}"), blocks.iter(), holds)?;
    }
    let mut notes: Vec<(&str, i32, &Vec<Block>)> = doc
        .footnote_stories
        .iter()
        .map(|(id, n)| ("footnote", *id, &n.body))
        .chain(
            doc.endnote_stories
                .iter()
                .map(|(id, n)| ("endnote", *id, &n.body)),
        )
        .collect();
    crate::sort::by_key(&mut notes, |(kind, id, _)| (*kind, *id));
    for (kind, id, body) in notes {
        check_blocks(&format!("{kind} {id}"), body.iter(), holds)?;
    }
    Ok(())
}

impl DocumentTree {
    /// Issues #686 / #687 — hold every byte offset of this tree to the
    /// module's rules, in place; the number of entries moved or dropped
    /// (`0`, and no copy-on-write, for any tree the engine, the reader or
    /// a command built). Run on a restored snapshot, whose bytes may come
    /// from anywhere. Idempotent: a repaired tree repairs to `0`.
    pub fn repair_text_offsets(&mut self) -> u32 {
        if check_text_offsets(self).is_ok() {
            return 0;
        }
        let mut n = repair_blocks(self.blocks.iter_mut());
        for part in self.headers.values_mut().chain(self.footers.values_mut()) {
            n += repair_blocks(part.iter_mut());
        }
        for note in self
            .footnote_stories
            .values_mut()
            .chain(self.endnote_stories.values_mut())
        {
            n += repair_blocks(note.body.iter_mut());
        }
        n + self.repair_comment_ranges()
    }

    /// Drop a comment range whose start or end addresses no body
    /// paragraph; snap the survivors' offsets into their paragraphs. The
    /// number of ranges moved or dropped. Runs after the paragraphs'
    /// repair (it changes no text, so the order is only for clarity).
    fn repair_comment_ranges(&mut self) -> u32 {
        if check_comment_ranges(self).is_ok() {
            return 0;
        }
        let mut ranges = std::mem::take(&mut self.comment_ranges);
        let mut n = 0;
        ranges.retain_mut(|r| {
            let (Some(sp), Some(ep)) = (
                self.paragraph_at_path(&r.start.path),
                self.paragraph_at_path(&r.end.path),
            ) else {
                n += 1;
                return false;
            };
            let (s, e) = (
                snap_offset(&sp.text, r.start.offset),
                snap_offset(&ep.text, r.end.offset),
            );
            if (s, e) != (r.start.offset, r.end.offset) {
                (r.start.offset, r.end.offset) = (s, e);
                n += 1;
            }
            true
        });
        self.comment_ranges = ranges;
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Hyperlink, InlineKind, Revision, RevisionKind, SpanStyle, Table, TableCell, TableRow,
    };

    fn span(start: u32, end: u32) -> StyleRun {
        StyleRun {
            start,
            end,
            style: SpanStyle {
                bold: Some(true),
                ..Default::default()
            },
        }
    }

    fn object(at: u32) -> InlineObject {
        InlineObject {
            at,
            kind: InlineKind::FootnoteRef {
                id: 1,
                custom_mark_follows: false,
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        }
    }

    fn para(text: &str) -> Paragraph {
        Paragraph {
            text: text.to_string(),
            ..Default::default()
        }
    }

    #[test]
    fn a_clean_tree_repairs_to_zero() {
        let mut doc = DocumentTree::from_text("hello");
        assert_eq!(check_text_offsets(&doc), Ok(()));
        assert_eq!(doc.repair_text_offsets(), 0);
        let mut p = para("a\u{FFFC}é");
        p.spans.push(span(0, 1));
        p.spans.push(span(4, 6));
        p.inline_objects.push(object(1));
        let mut doc = DocumentTree::from_blocks([Block::Paragraph(p)]);
        assert_eq!(check_text_offsets(&doc), Ok(()));
        assert_eq!(doc.repair_text_offsets(), 0);
    }

    #[test]
    fn spans_are_clamped_snapped_sorted_and_made_disjoint() {
        let text = "xéyz";
        let mut spans = vec![span(3, 99), span(0, 2), span(1, 2), span(2, 4)];
        assert!(spans_hold(text, &spans).is_err());
        let n = repair_spans(text, &mut spans);
        let ranges: Vec<(u32, u32)> = spans.iter().map(|s| (s.start, s.end)).collect();
        /* [0,2) -> [0,1); [1,2) -> empty; [2,4) -> [1,4); [3,99) -> [3,5),
        overlapping [1,4), so it starts at 4. */
        assert_eq!(ranges, vec![(0, 1), (1, 4), (4, 5)]);
        assert_eq!(n, 4);
        assert_eq!(spans_hold(text, &spans), Ok(()));
        assert_eq!(repair_spans(text, &mut spans), 0, "idempotent");
    }

    #[test]
    fn objects_off_their_sentinel_or_doubled_are_dropped() {
        let text = "é\u{FFFC}\u{FFFC}";
        let mut objects = vec![object(5), object(1), object(2), object(2), object(77)];
        assert_eq!(repair_objects(text, &mut objects), 3);
        let ats: Vec<u32> = objects.iter().map(|o| o.at).collect();
        assert_eq!(ats, vec![2, 5]);
        assert_eq!(objects_hold(text, &objects), Ok(()));
    }

    #[test]
    fn revisions_links_and_fields_follow_their_rules() {
        let mut p = para("aé");
        p.revisions.push(Revision {
            start: 2,
            end: 40,
            kind: RevisionKind::Delete,
            author: String::new(),
            date: String::new(),
            id: None,
            prev_attrs: None,
            move_name: None,
        });
        p.hyperlinks.push(Hyperlink {
            start: 1,
            end: 2,
            ..Default::default()
        });
        p.fields.push(Field {
            start: 3,
            end: 1,
            instruction: "PAGE".into(),
            span: None,
            source: None,
        });
        assert!(paragraph_offsets_hold(&p).is_err());
        assert_eq!(repair_paragraph(&mut p), 3);
        assert_eq!((p.revisions[0].start, p.revisions[0].end), (1, 3));
        assert!(p.hyperlinks.is_empty(), "[1,2) snaps to empty");
        assert_eq!((p.fields[0].start, p.fields[0].end), (1, 1));
        assert_eq!(paragraph_offsets_hold(&p), Ok(()));
    }

    /// Issue #687 items 1-2 — no depth or story is skipped: a text box
    /// inside a cell of a table nested 80 deep (past the revision walkers'
    /// `MAX_REVISION_TABLE_DEPTH`) is reached, by a walk that does not
    /// recurse.
    #[test]
    fn the_walk_reaches_any_depth_and_text_boxes() {
        let mut inner = para("aé");
        inner.spans.push(span(0, 2));
        let mut host = para("\u{FFFC}");
        host.inline_objects.push(InlineObject {
            at: 0,
            kind: InlineKind::TextBox {
                width_emu: 1,
                height_emu: 1,
                story: Box::new(crate::TextBoxStory {
                    body: vec![Block::Paragraph(inner)],
                    ..Default::default()
                }),
            },
            anchor: None,
            source_xml: None,
            drawing: None,
            look: None,
        });
        let mut block = Block::Paragraph(host);
        for _ in 0..80 {
            block = Block::Table(Table {
                grid: vec![100],
                rows: vec![TableRow {
                    cells: vec![TableCell {
                        blocks: vec![block],
                        ..Default::default()
                    }],
                    ..Default::default()
                }]
                .into(),
                ..Default::default()
            });
        }
        let mut doc = DocumentTree::from_blocks([block, Block::Paragraph(para("tail"))]);
        let why = check_text_offsets(&doc).expect_err("hostile");
        assert!(why.contains("text box"), "{why}");
        assert_eq!(doc.repair_text_offsets(), 1);
        assert_eq!(check_text_offsets(&doc), Ok(()));
        assert_eq!(doc.repair_text_offsets(), 0, "idempotent");
    }
}
