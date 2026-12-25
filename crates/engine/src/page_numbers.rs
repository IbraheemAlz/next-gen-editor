//! Issue #1050 — Word's Insert > Page Numbers: a line with a `PAGE` field at
//! the left, in the middle or at the right of a header or footer, taken away
//! again, and how a section counts its pages.
//!
//! Measured in Word for the web: the number goes on the KIND of page the user
//! is on (first, even or any other) in every section that has such pages, into
//! the header or footer these pages show, above the text that is there, and a
//! number that one already has gives way to it. Two things differ on purpose.
//! Word empties the line of the old number, every word of it, and leaves the
//! empty line; here only the number and the words that belong to it go ("Page
//! 3 of 12"), and a line with nothing else goes with them. And Word's "Remove
//! Page Numbers" takes the footer's alone; here it takes the header's too.

use std::collections::BTreeSet;

use crate::Vector;

use crate::direct_borders::is_drawn;
use crate::drawing::{Shape, ShapeFill};
use crate::nesting::for_each_paragraph_nested;
use crate::tracked::stamp_inserted;
use crate::{
    Alignment, Block, BlockList, BlockPath, CellBorders, DocumentTree, Field, HeaderFooterRefs,
    HeaderFooterRole, InlineKind, InlineObject, LogicalPos, PageNumType, Paragraph, PathStep,
    ReviewStamp, Section, SectionScope, Table, TextDirection, block_at_descend, envelope,
    insert_block_after_path_in_top, mutate_paragraph_in_top, resolve_hf_inheritance, snap_offset,
};

#[path = "tracked_page_numbers.rs"]
mod recorded;

/// The side of the paper the number stands on, in a right-to-left document
/// too.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberPlace {
    Left,
    Center,
    Right,
}

/// One choice in the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewPageNumber {
    /// In the header, else in the footer.
    pub header: bool,
    pub place: NumberPlace,
    /// "3 of 12" instead of "3".
    pub with_count: bool,
    /// The kind of page that gets it.
    pub role: HeaderFooterRole,
    /// The line reads from right to left.
    pub rtl: bool,
}

/// The header or footer being edited, and places in it that keep standing
/// beside the same text.
#[derive(Debug, Clone, PartialEq)]
pub struct OpenBand {
    pub header: bool,
    pub rid: String,
    pub carets: Vec<LogicalPos>,
}

/// What stands beside a page number and means nothing without it, in lower
/// case.
const PAGE_WORDS: &[&str] = &[
    "page",
    "pages",
    "pg",
    "p",
    "no",
    "number",
    "sheet",
    "صفحة",
    "الصفحة",
    "صفحه",
    "ص",
    "رقم",
    "صفحہ",
    "עמוד",
    "עמ",
    "דף",
    "seite",
    "s",
    "nr",
    "página",
    "pagina",
    "pág",
    "pag",
    "blz",
    "sayfa",
    "strona",
    "strana",
    "str",
    "страница",
    "сторінка",
    "стр",
    "sida",
    "side",
    "sivu",
    "oldal",
    "σελίδα",
    "σελ",
    "halaman",
    "hal",
    "trang",
    "第",
    "页",
    "頁",
    "ページ",
    "페이지",
    "쪽",
];

fn says(f: &Field, keyword: &str) -> bool {
    let first = f.instruction.split_whitespace().next();
    f.is_local() && first.is_some_and(|w| w.eq_ignore_ascii_case(keyword))
}

impl Paragraph {
    /// Where the text is a number the page gives: the page's own, how many
    /// there are, the same two of the section. In order; numbers side by side
    /// are one stretch.
    pub fn numbers_from_the_page(&self) -> Vec<std::ops::Range<u32>> {
        let kinds = ["PAGE", "NUMPAGES", "SECTION", "SECTIONPAGES"];
        let given = |f: &&Field| f.start < f.end && kinds.iter().any(|kind| says(f, kind));
        let mut out: Vec<_> = self
            .fields
            .iter()
            .filter(given)
            .map(|f| f.start..f.end)
            .collect();
        crate::sort::by_key(&mut out, |r| r.start);
        out.dedup_by(|next, kept| {
            let joined = next.start <= kept.end;
            if joined {
                kept.end = kept.end.max(next.end);
            }
            joined
        });
        out
    }
}

