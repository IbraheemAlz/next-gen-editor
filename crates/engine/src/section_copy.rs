//! Issue #1207 — a section break crosses the clipboard with the mark it hangs
//! on: the pages, the columns, the headers and the footers of the section it
//! ends.
//!
//! A document says of each section how it BEGINS (`<w:type>`), so the kind of a
//! break stands in the section behind it. The text behind the last break of a
//! copy is in a section too: in a fragment (a slice, what is read from HTML)
//! its last paragraph names it in [`crate::Paragraph::section_end`], as if it
//! ended there. That is no break: of it a paste takes how it begins alone.
//!
//! What a paste makes of the sections around it:
//! - The text in front of the first break gets the pages of that break, as in
//!   Word: a break says what the text above it is like. It begins as it did.
//! - The text behind the last break keeps the section it is in, with the
//!   headers and footers it showed, also where it had them from the section in
//!   front. It begins as the text behind that break did where it was copied:
//!   a break that let the page go on still does.
//! - Over a selection with a break in it both sides keep what they had: the
//!   text in front its section up to there, the text behind its own.
//! - A copied section that shows no header brings none, and the one there is
//!   goes on.
//!
//! A header or footer crosses as a copy of its text on the element of the
//! break. Where the document has that very one ([`DocumentTree::band_mark`]),
//! its own part is meant, with all a copy has no words for.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::html::{HtmlTarget, PastePlace, find_ci, push_attr};
use crate::html_css::Sheet;
use crate::html_hidden::displayed;
use crate::html_note::NoteTexts;
use crate::html_object::{ObjectWriter, unpacked};
use crate::html_reader::{Source, read_html};
use crate::html_tags::{attr, next_tag, raw_attr};
use crate::media::media_fingerprint;
use crate::stories::{StoryRef, StoryRoot};
use crate::{
    Block, BlockPath, ColumnSpec, DocumentTree, HeaderFooterRefs, HeaderFooterRole, LogicalPos,
    OWN_HF_RID, PathStep, ReviewStamp, Section, SectionProps, SectionType, TextArea,
    mutate_paragraph_in_top, painted_hf_roles, resolve_hf_inheritance,
};

/// The section that ends where an element stands: its markup in a file, which
/// only the file format writes and reads ([`crate::html_object`]).
const SECTION: &str = "data-nge-section";
/// How that section begins, as `<w:type>` says it; on the last break also how
/// the text behind it does.
const KIND: &str = "data-nge-break";
const BEHIND: &str = "data-nge-behind";

/// The breaks one fragment can bring.
const MAX_BREAKS: usize = 1000;
/// The most bytes the markup of a section is.
const MAX_MARKUP: usize = 64 << 10;
/// The most bytes a header or a footer is.
const MAX_BAND: usize = 16 << 20;
/// The most bytes of pictures all of them bring.
const BAND_PICTURES: usize = 4 << 20;

/// A header (`true`) or a footer, and the pages it is on.
type Slot = (bool, HeaderFooterRole);

const SLOTS: [(Slot, &str); 6] = [
    ((true, HeaderFooterRole::Default), "data-nge-header"),
    ((true, HeaderFooterRole::First), "data-nge-header-first"),
    ((true, HeaderFooterRole::Even), "data-nge-header-even"),
    ((false, HeaderFooterRole::Default), "data-nge-footer"),
    ((false, HeaderFooterRole::First), "data-nge-footer-first"),
    ((false, HeaderFooterRole::Even), "data-nge-footer-even"),
];

/// The headers and the footers of a section.
#[derive(Clone, Default)]
struct Bands {
    headers: HeaderFooterRefs,
    footers: HeaderFooterRefs,
}

impl Bands {
    fn of(props: &SectionProps) -> Self {
        Bands {
            headers: props.header_refs.clone(),
            footers: props.footer_refs.clone(),
        }
    }

    fn at(&mut self, (header, role): Slot) -> &mut Option<String> {
        let refs = match header {
            true => &mut self.headers,
            false => &mut self.footers,
        };
        match role {
            HeaderFooterRole::Default => &mut refs.default,
            HeaderFooterRole::First => &mut refs.first,
            HeaderFooterRole::Even => &mut refs.even,
        }
    }

