//! Issue #1317 — `STYLEREF`: what the text in a style that is nearest to a
//! place says (ECMA-376 §17.16.5.59). In a header or a footer the place is the
//! page, so every page of a book shows the chapter it is in; in the text it is
//! the field, so a caption says the number of its chapter.
//!
//! * [`StyleRef`] is what the code of such a field asks for.
//! * [`StyledTexts`] are the texts of the body in the styles the headers and
//!   footers ask for, and the headings whose number the numbers of the pages
//!   begin with (issue #1194). Which of them stand on a page only the layout
//!   knows; what it finds out it hands to the one evaluator as [`PageTexts`].
//! * A field in the text shows what it was last updated with, like every
//!   reference ([`DocumentTree::updated_references`]).
//!
//! A style the document does not know is no answer: the stored text stays. One
//! without any text is, in Word's words ([`NO_TEXT`]).

use std::sync::Arc;

use crate::nesting::for_each_paragraph_nested;
use crate::references::{Item, Places, numbered, spelled_number};
use crate::toc::{entry_text_between, heading_style_level};
use crate::{
    Block, BlockPath, DocumentTree, FieldInstruction, HiddenText, LogicalPos, Paragraph, Section,
    StoryRef, TypedField,
};

/// Word's own words.
pub(crate) const NO_TEXT: &str = "Error! No text of specified style in document.";

/// What a `STYLEREF` field asks for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct StyleRef {
    /// The style as the code names it: by its name, or a built-in heading by
    /// its level.
    pub style: String,
    /// `\l`: the last text on the page, not the first.
    pub last: bool,
    pub part: StyledPart,
    /// `\t`, and `\s` of a caption's field: of a number the numerals and what
    /// is between them, `2` of `Chapter 2`.
    pub numerals: bool,
    pub letters: Option<Letters>,
}

/// What of the text it finds the field shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum StyledPart {
    Text,
    /// The number of the paragraph (`\n`).
    Number,
    /// With the levels above it: all (`\w`), or those the field does not stand
    /// under itself (`\r`).
    FullNumber,
    RelativeNumber,
    /// "above" or "below" (`\p`).
    Position,
}

/// `\* Upper` and its like.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Letters {
    Upper,
    Lower,
    /// The first letter is a capital, or that of each word.
    FirstCapital,
    Capitals,
}

impl StyleRef {
    /// `None` for a code that names no style, or asks for something else than
    /// we know: its stored result stands.
    pub fn of(code: &FieldInstruction) -> Option<Self> {
        let style = code.args.first().map(|s| s.trim())?;
        if code.keyword != "STYLEREF" || style.is_empty() {
            return None;
        }
        let mut out = Self {
            style: style.to_owned(),
            last: false,
            part: StyledPart::Text,
            numerals: false,
            letters: None,
        };
        for switch in &code.switches {
            match switch.name.as_str() {
                "l" => out.last = true,
                "n" => out.part = StyledPart::Number,
                "s" => (out.part, out.numerals) = (StyledPart::Number, true),
                "w" => out.part = StyledPart::FullNumber,
                "r" => out.part = StyledPart::RelativeNumber,
                "p" => out.part = StyledPart::Position,
                "t" => out.numerals = true,
                "*" => match switch.arg.as_deref()?.to_ascii_lowercase().as_str() {
                    "mergeformat" | "charformat" => {}
                    "upper" => out.letters = Some(Letters::Upper),
                    "lower" => out.letters = Some(Letters::Lower),
                    "firstcap" => out.letters = Some(Letters::FirstCapital),
                    "caps" => out.letters = Some(Letters::Capitals),
                    _ => return None,
                },
                _ => return None,
            }
        }
        Some(out)
    }

    /// Whether it shows a number, and not the text.
    pub(crate) fn is_number(&self) -> bool {
        matches!(
            self.part,
            StyledPart::Number | StyledPart::FullNumber | StyledPart::RelativeNumber
        )
    }

