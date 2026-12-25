//! Issue #854 — the text of the document as its pages read.
//!
//! A date says today's by itself, a page number the page it stands on. The
//! document keeps the result the file has until F9, and the layout puts the
//! value in its place (`field_layout`). A copy, a web page, a text file, the
//! accessibility mirror and the reading at the caret take the text from the
//! document: through here they say what the page shows, and the document stays
//! as it is.
//!
//! A header has one text and another number on every page. It reads as the page
//! shows it that it is being edited on, and else as the first page that has it:
//! the number F9 and a save store.

use super::*;
use engine::{StoryRef, StoryRoot};
use std::cell::OnceCell;
use std::collections::BTreeSet;

/// A field of a paragraph, and what it said when it was asked.
pub(crate) struct ToldField {
    /// Its story, its paragraph, its place among the fields of that.
    at: (StoryRef, EngineBlockPath, usize),
    overlay: layout::LayoutField,
    of_the_page: bool,
    said: Option<String>,
}

impl ToldField {
    pub(crate) fn story(&self) -> &StoryRef {
        &self.at.0
    }

    pub(crate) fn is_of_the_page(&self) -> bool {
        self.of_the_page
    }

    /// Its paragraph, or the one its text box hangs at: in the part itself.
    fn host(&self) -> &EngineBlockPath {
        let (story, path, _) = &self.at;
        story.boxes.first().map_or(path, |(host, _)| host)
    }

    /// The block of the body it is in, in a text box there too.
    pub(crate) fn block(&self) -> Option<u32> {
        match self.host().steps.first() {
            Some(EnginePathStep::Block(b)) if self.at.0.root == StoryRoot::Body => Some(*b),
            _ => None,
        }
    }

    /// The row it is in of the table [`Self::block`].
    pub(crate) fn row(&self) -> Option<u32> {
        match self.host().steps.get(1) {
            Some(EnginePathStep::Cell { row, .. }) => Some(*row),
            _ => None,
        }
    }

    /// `by` blocks came, or went, in front of [`Self::block`].
    pub(crate) fn shift(&mut self, by: i64) {
        let (story, path, _) = &mut self.at;
        let host = story.boxes.first_mut().map_or(path, |(host, _)| host);
        if let Some(EnginePathStep::Block(b)) = host.steps.first_mut() {
            *b = (i64::from(*b) + by) as u32;
        }
    }

    /// Whether it says something else by now. A page that is not laid out has
    /// no news.
    pub(crate) fn says_else(&self, shown: &ShownFields<'_>) -> bool {
        let now = shown.says(&self.at, self.of_the_page, &self.overlay);
        now.is_some() && now != self.said
    }
}

/// `p` with what its fields said, one for one; `None`: as it is stored. A place
/// in it is [`engine::Paragraph::offset_after_update`].
pub(crate) fn told_paragraph(
    p: &engine::Paragraph,
    told: &[ToldField],
) -> Option<engine::Paragraph> {
    let values = told.iter().enumerate();
    let values = values.filter_map(|(i, field)| Some((i, field.said.clone()?)));
    field_layout::shown_with(p, &values.collect())
}

/// What the fields say on the pages of the screen.
pub(crate) struct ShownFields<'e> {
    engine: &'e Engine,
    env: engine::FieldEnv,
    /// The blocks of the body whose page numbers are asked for; `None`: any.
    blocks: Option<BTreeSet<u32>>,
    /// The numbers, read from the pages when the first field asks for one.
    numbers: OnceCell<PageFieldValues>,
}