    fn put_into(self, props: &mut SectionProps) {
        props.header_refs = self.headers;
        props.footer_refs = self.footers;
    }
}

/// What the pages of `sections` show, one after the other.
fn shown_by(sections: &[Section]) -> Vec<Bands> {
    let all = resolve_hf_inheritance(sections).into_iter();
    all.map(|(headers, footers)| Bands { headers, footers })
        .collect()
}

fn section_at(sections: &[Section], block: u32) -> Option<usize> {
    sections.iter().position(|s| block < s.end_block)
}

fn ends_a_section(block: &Block) -> bool {
    block
        .as_paragraph()
        .is_some_and(|p| p.section_end.is_some())
}

/// The sections that end in `blocks`.
fn breaks_of(blocks: &mut [Block]) -> impl Iterator<Item = &mut SectionProps> {
    blocks.iter_mut().filter_map(|block| match block {
        Block::Paragraph(p) => p.section_end.as_deref_mut(),
        Block::Table(_) => None,
    })
}

/// The section the text behind the last break of `fragment` is in.
fn behind(fragment: &[Block]) -> Option<&SectionProps> {
    fragment.last()?.as_paragraph()?.section_end.as_deref()
}

/// The breaks of `blocks`, a fragment, without their headers and footers, which
/// are elsewhere; the section behind them.
pub(crate) fn without_bands(blocks: &mut [Block]) -> Option<SectionProps> {
    for section in breaks_of(blocks) {
        Bands::default().put_into(section);
    }
    match blocks.last_mut() {
        Some(Block::Paragraph(p)) => p.section_end.take().map(|section| *section),
        _ => None,
    }
}

/* ---- copying ----------------------------------------------------------- */

impl DocumentTree {
    /// The breaks of `out`, the slice that begins in the block `first`, as a
    /// fragment has them (module docs). The first section says which headers
    /// it shows: what it had them from is not in the copy.
    pub(crate) fn settle_copied_breaks(&self, first: &BlockPath, out: &mut [Block]) {
        let mut breaks = breaks_of(out).peekable();
        let Some(PathStep::Block(first)) = first.steps.first().filter(|_| breaks.peek().is_some())
        else {
            return;
        };
        let sections = self.effective_sections();
        let Some(from) = section_at(&sections, *first) else {
            return;
        };
        let shown = shown_by(&sections[..=from]).pop().unwrap_or_default();
        let mut last = from;
        for section in breaks {
            section.change = None;
            if last == from {
                shown.clone().put_into(section);
            }
            last += 1;
        }
        let behind = sections.get(last).map(SectionProps::from);
        if let Some(Block::Paragraph(p)) = out.last_mut() {
            let behind = behind.unwrap_or_else(|| self.body_section.clone());
            p.section_end = Some(Box::new(SectionProps {
                change: None,
                ..behind
            }));
        }
    }

    fn band(&self, header: bool, rid: &str) -> Option<&Vec<Block>> {
        match header {
            true => self.headers.get(rid),
            false => self.footers.get(rid),
        }
    }

    /// What tells the header (or footer) `rid` from one that says something
    /// else, in this document or in another one.
    fn band_mark(&self, header: bool, rid: &str) -> Option<u64> {
        let blocks = self.band(header, rid)?;
        let mut all = format!("{header}{blocks:?}").into_bytes();
        let mut keys = Vec::new();
        crate::for_each_image_mut(&mut blocks.clone(), &mut |kind| {
            keys.extend(kind.image_media_key().map(str::to_owned));
        });
        for blob in keys.iter().filter_map(|key| self.media.get(key.as_str())) {
            all.extend(media_fingerprint(&blob.data).to_le_bytes());
        }
        Some(crate::content_control::hash(&all))
    }

    /// The text of the header (or footer) `rid`, as a copy of all of it.
    fn copied_band(&self, header: bool, rid: &str) -> Option<Vec<Block>> {
        let root = match header {
            true => StoryRoot::Header(rid.to_owned()),
            false => StoryRoot::Footer(rid.to_owned()),
        };
        self.copied_story(&StoryRef::of(root), false)
    }
}

/// What a copy has written of its sections.
pub(crate) struct CopiedBreaks {
    /// The breaks there are, and how the text behind the last one begins.
    all: usize,
    behind: SectionType,
    written: usize,
    /// The headers and footers among it.
    bands: HashSet<(bool, u64)>,
    /// Bytes of pictures there is room for in them.
    room: usize,
}