    fn in_letters(&self, text: &str) -> String {
        let capital = |word: &str| {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_uppercase().to_string());
            first.unwrap_or_default() + chars.as_str()
        };
        match self.letters {
            None => text.to_owned(),
            Some(Letters::Upper) => text.to_uppercase(),
            Some(Letters::Lower) => text.to_lowercase(),
            Some(Letters::FirstCapital) => capital(text),
            Some(Letters::Capitals) => text.split_inclusive(' ').map(capital).collect(),
        }
    }
}

/// Text in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledText {
    pub path: BlockPath,
    /// Where in its paragraph the text in a character style is; a paragraph in
    /// the style is one text.
    pub part: Option<(u32, u32)>,
    text: String,
    item: Option<Item>,
}

/// The styles a code means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct StyleIds {
    paragraph: Vec<String>,
    /// The one of the paragraphs that name none is among them.
    unnamed: bool,
    character: Vec<String>,
}

/// Words for "heading": Word names the built-in styles in the language of its
/// user in a field code, and in English in the document (`w:name`).
const HEADING_WORDS: [&str; 20] = [
    "العنوان",
    "عنوان",
    "الرأس",
    "כותרת",
    "überschrift",
    "titre",
    "título",
    "titolo",
    "kop",
    "rubrik",
    "overskrift",
    "otsikko",
    "nagłówek",
    "заголовок",
    "başlık",
    "nadpis",
    "标题",
    "標題",
    "見出し",
    "제목",
];

/// The level of the built-in heading `name` is, in the languages of
/// [`HEADING_WORDS`].
fn localized_heading(name: &str) -> Option<u8> {
    let name = name.to_lowercase();
    let word = HEADING_WORDS.iter().find_map(|w| name.strip_prefix(w))?;
    let mut digits = word.trim().chars();
    let digit = match digits.next()? {
        c @ '٠'..='٩' => c as u32 - '٠' as u32,
        c => c.to_digit(10)?,
    };
    (digits.next().is_none() && (1..=9).contains(&digit)).then_some(digit as u8)
}

impl StyleIds {
    /// `None`: the document has no such style.
    fn named(doc: &DocumentTree, name: &str) -> Option<Self> {
        let mut out = Self::default();
        let same = |a: &str| a.to_lowercase() == name.to_lowercase();
        /* `heading 1,h1`: the name and what else the style is called. */
        let first = name.split(',').next().unwrap_or(name).trim().to_lowercase();
        let digit = name.parse::<u8>().ok().filter(|n| (1..=9).contains(n));
        let own = |id: &str, name: &str| same(name) || name.to_lowercase() == first || same(id);
        if digit.is_none() {
            let found = doc.styles.values().filter(|s| own(&s.id, &s.name));
            out.paragraph.extend(found.map(|s| s.id.clone()));
        }
        if out.paragraph.is_empty() && digit.is_none() {
            let found = doc.char_styles.values().filter(|s| own(&s.id, &s.name));
            out.character.extend(found.map(|s| s.id.clone()));
        }
        if out.paragraph.is_empty() && out.character.is_empty() {
            let level = digit
                .or_else(|| heading_style_level(name))
                .or_else(|| localized_heading(name))?;
            let id = format!("Heading{level}");
            let known = doc.style_answering_to(&id).map(str::to_owned);
            out.paragraph.push(known.unwrap_or(id));
        }
        /* A few words in a paragraph style are in its character half. */
        let halves = doc.char_styles.values().filter(|s| {
            let link = s.link.as_deref();
            link.is_some_and(|link| out.paragraph.iter().any(|id| id == link))
        });
        out.character.extend(halves.map(|s| s.id.clone()));
        crate::sort::natural(&mut out.paragraph);
        crate::sort::natural(&mut out.character);
        let default = crate::StyleCascade::new(&doc.styles).default_style();
        out.unnamed = default.is_some_and(|s| out.paragraph.contains(&s.id));
        Some(out)
    }

    fn has_paragraph(&self, p: &Paragraph) -> bool {
        match &p.style_id {
            Some(id) => self.paragraph.contains(id),
            None => self.unnamed,
        }
    }

    fn has_character(&self, id: Option<&String>) -> bool {
        id.is_some_and(|id| self.character.contains(id))
    }