fn words(text: &str) -> impl DoubleEndedIterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
}

fn is_page_word(word: &str) -> bool {
    PAGE_WORDS.contains(&word.to_lowercase().as_str())
}

/// Whether `text` says "page" or nothing, "P a g e" in one of Word's own
/// designs included.
fn only_page_words(text: &str) -> bool {
    let letters: String = words(text).collect();
    words(text).all(is_page_word) || is_page_word(&letters)
}

/// What parts a line into pieces that have nothing to do with each other.
fn is_wall(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\r' | '\u{2028}' | '\u{000C}' | '\u{000E}' | '\u{FFFC}'
    )
}

/// What joins a number to the text beside it.
fn is_joint(c: char) -> bool {
    c.is_whitespace() || "-–—|/•·:;,،#~*_".contains(c)
}

/// What is left of the text in front of a number and of the text behind it
/// when the number goes: without the word "page" next to it, and without the
/// dash or the brackets that joined them.
fn left_beside<'a>(front: &'a str, back: &'a str) -> (&'a str, &'a str) {
    let (mut a, mut b) = (front, back);
    if only_page_words(a) {
        a = "";
    }
    while let Some(word) = words(a).next_back().filter(|w| is_page_word(w)) {
        a = &a[..a.rfind(word).unwrap_or(0)];
    }
    if only_page_words(b) {
        b = "";
    }
    while let Some(word) = words(b).next().filter(|w| is_page_word(w)) {
        b = &b[b.find(word).map_or(b.len(), |at| at + word.len())..];
    }
    match (a.is_empty(), b.is_empty()) {
        (false, true) => a = a.trim_end_matches(|c| is_joint(c) || "([{<«".contains(c)),
        (true, false) => b = b.trim_start_matches(|c| is_joint(c) || ".)]}>»".contains(c)),
        (false, false) if a.ends_with(char::is_whitespace) => b = b.trim_start(),
        _ => {}
    }
    (a, b)
}

/// Whether a paragraph of `blocks`, one in a cell or a text box included,
/// shows the number of its page.
fn holds_number(blocks: &[Block]) -> bool {
    blocks.iter().any(|b| match b {
        Block::Paragraph(p) => has_number(p),
        Block::Table(t) => {
            let mut cells = t.rows.iter().flat_map(|r| &r.cells);
            cells.any(|c| holds_number(&c.blocks))
        }
    })
}

/// A number deleted in review mode is none any more.
fn has_number(p: &Paragraph) -> bool {
    let shows = |f: &Field| says(f, "PAGE") && is_there(p, f.start, f.end);
    p.fields.iter().any(shows) || p.inline_objects.iter().any(|o| object_goes(p, o))
}

/// Whether some of the text `s..e` is not deleted in review mode.
fn is_there(p: &Paragraph, s: u32, e: u32) -> bool {
    s >= e || !p.live_ranges(s, e).is_empty()
}

/// Whether a page number stands in `o`, which `p` holds.
fn object_goes(p: &Paragraph, o: &InlineObject) -> bool {
    object_holds_number(o) && is_there(p, o.at, o.at + '\u{FFFC}'.len_utf8() as u32)
}

fn object_holds_number(o: &InlineObject) -> bool {
    o.stories().any(|s| holds_number(&s.body))
}