impl CopiedBreaks {
    pub(crate) fn of(fragment: &[Block]) -> Self {
        let front = fragment.split_last().map_or(&[][..], |(_, front)| front);
        CopiedBreaks {
            all: front.iter().filter(|b| ends_a_section(b)).count(),
            behind: behind(fragment).map_or(SectionType::default(), |s| s.section_type),
            written: 0,
            bands: HashSet::new(),
            room: BAND_PICTURES,
        }
    }

    /// The attributes of the element that says what `section`, which ends in
    /// `doc`, is like. `band` writes a header or footer as HTML, with `room`
    /// for its pictures.
    pub(crate) fn attributes(
        &mut self,
        section: &SectionProps,
        doc: &DocumentTree,
        write: &dyn ObjectWriter,
        band: impl Fn(&[Block], &dyn ObjectWriter, &mut usize) -> String,
    ) -> Option<String> {
        self.written += 1;
        /* Behind them all is the last paragraph, which has no break. */
        if self.written > self.all.min(MAX_BREAKS) {
            return None;
        }
        let markup = write.section(section).filter(|m| m.len() <= MAX_MARKUP)?;
        let mut out = String::new();
        push_attr(&mut out, SECTION, &crate::base64::encode(&markup));
        push_attr(&mut out, KIND, section.section_type.token());
        if self.written == self.all {
            push_attr(&mut out, BEHIND, self.behind.token());
        }
        let mut own = Bands::of(section);
        for (slot, name) in SLOTS {
            let header = slot.0;
            let Some(rid) = own.at(slot).take() else {
                continue;
            };
            let Some(mark) = doc.band_mark(header, &rid) else {
                continue;
            };
            let mut html = String::new();
            if self.bands.insert((header, mark))
                && let Some(blocks) = doc.copied_band(header, &rid)
            {
                let of_its_part = write.in_band(header, &rid);
                html = band(
                    &blocks,
                    of_its_part.as_deref().unwrap_or(write),
                    &mut self.room,
                );
            }
            if html.len() > MAX_BAND {
                html.clear();
            }
            let [rid, html] = [rid, html].map(|said| crate::base64::encode(said.as_bytes()));
            push_attr(&mut out, name, &format!("{mark:016x} {rid} {html}"));
        }
        Some(out)
    }
}

/* ---- reading ----------------------------------------------------------- */

/// A header or a footer a paste brings.
#[derive(Clone, Debug)]
pub struct PastedBand {
    pub header: bool,
    /// The part its sections name, which the document has not yet.
    pub rid: String,
    pub body: Vec<Block>,
}

/// The section breaks of a fragment.
#[derive(Default)]
pub(crate) struct PastedBreaks {
    /// A section can end where the fragment lands.
    welcome: bool,
    /// The sections, by where the elements that say so stand in the markup.
    found: BTreeMap<usize, SectionProps>,
    /// How the text behind the last of them begins.
    kind: Option<SectionType>,
    /// The room there is behind the last of them.
    behind: Option<TextArea>,
    pub(crate) bands: Vec<PastedBand>,
}

/// Where `part` stands in `html`, a part of which it is.
fn place_in(html: &str, part: &str) -> usize {
    (part.as_ptr() as usize).saturating_sub(html.as_ptr() as usize)
}