    /// Add what `p` at `path` has in these styles to `out`. Text nobody sees,
    /// and a paragraph without any, is not there.
    fn read(
        &self,
        (doc, hidden): (&DocumentTree, &HiddenText<'_>),
        path: &BlockPath,
        p: &Paragraph,
        out: &mut Vec<StyledText>,
    ) {
        let mut parts: Vec<Option<(u32, u32)>> = Vec::new();
        if self.has_paragraph(p) {
            parts.push(None);
        } else if !self.character.is_empty() {
            for span in &p.spans {
                if !self.has_character(span.style.char_style.as_ref()) {
                    continue;
                }
                match parts.last_mut() {
                    Some(Some((_, end))) if *end == span.start => *end = span.end,
                    _ => parts.push(Some((span.start, span.end))),
                }
            }
        }
        if parts.is_empty() {
            return;
        }
        hidden.reading_at(doc, path, |here| {
            let shown = here.visible(p);
            for part in parts {
                let (from, to) = part.unwrap_or((0, p.text.len() as u32));
                let (from, to) = (shown.to_visible(from), shown.to_visible(to));
                let text = entry_text_between(p, (here, &shown), from, to);
                if !text.is_empty() {
                    out.push(StyledText {
                        path: path.clone(),
                        part,
                        text,
                        item: numbered(doc, path, p),
                    });
                }
            }
        });
    }

    /// Those of the blocks `blocks` of the body, in its order.
    fn read_blocks(&self, doc: &DocumentTree, blocks: std::ops::Range<usize>) -> Vec<StyledText> {
        let hidden = doc.hidden_text();
        let mut out = Vec::new();
        for (b, block) in doc.blocks.iter().enumerate() {
            if !blocks.contains(&b) {
                continue;
            }
            let top = BlockPath::top(b as u32);
            match block {
                Block::Paragraph(p) => self.read((doc, &hidden), &top, p, &mut out),
                Block::Table(_) => {
                    for_each_paragraph_nested([block], &mut |inner, p| {
                        let mut path = inner;
                        path.steps[0] = top.steps[0];
                        self.read((doc, &hidden), &path, p, &mut out);
                    });
                }
            }
        }
        out
    }
}

/// The texts of the body in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
struct StyledList {
    style: String,
    ids: StyleIds,
    texts: Vec<StyledText>,
}

/// The texts of the body that the headers and footers ask for, and the
/// headings the pages are counted under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyledTexts {
    /// All the codes there are, and those that have an answer.
    asked: Vec<StyleRef>,
    codes: Vec<Arc<StyleRef>>,
    lists: Vec<StyledList>,
    /// Those headings, by their level.
    chapters: Vec<(u8, StyledList)>,
}

/// The levels of the headings the chapters begin with, in those of `sections`
/// that count their pages in chapters.
fn chapter_levels(sections: &[Section]) -> Vec<u8> {
    let levels = sections
        .iter()
        .filter_map(|s| Some(s.page_num.chapter?.level));
    let mut out: Vec<u8> = levels.filter(|n| (1..=9).contains(n)).collect();
    crate::sort::natural(&mut out);
    out.dedup();
    out
}

/// The `STYLEREF` codes of the headers and footers and of the text boxes in
/// them, each once and in one order.
fn band_codes(doc: &DocumentTree) -> Vec<StyleRef> {
    fn within(blocks: &[Block], out: &mut Vec<StyleRef>) {
        for_each_paragraph_nested(blocks, &mut |_, p| {
            for (_, field) in p.self_updating_fields() {
                if let TypedField::StyleRef { code } = field.typed() {
                    out.push(code);
                }
            }
            for story in p.inline_objects.iter().flat_map(|io| io.stories()) {
                within(&story.body, out);
            }
        });
    }
    let mut out = Vec::new();
    for blocks in doc.headers.values().chain(doc.footers.values()) {
        within(blocks, &mut out);
    }
    crate::sort::natural(&mut out);
    out.dedup();
    out
}

/// Issue #1414 — for how many spellings of a style's name the texts of the
/// document are listed. A list has every paragraph of the style, and `Normal,1`,
/// `Normal,2` ... name the same one: 5,300 fields in a header, 15 KB of a file,
/// took 2 GB. A field behind them keeps the result it has in the file, as one
/// that names an unknown style does. No header names 64 styles.
const MAX_LISTS: usize = 64;