/// The pieces of `p` that are the number of its page: the `PAGE` field, a page
/// count behind it, and the words beside them that only go with a number. In
/// order, apart from each other.
fn numbers_of(p: &Paragraph) -> Vec<(u32, u32)> {
    let text = |s: u32, e: u32| p.text.get(s as usize..e as usize).unwrap_or_default();
    let there = |f: &&Field| f.is_local() && is_there(p, f.start, f.end);
    let mut fields: Vec<&Field> = p.fields.iter().filter(there).collect();
    crate::sort::by_key(&mut fields, |f| (f.start, f.end));
    let mut found: Vec<(u32, u32, bool)> = Vec::new();
    let mut last = None;
    for f in &fields {
        let page = says(f, "PAGE");
        if !page && !says(f, "NUMPAGES") && !says(f, "SECTIONPAGES") {
            last = None;
            continue;
        }
        /* "3 of 12" is one number. */
        let goes_on = last.is_some_and(|end| {
            let between = text(end, f.start);
            !between.contains(is_wall) && words(between).count() <= 2
        });
        match found.last_mut() {
            Some((_, end, has_page)) if goes_on && !(page && *has_page) => {
                *end = f.end;
                *has_page |= page;
            }
            _ => found.push((f.start, f.end, page)),
        }
        last = Some(f.end);
    }
    let mut out: Vec<(u32, u32)> = Vec::new();
    for (start, end, _) in found.into_iter().filter(|(.., has_page)| *has_page) {
        let from = fields.iter().map(|f| f.end).filter(|e| *e <= start).max();
        let to = fields.iter().map(|f| f.start).filter(|s| *s >= end).min();
        let front = text(from.unwrap_or(0), start);
        let back = text(end, to.unwrap_or(p.text.len() as u32));
        let front = front.rsplit(is_wall).next().unwrap_or_default();
        let back = back.split(is_wall).next().unwrap_or_default();
        let (a, b) = left_beside(front, back);
        let start = start - (front.len() - a.len()) as u32;
        let end = end + (back.len() - b.len()) as u32;
        match out.last_mut() {
            Some((_, e)) if start <= *e => *e = end.max(*e),
            _ => out.push((start, end)),
        }
    }
    out
}

fn draws(b: &CellBorders) -> bool {
    let edges = [
        &b.top,
        &b.left,
        &b.bottom,
        &b.right,
        &b.inside_h,
        &b.inside_v,
    ];
    edges.into_iter().any(is_drawn)
}

/// Whether block `i` can go: a header and a cell keep a block, and an empty
/// paragraph parts a table from the next one or closes the list behind it.
fn can_go(list: &impl BlockList, i: usize) -> bool {
    let table = |k: usize| matches!(list.block(k), Some(Block::Table(_)));
    let last = i + 1 == list.block_count();
    list.block_count() > 1 && !(i > 0 && table(i - 1) && (last || table(i + 1)))
}

fn block_in<'a>(band: &'a Vector<Block>, path: &BlockPath) -> Option<&'a Block> {
    let PathStep::Block(n) = path.steps.first()? else {
        return None;
    };
    block_at_descend(band.get(*n as usize)?, &path.steps[1..])
}

/// [`can_go`] for the block at `path`.
fn can_go_at(band: &Vector<Block>, path: &BlockPath) -> bool {
    let Some((PathStep::Block(n), container)) = path.steps.split_last() else {
        return false;
    };
    let Some((PathStep::Cell { row, col }, table)) = container.split_last() else {
        return can_go(band, *n as usize);
    };
    let table = block_in(
        band,
        &BlockPath {
            steps: table.to_vec(),
        },
    );
    let cell = table
        .and_then(Block::as_table)
        .and_then(|t| t.rows.get(*row as usize)?.cells.get(*col as usize));
    cell.is_some_and(|c| can_go(&c.blocks, *n as usize))
}

/// The text `s..e` of the paragraph at `path` went.
fn follow_text(carets: &mut [LogicalPos], path: &BlockPath, (s, e): (u32, u32)) {
    for c in carets.iter_mut().filter(|c| c.path == *path) {
        c.offset = match c.offset {
            o if o >= e => o - (e - s),
            o => o.min(s),
        };
    }
}