impl HtmlTarget<'_> {
    /// The fragment may bring section breaks: it `lands` in the text of the
    /// document, outside of its tables.
    pub fn taking_breaks(mut self, lands: bool) -> Self {
        self.breaks.welcome = lands;
        self
    }

    /// Read what `html` says of its sections, their headers and footers
    /// included: a section has its size before what is in it is read.
    pub(crate) fn find_breaks(&mut self, html: &str) {
        if !self.breaks.welcome
            || self.place != PastePlace::Body
            || find_ci(html, SECTION).is_none()
        {
            return;
        }
        let (mut at, mut read) = (0, 0);
        let mut known = HashMap::new();
        while let Some(tag) = next_tag(html, at) {
            at = tag.after;
            if tag.end || tag.name != "span" || raw_attr(tag.body, SECTION).is_none() {
                continue;
            }
            read += 1;
            if read > MAX_BREAKS {
                break;
            }
            if let Some(section) = self.read_break(tag.body, &mut known) {
                let place = place_in(html, tag.body);
                self.breaks.found.insert(place, section);
                let behind = attr(tag.body, BEHIND);
                self.breaks.kind = behind.map(|kind| SectionType::named(&kind));
            }
        }
        self.breaks.behind = self.room;
        self.enter_section(0);
    }

    /// What follows byte `at` of the markup is in the next section to end.
    fn enter_section(&mut self, at: usize) {
        let next = self.breaks.found.range(at..).next();
        let room =
            next.map(|(_, section)| TextArea::of_section(&section.clone().into_section(0, 1)));
        self.room = room.or(self.breaks.behind);
    }

    /// The section that ends with the paragraph in which the element of the
    /// tag `body`, a part of `html`, stands.
    pub(crate) fn section_ending_at(
        &mut self,
        html: &str,
        body: &str,
    ) -> Option<Box<SectionProps>> {
        if self.breaks.found.is_empty() || self.place != PastePlace::Body {
            return None;
        }
        let at = place_in(html, body);
        let section = self.breaks.found.remove(&at)?;
        self.enter_section(at);
        Some(Box::new(section))
    }

    /// The section behind the breaks of `blocks`, what was read, as a fragment
    /// has it (module docs).
    pub(crate) fn end_breaks(&mut self, blocks: &mut [Block]) {
        if let Some(kind) = self.breaks.kind.take()
            && let Some(Block::Paragraph(last)) = blocks.last_mut()
        {
            last.section_end = Some(Box::new(SectionProps {
                section_type: kind,
                ..Default::default()
            }));
        }
    }

    /// `known`: the part each header and footer read so far has here.
    fn read_break(
        &mut self,
        body: &str,
        known: &mut HashMap<(bool, u64), String>,
    ) -> Option<SectionProps> {
        let markup = unpacked(&attr(body, SECTION)?, MAX_MARKUP)?;
        let mut section = self.objects?.section(&markup)?;
        let kind = attr(body, KIND);
        section.section_type = kind.map_or(SectionType::default(), |k| SectionType::named(&k));
        let mut bands = Bands::default();
        for (slot, name) in SLOTS {
            let Some(said) = raw_attr(body, name) else {
                continue;
            };
            let mut parts = said.splitn(3, ' ');
            let mark = parts.next().and_then(|m| u64::from_str_radix(m, 16).ok());
            let (Some(mark), Some(rid)) = (mark, parts.next()) else {
                continue;
            };
            let here = known.get(&(slot.0, mark)).cloned().or_else(|| {
                let html = parts.next().unwrap_or_default();
                self.band_named(slot.0, mark, rid, html, &section)
            });
            if let Some(here) = here {
                known.insert((slot.0, mark), here.clone());
                *bands.at(slot) = Some(here);
            }
        }
        bands.put_into(&mut section);
        Some(section)
    }

    /// The part that is the header (or footer) with this `mark`: the one the
    /// document has, or a new one with the text of `html`.
    fn band_named(
        &mut self,
        header: bool,
        mark: u64,
        rid: &str,
        html: &str,
        section: &SectionProps,
    ) -> Option<String> {
        let doc = self.document()?;
        let text = |said: &str, most| String::from_utf8(unpacked(said, most)?).ok();
        if let Some(rid) = text(rid, 1 << 10)
            && doc.band_mark(header, &rid) == Some(mark)
        {
            return Some(rid);
        }
        let html = text(html, MAX_BAND)?;
        let rid = doc.fresh_hf_rid_beside(|rid| self.breaks.bands.iter().any(|b| b.rid == rid));
        /* A header goes over the whole page, whatever the columns are. */
        let page = SectionProps {
            columns: ColumnSpec::default(),
            ..section.clone()
        };
        let room = TextArea::of_section(&page.into_section(0, 1));
        let (place, room) = (
            std::mem::replace(&mut self.place, PastePlace::HeaderFooter),
            self.room.replace(room),
        );
        let comments = self.comments.take();
        let sheet = Sheet::default();
        let html = displayed(&html, &sheet);
        let none = NoteTexts::default();
        let mut body = read_html(&html, &sheet, Source::Page(None), &none, self);
        (self.place, self.room, self.comments) = (place, room, comments);
        if !matches!(body.last(), Some(Block::Paragraph(_))) {
            body.push(Block::Paragraph(doc.new_paragraph()));
        }
        self.breaks.bands.push(PastedBand {
            header,
            rid: rid.clone(),
            body,
        });
        Some(rid)
    }
}