impl StyledTexts {
    /// `None` when no page of `doc`, whose `sections` they are, asks for any.
    pub fn of_pages(doc: &DocumentTree, sections: &[Section]) -> Option<Self> {
        let chapters = chapter_levels(sections).into_iter().filter_map(|level| {
            let style = level.to_string();
            let mut ids = StyleIds::named(doc, &style)?;
            /* A few words in its character half are no heading. */
            ids.character.clear();
            Some((level, StyledList::read(doc, style, ids)))
        });
        let mut out = Self {
            asked: band_codes(doc),
            codes: Vec::new(),
            lists: Vec::new(),
            chapters: chapters.collect(),
        };
        for code in out.asked.clone() {
            /* Where a header is, it is above everything. */
            if code.part == StyledPart::Position {
                continue;
            }
            if out.list(&code).is_none() {
                if out.lists.len() == MAX_LISTS {
                    continue;
                }
                let Some(ids) = StyleIds::named(doc, &code.style) else {
                    continue;
                };
                let list = StyledList::read(doc, code.style.clone(), ids);
                out.lists.push(list);
            }
            out.codes.push(Arc::new(code));
        }
        let any = !out.codes.is_empty() || !out.chapters.is_empty();
        any.then_some(out)
    }

    /// [`Self::of_pages`] of `doc`, which differs from the document these are
    /// of in its blocks and in its headers alone: the first `front` and the
    /// last `back` blocks are the same, and are not read again.
    pub fn of_changed(
        &self,
        doc: &DocumentTree,
        sections: &[Section],
        blocks_then: usize,
        (front, back): (usize, usize),
    ) -> Option<Self> {
        /* The number of a level above may stand anywhere in front. */
        let far = |code: &Arc<StyleRef>| {
            matches!(
                code.part,
                StyledPart::FullNumber | StyledPart::RelativeNumber
            )
        };
        let levels = self.chapters.iter().map(|(level, _)| *level);
        let same = levels.eq(chapter_levels(sections)) && band_codes(doc) == self.asked;
        if !same || self.codes.iter().any(far) {
            return Self::of_pages(doc, sections);
        }
        let now = doc.blocks.len();
        let front = front.min(blocks_then).min(now);
        let back = back.min(blocks_then - front).min(now - front);
        let mut out = self.clone();
        let chapters = out.chapters.iter_mut().map(|(_, list)| list);
        for list in out.lists.iter_mut().chain(chapters) {
            let top = |t: &StyledText| t.path.top_block_index() as usize;
            let behind = list.texts.partition_point(|t| top(t) < blocks_then - back);
            let mut tail = list.texts.split_off(behind);
            list.texts
                .truncate(list.texts.partition_point(|t| top(t) < front));
            list.texts
                .extend(list.ids.read_blocks(doc, front..now - back));
            for text in &mut tail {
                let at = top(text) + now - blocks_then;
                text.move_to(at as u32);
            }
            list.texts.append(&mut tail);
        }
        Some(out)
    }

    fn list(&self, code: &StyleRef) -> Option<&StyledList> {
        self.lists.iter().find(|l| l.style == code.style)
    }

    /// The headings the pages are counted under, by their level, in the order
    /// of the document.
    pub fn chapters(&self) -> impl Iterator<Item = (u8, &[StyledText])> {
        self.chapters
            .iter()
            .map(|(level, list)| (*level, &list.texts[..]))
    }

    pub fn codes(&self) -> &[Arc<StyleRef>] {
        &self.codes
    }

    /// The texts a code finds its own among, in the order of the document.
    pub fn texts(&self, code: &StyleRef) -> &[StyledText] {
        self.list(code).map_or(&[], |l| &l.texts)
    }