impl ShownFields<'_> {
    /// What the day, the clock and the document say.
    pub(crate) fn env(&self) -> &engine::FieldEnv {
        &self.env
    }

    /// What the field `at` says that `overlay` is laid out for; `None`: its
    /// stored result.
    fn says(
        &self,
        at: &(StoryRef, EngineBlockPath, usize),
        of_the_page: bool,
        overlay: &layout::LayoutField,
    ) -> Option<String> {
        if !of_the_page {
            return overlay.value(&self.env);
        }
        let numbers = self.numbers.get_or_init(|| {
            let doc = self.engine.undo.current();
            let front = self.engine.active_story.band().map(|band| band.page);
            let snapshot = self.engine.layout_snapshot.borrow();
            /* The pages of the field codes are not those of the document. */
            let snapshot = snapshot.as_ref().filter(|_| !self.engine.field_code_view);
            snapshot.map_or_else(PageFieldValues::new, |snap| {
                let pages = (snap.pages.as_slice(), snap.page_paths.as_slice());
                page_numbers_on(pages, doc, self.blocks.as_ref(), front)
            })
        });
        numbers.get(at).cloned()
    }

    fn ask(
        &self,
        at: (StoryRef, EngineBlockPath, usize),
        p: &engine::Paragraph,
        field: &engine::Field,
        sctx: StyleContext,
    ) -> ToldField {
        let overlay = field_layout::layout_field(p, field, sctx);
        let of_the_page = overlay.is_of_the_page();
        ToldField {
            said: self.says(&at, of_the_page, &overlay),
            at,
            overlay,
            of_the_page,
        }
    }

    /// The fields of `p`, the paragraph at `path` of `story`, that say their
    /// value by themselves, in order.
    pub(crate) fn told(
        &self,
        (story, path): (&StoryRef, &EngineBlockPath),
        p: &engine::Paragraph,
        sctx: StyleContext,
    ) -> Vec<ToldField> {
        let at = |index| (story.clone(), path.clone(), index);
        p.self_updating_fields()
            .map(|(index, field)| self.ask(at(index), p, field, sctx))
            .collect()
    }
}