/* ---- pasting ----------------------------------------------------------- */

impl DocumentTree {
    /// This document with the headers and footers a paste brought, for the
    /// sections that will name them.
    pub fn with_pasted_bands(&self, bands: Vec<PastedBand>) -> Self {
        bands
            .into_iter()
            .fold(self.clone(), |doc, band| match band.header {
                true => doc.with_updated_header_part(&band.rid, band.body),
                false => doc.with_updated_footer_part(&band.rid, band.body),
            })
    }

    /// [`Self::insert_rich_blocks`], or with `review`
    /// [`Self::tracked_insert_rich_blocks`], of a fragment with its section
    /// breaks (module docs). They are left out where no section can end, and
    /// so is one in the last paragraph: the mark of that one is the target's.
    pub fn paste_fragment(
        &self,
        at: LogicalPos,
        fragment: &[Block],
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        self.paste_fragment_over(self, at, fragment, review)
    }

    /// [`Self::paste_fragment`] into what is left of `whole` without the
    /// selection the paste replaces.
    pub fn paste_fragment_over(
        &self,
        whole: &Self,
        at: LogicalPos,
        fragment: &[Block],
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        let front = fragment.split_last().map_or(&[][..], |(_, front)| front);
        let into = match self.rich_paste_target(&at) {
            Some((path, _)) if front.iter().any(ends_a_section) => path,
            _ => return self.paste_blocks(at, fragment, review),
        };
        let [PathStep::Block(first)] = into.steps[..] else {
            return self.paste_blocks(at, fragment, review);
        };
        let from = at.offset;
        let (mut out, caret) = self.paste_parted(at, fragment, review, true);
        if let Some(PathStep::Block(last)) = caret.path.steps.first() {
            /* A content control of the line that the paste goes through takes
            the first paragraph apart. */
            if let Some(Block::Paragraph(p)) = fragment.first()
                && let Some(section) = &p.section_end
                && first < *last
            {
                let _ = mutate_paragraph_in_top(&mut out.blocks, &BlockPath::top(first), |p| {
                    p.section_end.get_or_insert_with(|| section.clone());
                });
            }
            let behind = behind(fragment).map(|s| s.section_type);
            let own_way = from == 0 && review.is_none();
            out.settle_pasted_breaks([whole, self], first..*last, behind, own_way);
        }
        (out, caret)
    }