/// The block at `path` went: a place in it is at the start of what stands
/// there now.
fn follow_block(carets: &mut [LogicalPos], path: &BlockPath) {
    let Some((PathStep::Block(gone), container)) = path.steps.split_last() else {
        return;
    };
    for c in carets {
        if !c.path.steps.starts_with(container) {
            continue;
        }
        match c.path.steps.get_mut(container.len()) {
            Some(PathStep::Block(n)) if n == gone => *c = LogicalPos::new(path.clone(), 0),
            Some(PathStep::Block(n)) if *n > *gone => *n -= 1,
            _ => {}
        }
    }
}

/// `at` in a paragraph of `band`: the first one of a table that stands there,
/// the end of the last one when nothing does.
fn settled(band: &Vector<Block>, at: &LogicalPos) -> LogicalPos {
    let mut path = at.path.clone();
    let mut offset = at.offset;
    if block_in(band, &path).is_none()
        && let Some(PathStep::Block(n)) = path.steps.last_mut()
        && *n > 0
    {
        *n -= 1;
        offset = u32::MAX;
    }
    while let Some(Block::Table(_)) = block_in(band, &path) {
        path = path
            .push(PathStep::Cell { row: 0, col: 0 })
            .push(PathStep::Block(0));
        offset = 0;
    }
    let text = block_in(band, &path).and_then(Block::as_paragraph);
    LogicalPos::new(path, text.map_or(0, |p| snap_offset(&p.text, offset)))
}

/// Whether `a` says and shows what `b` does, the numbers aside.
fn same_line(a: &Paragraph, b: &Paragraph) -> bool {
    let line = |p: &Paragraph| {
        let mut fields: Vec<&Field> = p.fields.iter().filter(|f| f.is_local()).collect();
        crate::sort::by_key(&mut fields, |f| f.start);
        let mut text = p.text.clone();
        for f in fields.iter().rev() {
            if text.get(f.start as usize..f.end as usize).is_some() {
                text.replace_range(f.start as usize..f.end as usize, "#");
            }
        }
        let codes: Vec<String> = fields.iter().map(|f| f.keyword()).collect();
        (text, codes, p.props.alignment, p.props.direction)
    };
    line(a) == line(b)
}

impl DocumentTree {
    /// Whether a header or footer of `sections`, the document's own, shows the
    /// number of its page.
    pub fn has_page_numbers_in(&self, sections: &[Section]) -> bool {
        let mut bands = self.bands_of(sections);
        bands.any(|(.., blocks)| holds_number(blocks))
    }