    /// What `code` shows of the text `at` of [`Self::texts`], or that there is
    /// none. `above`: the levels above the text's number, asked for by a code
    /// that shows them.
    pub fn value(&self, code: &StyleRef, at: Option<usize>, doc: &DocumentTree) -> Arc<str> {
        let Some(text) = at.and_then(|i| self.texts(code).get(i)) else {
            return NO_TEXT.into();
        };
        let above = matches!(
            code.part,
            StyledPart::FullNumber | StyledPart::RelativeNumber
        );
        let places = above.then(|| Places::of(doc));
        shown_part(code, text, places.as_ref(), &[]).into()
    }
}

impl StyledList {
    fn read(doc: &DocumentTree, style: String, ids: StyleIds) -> Self {
        let texts = ids.read_blocks(doc, 0..doc.blocks.len());
        Self { style, ids, texts }
    }
}

impl StyledText {
    /// The numerals of the number it has.
    pub fn number(&self) -> Option<String> {
        let own = self.item.as_ref()?;
        Some(spelled_number(&[own], &[], true, true))
    }

    fn move_to(&mut self, top: u32) {
        for path in [
            Some(&mut self.path),
            self.item.as_mut().map(|i| &mut i.path),
        ]
        .into_iter()
        .flatten()
        {
            if let Some(crate::PathStep::Block(at)) = path.steps.first_mut() {
                *at = top;
            }
        }
    }
}

/// What `code` shows of `text`: `here` are the numbers its field stands under.
fn shown_part(
    code: &StyleRef,
    text: &StyledText,
    places: Option<&Places>,
    here: &[&Item],
) -> String {
    if !code.is_number() {
        return code.in_letters(&text.text);
    }
    let chain = places.map(|p| p.chain(&text.path));
    let chain = chain.filter(|_| code.part != StyledPart::Number);
    let chain = chain.unwrap_or_else(|| text.item.iter().collect());
    spelled_number(&chain, here, code.part == StyledPart::Number, code.numerals)
}

impl Places {
    /// What the `STYLEREF` field `code` at byte `offset` of the paragraph
    /// `path` of the body shows; `None` when that cannot be told. The text in
    /// front of it that is nearest counts, else the first one behind it.
    pub(crate) fn styled(
        &self,
        doc: &DocumentTree,
        code: &StyleRef,
        (path, offset): (&BlockPath, u32),
        in_text: bool,
    ) -> Option<String> {
        let mut read = self.styles.borrow_mut();
        let texts = read.entry(code.style.clone()).or_insert_with(|| {
            let ids = StyleIds::named(doc, &code.style)?;
            Some(ids.read_blocks(doc, 0..doc.blocks.len()))
        });
        let texts = texts.as_deref()?;
        let in_front = texts.partition_point(|t| {
            let (from, _) = t.part.unwrap_or((0, 0));
            t.path.cmp_doc_order(path).then(from.cmp(&offset)).is_lt()
        });
        /* Not the paragraph the field is in: it would repeat itself. */
        let other = |t: &&StyledText| t.path != *path || !in_text;
        let above = texts[..in_front].iter().rev().find(other);
        let below = || texts[in_front..].iter().find(other);
        let Some(text) = above.or_else(below) else {
            return Some(NO_TEXT.to_owned());
        };
        if code.part == StyledPart::Position {
            let p = doc.paragraph_at_path(path)?;
            let there = doc.paragraph_at_path(&text.path)?;
            let words = crate::references::position_words(p, there);
            return Some(words[usize::from(above.is_none())].to_owned());
        }
        let here = match code.part {
            StyledPart::RelativeNumber => self.chain(path),
            _ => Vec::new(),
        };
        Some(shown_part(code, text, Some(self), &here))
    }
}

impl DocumentTree {
    /// What a new `STYLEREF` field `instruction` at `at` of `story` says; in
    /// a header or a footer, where every page has its own, the first one.
    pub fn inserted_style_ref_value(
        &self,
        story: &StoryRef,
        at: &LogicalPos,
        instruction: &str,
    ) -> Option<String> {
        let asked = StyleRef::of(&FieldInstruction::parse(instruction))?;
        let place = self.place_in_body(story, at);
        let (path, offset) = place.unwrap_or_else(|| (BlockPath::top(0), 0));
        Places::of(self).styled(self, &asked, (&path, offset), story.is_body())
    }
}

#[cfg(test)]
#[path = "style_ref_tests.rs"]
mod tests;