    /// The breaks a paste into `before` put into `blocks`, and the section they
    /// cut in two. `whole`: the document with what the paste replaces;
    /// `behind`: how the text behind them began in the copy; `own_way`: the
    /// first of them may begin as it did there.
    fn settle_pasted_breaks(
        &mut self,
        [whole, before]: [&Self; 2],
        blocks: std::ops::Range<u32>,
        behind: Option<SectionType>,
        own_way: bool,
    ) {
        let sections = before.effective_sections();
        let Some(cut) = section_at(&sections, blocks.start) else {
            return;
        };
        let whole = whole.effective_sections();
        let replaced = whole.len() > sections.len();
        let ahead = if replaced { &whole } else { &sections };
        let Some(front) = section_at(ahead, blocks.start) else {
            return;
        };
        let began = ahead[front].section_type;
        let behind = behind.filter(|_| !replaced);
        let behind = behind.unwrap_or(sections[cut].section_type);
        /* What was cut here comes back as it was. Text in front of it goes on
        beginning as it does, and a rejection has from the first section how
        the text behind began. */
        let own_way = own_way && !replaced && behind == began;
        let as_it_was = own_way && sections[cut].start_block == blocks.start;
        let mut shown = shown_by(&ahead[..=front]);
        let mut there = shown.pop().unwrap_or_default();
        let mut front = shown.pop().unwrap_or_default();
        let around = (front.clone(), there.clone());
        let mut copies = HashMap::new();
        let mut first = true;
        for block in blocks.clone() {
            let path = BlockPath::top(block);
            let ends = |p: &crate::Paragraph| p.section_end.clone();
            let Some(mut section) = self.paragraph_at_path(&path).and_then(ends) else {
                continue;
            };
            if first && !as_it_was {
                section.section_type = began;
            }
            let mut own = Bands::of(&section);
            for (slot, _) in SLOTS {
                let said = own.at(slot).take();
                let said = said.or_else(|| there.at(slot).clone().filter(|_| first));
                let part = said.map(|rid| {
                    let mut around = around.clone();
                    let goes_on = [around.0.at(slot).clone(), around.1.at(slot).clone()];
                    if goes_on.contains(&Some(rid.clone())) || !before.names_band(slot.0, &rid) {
                        return rid;
                    }
                    let copy = copies.entry((slot.0, rid));
                    let (doc, from) = (&mut *self, copy.key().1.clone());
                    let copy = copy.or_insert_with(|| {
                        let (with, copy) = doc.with_copied_part(slot.0, &from);
                        *doc = with;
                        copy
                    });
                    copy.clone()
                });
                if part.is_some() && part != *front.at(slot) {
                    front.at(slot).clone_from(&part);
                    *own.at(slot) = part;
                }
            }
            own.put_into(&mut section);
            let _ = mutate_paragraph_in_top(&mut self.blocks, &path, |p| {
                p.section_end = Some(section);
            });
            first = false;
        }
        if first {
            return;
        }
        let even = before.settings.even_and_odd_headers;
        let painted = painted_hf_roles(sections[cut].title_pg, even);
        let mut stays = shown_by(&sections[..=cut]).pop().unwrap_or_default();
        let mut kept = Bands::default();
        for (slot, _) in SLOTS {
            let was = stays.at(slot).take();
            if was == *front.at(slot) {
                continue;
            }
            *kept.at(slot) = match was {
                None if painted.contains(&slot.1) => {
                    let (doc, rid) = self.with_blank_part(slot.0);
                    *self = doc;
                    Some(rid)
                }
                was => was,
            };
        }
        self.change_section_at(blocks.end, |section| {
            section.begin_with(behind);
            kept.clone().put_into(section);
        });
    }

    /// Whether the header (or footer) `rid` was made here and is empty.
    fn is_blank_part(&self, header: bool, rid: &str) -> bool {
        let empty = |blocks: &Vec<Block>| matches!(&blocks[..], [Block::Paragraph(p)] if p.text.is_empty() && p.body_xml.is_none());
        rid.starts_with(OWN_HF_RID) && self.band(header, rid).is_some_and(empty)
    }

    /// Whether some section names the header (or footer) `rid` as its own.
    fn names_band(&self, header: bool, rid: &str) -> bool {
        let of = |s: &Section| {
            if header {
                s.header_refs.clone()
            } else {
                s.footer_refs.clone()
            }
        };
        let sections = self.effective_sections();
        let mut all = sections
            .iter()
            .map(of)
            .flat_map(|r| [r.default, r.first, r.even]);
        all.any(|own| own.as_deref() == Some(rid))
    }

    /// A break in front of the section at `block` was taken back: what that
    /// section was given for its own only to keep it
    /// ([`Self::settle_pasted_breaks`]) comes from the section in front of it
    /// again.
    pub(crate) fn link_bands_again(&mut self, block: u32) {
        let sections = self.effective_sections();
        let Some(at) = section_at(&sections, block) else {
            return;
        };
        let front = at
            .checked_sub(1)
            .and_then(|n| shown_by(&sections[..=n]).pop());
        let mut front = front.unwrap_or_default();
        let mut own = Bands::of(&SectionProps::from(&sections[at]));
        let mut linked = false;
        for (slot, _) in SLOTS {
            let Some(rid) = own.at(slot).clone() else {
                continue;
            };
            let again = match front.at(slot) {
                Some(shown) => *shown == rid,
                None => self.is_blank_part(slot.0, &rid),
            };
            if again {
                *own.at(slot) = None;
                linked = true;
            }
        }
        if linked {
            self.change_section_at(block, |section| own.clone().put_into(section));
        }
    }
}

#[cfg(test)]
#[path = "section_copy_tests.rs"]
mod tests;