impl Engine {
    /// `blocks`: of the body, only the page numbers in these.
    pub(crate) fn shown_fields(&self, blocks: Option<BTreeSet<u32>>) -> ShownFields<'_> {
        ShownFields {
            engine: self,
            env: self.field_env(),
            blocks,
            numbers: OnceCell::new(),
        }
    }

    /// `doc`, the document in front, or the tree of its story `story`, with the
    /// values the pages show in the text; `None`: it has them. `blocks`: of the
    /// body, only these are read.
    pub(crate) fn as_shown(
        &self,
        doc: &DocumentTree,
        story: Option<&StoryRef>,
        blocks: Option<BTreeSet<u32>>,
    ) -> Option<DocumentTree> {
        let shown = self.shown_fields(blocks);
        let sctx = StyleContext::of(doc);
        let mut differs = false;
        let updated = doc.restamp_fields(&mut |site| {
            if !site.paragraph.updates_by_itself(site.field) {
                return None;
            }
            let at = story_key(&site.story);
            let at = match story {
                /* The tree of a story is a body of its own. */
                Some(story) if at.root == StoryRoot::Body => StoryRef {
                    root: story.root.clone(),
                    boxes: [story.boxes.as_slice(), &at.boxes].concat(),
                },
                _ => at,
            };
            let at = (at, site.path.clone(), site.index);
            let value = shown.ask(at, site.paragraph, site.field, sctx).said?;
            let range = site.field.start as usize..site.field.end as usize;
            differs |= site.paragraph.text.get(range) != Some(value.as_str());
            Some(value)
        });
        differs.then_some(updated)
    }

    /// [`Self::as_shown`] for what is selected: the parts `targets` of `doc`.
    /// `None`: they read as they are stored.
    pub(crate) fn selected_as_shown(
        &self,
        doc: &DocumentTree,
        targets: &[engine::RangeTarget],
    ) -> Option<(DocumentTree, Vec<engine::RangeTarget>)> {
        /* A note goes along with its reference, a text box with its anchor. */
        let tells = |io: &engine::InlineObject| {
            io.kind.note_reference().is_some() || io.stories().next().is_some()
        };
        let speaks =
            |p: &engine::Paragraph| !p.fields.is_empty() || p.inline_objects.iter().any(tells);
        let paragraph = |t: &engine::RangeTarget| doc.paragraph_at_path(&t.path);
        if !targets.iter().filter_map(paragraph).any(speaks) || !doc.has_any_fields() {
            return None;
        }
        let story = self.active_story.part();
        let block = |t: &engine::RangeTarget| match t.path.steps.first() {
            Some(EnginePathStep::Block(b)) => Some(*b),
            _ => None,
        };
        let blocks = story.is_none().then(|| targets.iter().filter_map(block));
        let shown = self.as_shown(doc, story.as_ref(), blocks.map(Iterator::collect))?;
        let moved = targets.iter().map(|t| {
            let mut t = t.clone();
            if let (Some(was), Some(is)) = (paragraph(&t), shown.paragraph_at_path(&t.path)) {
                t.lo = was.offset_after_update(is, t.lo);
                t.hi = was.offset_after_update(is, t.hi);
            }
            t
        });
        let moved = moved.collect();
        Some((shown, moved))
    }

    /// `doc`, the tree the selection stands in, as it reads on the page at
    /// `places`, and between them when they are `near` (so many blocks apart at
    /// most); the places move along. `None`: it reads as it is stored.
    pub(crate) fn near_as_shown(
        &self,
        doc: &DocumentTree,
        places: &mut [&mut BridgeLogicalPos],
        near: u32,
    ) -> Option<DocumentTree> {
        let ends: Vec<EnginePos> = places
            .iter()
            .map(|p| to_engine_pos((**p).clone()))
            .collect();
        let mut paths: Vec<EngineBlockPath> = ends.iter().map(|p| p.path.clone()).collect();
        let order = |a: &&EnginePos, b: &&EnginePos| {
            let by_path = a.path.cmp_doc_order(&b.path);
            by_path.then(a.offset.cmp(&b.offset))
        };
        let (first, last) = (ends.iter().min_by(order)?, ends.iter().max_by(order)?);
        let block = |p: &EnginePos| p.path.steps.first().copied();
        if let (Some(EnginePathStep::Block(a)), Some(EnginePathStep::Block(b))) =
            (block(first), block(last))
            && a != b
            && b - a <= near
        {
            paths.extend(doc.range_targets(first, last).into_iter().map(|t| t.path));
        }
        let story = self.active_story.part();
        let blocks = story.is_none().then(|| {
            let block = |path: &EngineBlockPath| match path.steps.first() {
                Some(EnginePathStep::Block(b)) => Some(*b),
                _ => None,
            };
            paths.iter().filter_map(block).collect()
        });
        let story = story.unwrap_or_default();
        let shown = self.shown_fields(blocks);
        let sctx = StyleContext::of(self.undo.current());
        let mut read: HashMap<EngineBlockPath, engine::Paragraph> = HashMap::new();
        for path in paths {
            if let Some(p) = doc.paragraph_at_path(&path)
                && !p.fields.is_empty()
                && !read.contains_key(&path)
                && let Some(p) = told_paragraph(p, &shown.told((&story, &path), p, sctx))
            {
                read.insert(path, p);
            }
        }
        if read.is_empty() {
            return None;
        }
        let moved = |path: &EngineBlockPath, offset: u32| {
            let (was, is) = (doc.paragraph_at_path(path)?, read.get(path)?);
            Some(was.offset_after_update(is, offset))
        };
        for (place, end) in places.iter_mut().zip(&ends) {
            if let Some(offset) = moved(&end.path, end.offset) {
                place.offset = offset;
            }
        }
        let is_moved = |at: &EnginePos| read.contains_key(&at.path);
        let ranges = &doc.comment_ranges;
        let ranges = ranges
            .iter()
            .any(|r| is_moved(&r.start) || is_moved(&r.end));
        let ranges = ranges.then(|| {
            let mut ranges = doc.comment_ranges.clone();
            for at in ranges.iter_mut().flat_map(|r| [&mut r.start, &mut r.end]) {
                at.offset = moved(&at.path, at.offset).unwrap_or(at.offset);
            }
            ranges
        });
        let paths: Vec<EngineBlockPath> = read.keys().cloned().collect();
        let mut shown = doc.with_paragraphs(&paths, |path, p| {
            if let Some(read) = read.remove(path) {
                *p = read;
            }
        })?;
        if let Some(ranges) = ranges {
            shown.comment_ranges = ranges;
        }
        Some(shown)
    }
}