    /// The headers and footers `sections` name: which of the two, the part and
    /// its content. One that several name comes several times.
    fn bands_of<'a>(
        &'a self,
        sections: &'a [Section],
    ) -> impl Iterator<Item = (bool, &'a str, &'a Vec<Block>)> {
        sections.iter().flat_map(move |s| {
            let slots = |r: &'a HeaderFooterRefs| [&r.default, &r.first, &r.even];
            let of = move |header: bool, refs, parts: &'a crate::Parts<String, Vec<Block>>| {
                slots(refs).into_iter().flatten().filter_map(move |rid| {
                    let (rid, blocks) = parts.get_key_value(rid)?;
                    Some((header, rid.as_str(), blocks))
                })
            };
            of(true, &s.header_refs, &self.headers).chain(of(false, &s.footer_refs, &self.footers))
        })
    }

    /// Word's Insert > Page Numbers (module docs), recorded with `review`. The
    /// places `open` keeps stand behind the new number when it went into that
    /// header or footer. `None` when these pages show exactly this number
    /// already.
    pub fn try_insert_page_numbers(
        &self,
        new: &NewPageNumber,
        open: Option<&mut OpenBand>,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        let sections = self.effective_sections();
        let (mut next, style) = self.with_style_for(if new.header { "Header" } else { "Footer" });
        let line = next.page_number_line(new, style);
        let mut open = open.filter(|o| o.header == new.header);
        let mut refs = resolve_hf_inheritance(&sections);
        let mut seen = BTreeSet::new();
        let mut changed = false;
        for (i, section) in sections.iter().enumerate() {
            if !self.has_pages_of(section, new.role) {
                continue;
            }
            let shown = refs.get(i).and_then(|(header, footer)| {
                let slots = if new.header { header } else { footer };
                slots.resolve(new.role).map(str::to_owned)
            });
            let part = shown.and_then(|rid| {
                let parts = if new.header {
                    &next.headers
                } else {
                    &next.footers
                };
                let blocks = parts.get(&rid)?.clone();
                Some((rid, blocks))
            });
            let Some((rid, blocks)) = part else {
                let rid = next.fresh_hf_rid();
                let pos = LogicalPos::new(BlockPath::top(section.start_block), 0);
                let only = Block::Paragraph(line.clone());
                let only = match review {
                    Some(r) => stamp_inserted(&only, r.author, r.date),
                    None => only,
                };
                next = next
                    .with_band(new.header, &rid, vec![only])
                    .set_section_hf_ref_at(pos, new.header, new.role, Some(&rid));
                /* What the next sections inherit. */
                refs = resolve_hf_inheritance(&next.effective_sections());
                seen.insert(rid);
                changed = true;
                continue;
            };
            /* Sections that share a header share its number. */
            if !seen.insert(rid.clone()) {
                continue;
            }
            if next.shows_this_line(&blocks, &line, review.is_some()) {
                continue;
            }
            let (blocks, behind) = match review {
                Some(review) => next.with_line_recorded(blocks, &line, review),
                None => {
                    let rest = next.without_page_numbers(&blocks, &mut []);
                    let blocks = next.with_line_on_top(rest.unwrap_or(blocks), line.clone());
                    let behind = LogicalPos::new(BlockPath::top(0), line.text.len() as u32);
                    (blocks, behind)
                }
            };
            if let Some(open) = open.as_mut().filter(|o| o.rid == rid) {
                open.carets.fill(behind);
            }
            next = next.with_band(new.header, &rid, blocks);
            changed = true;
        }
        changed.then_some(next)
    }

    /// Every page number out of every header and footer (module docs),
    /// recorded with `review`. The places `open` keeps stay beside their text.
    /// `None` when there is none.
    pub fn try_remove_page_numbers(
        &self,
        mut open: Option<&mut OpenBand>,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<Self> {
        let sections = self.effective_sections();
        let mut next = self.clone();
        let mut seen = BTreeSet::new();
        let mut changed = false;
        for (header, rid, blocks) in self.bands_of(&sections) {
            if !seen.insert((header, rid)) {
                continue;
            }
            let open = open.as_mut().filter(|o| o.header == header && o.rid == rid);
            let carets = open.map_or(&mut [][..], |o| &mut o.carets[..]);
            let left = match review {
                Some(review) => self.with_numbers_deleted(blocks, carets, review),
                None => self.without_page_numbers(blocks, carets),
            };
            if let Some(blocks) = left {
                next = next.with_band(header, rid, blocks);
                changed = true;
            }
        }
        changed.then_some(next)
    }

    /// `<w:pgNumType>` of the sections in `scope`: the format of their page
    /// numbers and the number their first page has (`None` = it goes on from
    /// the section before). `None` when they count like that already.
    pub fn try_set_page_numbering_at(
        &self,
        scope: impl Into<SectionScope>,
        numbering: PageNumType,
    ) -> Option<Self> {
        self.try_update_sections_in(&scope.into(), |s| s.page_num = numbering)
    }

    fn with_band(&self, header: bool, rid: &str, blocks: Vec<Block>) -> Self {
        if header {
            self.with_updated_header_part(rid, blocks)
        } else {
            self.with_updated_footer_part(rid, blocks)
        }
    }

    /// The line that says the number, in Word's `Header` / `Footer` style.
    fn page_number_line(&self, new: &NewPageNumber, style: String) -> Paragraph {
        let mut p = self.new_paragraph_in_style(Some(style));
        let mut fields = vec![("", "PAGE")];
        let of = format!(" {} ", self.of_word(new.rtl));
        if new.with_count {
            fields.push((&of, "NUMPAGES"));
        }
        for (words, instruction) in fields {
            p.text.push_str(words);
            let start = p.text.len() as u32;
            p.text.push('1');
            p.fields.push(Field {
                start,
                end: start + 1,
                instruction: instruction.to_owned(),
                span: None,
                source: None,
            });
        }
        let direction = if new.rtl {
            TextDirection::Rtl
        } else {
            TextDirection::Ltr
        };
        let alignment = match (new.place, new.rtl) {
            (NumberPlace::Center, _) => Alignment::Center,
            (NumberPlace::Left, false) | (NumberPlace::Right, true) => Alignment::Start,
            _ => Alignment::End,
        };
        p.props.direction = Some(direction);
        p.direct_overrides.direction = Some(direction);
        p.props.alignment = Some(alignment);
        p.direct_overrides.alignment = Some(alignment);
        p.dirty = true;
        p
    }

    /// "of" in "3 of 12", in a right-to-left document that of the language
    /// its text is in, Arabic when it names none.
    fn of_word(&self, rtl: bool) -> &'static str {
        if !rtl {
            return "of";
        }
        let lang = self.style_run_defaults.lang.as_deref();
        let tag = lang.and_then(|l| l.bidi.as_deref()).unwrap_or_default();
        match tag.split(['-', '_']).next().unwrap_or_default() {
            "he" | "iw" => "מתוך",
            "fa" | "ur" => "از",
            _ => "من",
        }
    }

    /// Whether nothing of `block` would be seen on the page: no text, object
    /// or list number, no line and no colour.
    fn shows_nothing(&self, block: &Block) -> bool {
        match block {
            Block::Paragraph(p) => {
                p.text.trim().is_empty()
                    && p.inline_objects.is_empty()
                    && p.list_item.is_none()
                    && p.props.shade(self.theme.as_deref()).is_none()
                    && !p.props.borders.as_ref().is_some_and(draws)
            }
            Block::Table(t) => {
                let mut blocks = t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks);
                blocks.all(|b| self.shows_nothing(b)) && {
                    let format = self.table_format(t);
                    let mut cells = format.rows.iter().flatten();
                    cells.all(|c| c.shading.is_none() && !draws(&c.borders))
                }
            }
        }
    }

    /// The three empty cells Word sets up in a new header.
    fn is_words_scaffold(&self, t: &Table) -> bool {
        t.rows.len() == 1
            && t.rows[0].cells.len() == 3
            && self.shows_nothing(&Block::Table(t.clone()))
    }

    /// `line` above the text of a header or footer, in the place of the empty
    /// line it begins with.
    fn with_line_on_top(&self, mut blocks: Vec<Block>, line: Paragraph) -> Vec<Block> {
        if blocks.len() > 1
            && let Some(Block::Table(t)) = blocks.first()
            && self.is_words_scaffold(t)
        {
            envelope::remove_handing_over(&mut blocks, 0);
        }
        match blocks.first() {
            Some(Block::Paragraph(first)) if self.shows_nothing(&blocks[0]) => {
                let empty = first.delete_text(0, first.text.len() as u32);
                blocks[0] = Block::Paragraph(empty.reads_as_line(&line, None));
            }
            _ => blocks.insert(0, Block::Paragraph(line)),
        }
        blocks
    }

    /// `blocks`, the content of a header, a footer or a text box in one,
    /// without its page numbers. `None` when it has none.
    fn without_page_numbers(
        &self,
        blocks: &[Block],
        carets: &mut [LogicalPos],
    ) -> Option<Vec<Block>> {
        let mut paths = Vec::new();
        for_each_paragraph_nested(blocks, &mut |path, p| {
            if has_number(p) {
                paths.push(path);
            }
        });
        let mut band: Vector<Block> = blocks.iter().cloned().collect();
        let mut changed = false;
        /* From the end: the places in front of a change stay right. */
        for path in paths.iter().rev() {
            let (mut taken, mut done) = (Vec::new(), false);
            mutate_paragraph_in_top(&mut band, path, |p| (taken, done) = self.take_numbers(p));
            changed |= done;
            for &piece in taken.iter().rev() {
                follow_text(carets, path, piece);
            }
            if !taken.is_empty() {
                self.drop_emptied(&mut band, path.clone(), carets);
            }
        }
        for c in carets.iter_mut() {
            *c = settled(&band, c);
        }
        changed.then(|| band.into_iter().collect())
    }

    /// Take the page numbers out of `p`: the pieces of its text that went, and
    /// whether anything of it did.
    fn take_numbers(&self, p: &mut Paragraph) -> (Vec<(u32, u32)>, bool) {
        let (pieces, boxes) = self.number_pieces(p);
        let mut changed = !pieces.is_empty();
        for o in &mut p.inline_objects {
            if boxes.contains(&o.at)
                && let InlineKind::TextBox { story, .. } = &mut o.kind
                && let Some(body) = self.without_page_numbers(&story.body, &mut [])
            {
                story.body = body;
                story.dirty = true;
                changed = true;
            }
        }
        for &(s, e) in pieces.iter().rev() {
            *p = p.delete_text(s, e);
        }
        (pieces, changed)
    }

    /// What goes with the page numbers of `p`: pieces of its text, in order, a
    /// box that was made for the number among them, and where the boxes stand
    /// that lose a number of their own.
    fn number_pieces(&self, p: &Paragraph) -> (Vec<(u32, u32)>, Vec<u32>) {
        let mut pieces = numbers_of(p);
        let mut boxes = Vec::new();
        for o in p.inline_objects.iter().filter(|o| object_goes(p, o)) {
            /* A box that was made for the number goes with it: nothing else
            is said or pictured in it. */
            let picture = |s: &Shape| matches!(s.fill, ShapeFill::Picture { .. });
            let pictured = o.drawing.as_ref();
            let says_more = o.stories().any(|s| {
                let rest = self.without_page_numbers(&s.body, &mut []);
                let rest = rest.as_deref().unwrap_or(&s.body);
                !rest.iter().all(|b| self.shows_nothing(b))
            });
            if !says_more && !pictured.is_some_and(|d| d.shapes.iter().any(picture)) {
                pieces.push((o.at, o.at + '\u{FFFC}'.len_utf8() as u32));
            } else {
                boxes.push(o.at);
            }
        }
        pieces.sort_unstable();
        (pieces, boxes)
    }

    /// The paragraph at `path` lost its number. When it has nothing else it
    /// goes, and so does the table around it that has nothing else.
    fn drop_emptied(
        &self,
        band: &mut Vector<Block>,
        mut path: BlockPath,
        carets: &mut [LogicalPos],
    ) {
        while let Some(block) = block_in(band, &path)
            && self.shows_nothing(block)
        {
            if can_go_at(band, &path) {
                envelope::remove_block(band, &path);
                follow_block(carets, &path);
            } else if let Block::Paragraph(p) = block {
                /* A line has to stand here: an empty one, out of the control
                the number may have been in. */
                let mut line = Block::Paragraph(p.delete_text(0, p.text.len() as u32));
                *line.body_xml_mut() = None;
                insert_block_after_path_in_top(band, &path, line);
                envelope::remove_block(band, &path);
            }
            let Some(outside) = path.steps.len().checked_sub(2).filter(|n| *n > 0) else {
                return;
            };
            path.steps.truncate(outside);
        }
    }
}

#[cfg(test)]
#[path = "page_numbers_tests.rs"]
mod tests;