/// The page number, section number, chapter … that every field of these kinds
/// says on `pages`, laid out for `doc`: by story, paragraph and the field's
/// place in it, those in text boxes included (issue #1006). A field in the body
/// or in a note takes the page it stands on; one in a table cell, at any depth,
/// the page the cell's paragraph first lands on, a repeated header row's the
/// page the row belongs to (issue #126); a header and a footer the page
/// `front`, if that has it, or the first that has. `blocks`: of the body only
/// these.
pub(crate) fn page_numbers_on(
    (pages, page_paths): (&[PageBox], &[Vec<EngineBlockPath>]),
    doc: &DocumentTree,
    blocks: Option<&BTreeSet<u32>>,
    front: Option<u32>,
) -> PageFieldValues {
    let mut out = PageFieldValues::new();
    let mut push =
        |story: &StoryRef, path: &EngineBlockPath, sp: &engine::Paragraph, pb: &ParagraphBox| {
            /* Issue #1055 — of a paragraph over a page break, the page the
            field itself is on. */
            let here = pb.fields.iter();
            for lf in here.filter(|lf| field_layout::stands_in(pb, sp, lf)) {
                let Some(v) = lf.evaluated_text.as_deref() else {
                    continue;
                };
                let Some((index, _)) = sp.self_updating_fields().find(|(_, f)| {
                    /* Issue #697 — by the whole range: two fields can
                    start at one byte (a nested one, an empty one). */
                    f.start == lf.byte_range.start && f.end == lf.byte_range.end
                }) else {
                    continue;
                };
                out.entry((story.clone(), path.clone(), index))
                    .or_insert_with(|| v.to_string());
            }
        };

    /* The bands: every part once, it is the same on all of its pages but for
    the values. */
    let mut read: Vec<(bool, &str)> = Vec::new();
    let front = front.and_then(|page| pages.get(page as usize));
    for page in front.into_iter().chain(pages) {
        for (header, band) in [(true, &page.header), (false, &page.footer)] {
            let Some(band) = band else { continue };
            let Some(rid) = band.source_rid.as_deref() else {
                continue;
            };
            if read.contains(&(header, rid)) {
                continue;
            }
            read.push((header, rid));
            let (parts, root) = if header {
                (&doc.headers, StoryRoot::Header(rid.to_owned()))
            } else {
                (&doc.footers, StoryRoot::Footer(rid.to_owned()))
            };
            let story = StoryRef::of(root);
            let hangs_here = |float: &&layout::FloatBox| match float.anchor {
                layout::FloatAnchorRef::Header { .. } => header,
                layout::FloatAnchorRef::Footer { .. } => !header,
                layout::FloatAnchorRef::Body { .. } => false,
            };
            for float in page.floats.iter().filter(hangs_here) {
                let host = band_host_path(float);
                field_layout::for_each_box_field(float, &story, host, &mut push);
            }
            let source = parts.get(rid).into_iter().flatten();
            for (j, (block, source)) in (0..).zip(band.blocks.iter().zip(source)) {
                let path = EngineBlockPath::top(j);
                field_layout::for_each_field_paragraph(block, source, &path, &mut |p, sp, pb| {
                    push(&story, p, sp, pb);
                });
            }
        }
    }

    let body = StoryRef::body();
    let asked = |path: &EngineBlockPath| match path.steps.first() {
        Some(EnginePathStep::Block(b)) => blocks.is_none_or(|blocks| blocks.contains(b)),
        _ => false,
    };
    for (pi, page) in pages.iter().enumerate() {
        let paths = page_paths.get(pi).map(|v| v.as_slice()).unwrap_or(&[]);
        for float in &page.floats {
            if matches!(float.anchor, layout::FloatAnchorRef::Body { .. })
                && let Some(host) = float_host_path(paths, float).filter(asked)
            {
                field_layout::for_each_box_field(float, &body, host, &mut push);
            }
        }
        for (block, path) in page
            .blocks
            .iter()
            .zip(paths)
            .filter(|(_, path)| asked(path))
        {
            let Some(source) = path
                .last_block_index()
                .and_then(|i| doc.blocks.get(i as usize))
            else {
                continue;
            };
            field_layout::for_each_field_paragraph(block, source, path, &mut |p, sp, pb| {
                push(&body, p, sp, pb);
            });
        }
        field_layout::for_each_note_field(page, doc, &mut push);
    }
    out
}
