//! Captions (issue #866) and the `SEQ` fields that number them.
//!
//! A caption is what Word's Insert Caption writes: a paragraph in the
//! `Caption` style with a label, the number — a real `SEQ <label>` field, so
//! Word counts it too — and the text. A label is a sequence: its numbers
//! follow the order of its fields in the body (a text box counts where it is
//! anchored), so a caption put in between renumbers the ones behind it
//! ([`DocumentTree::renumber_sequences`], which every field update runs too).
//!
//! "Figure 2-1" counts in its chapter (issue #1035): the number of the heading
//! above it, a `STYLEREF`, stands in front, and the `SEQ` starts over behind
//! every heading of that level ([`InChapter`]).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::nesting::{MAX_TEXT_BOX_NESTING, for_each_paragraph_nested};
use crate::references::Places;
use crate::style_ref::StyleRef;
use crate::toc::HeadingLevels;
use crate::tracked::{mark_change, stamp_inserted};
use crate::tracked_fields::NewResult;
use crate::{
    Block, BlockList, BlockPath, DateLanguage, DocumentTree, Field, FieldInstruction, InlineKind,
    LogicalPos, PageNumFormat, Paragraph, PathStep, ReviewStamp, RevisionKind, StoryRef,
    TextDirection, block_path_in, mutate_cell_blocks_in_top, mutate_paragraph_in_top,
};

/// What Insert Caption writes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caption {
    /// `Figure`, `شكل`, or a label of the author's own.
    pub label: String,
    /// What follows the number. A space is put in front of a word.
    pub text: String,
    pub format: PageNumFormat,
    /// Above the picture, table or paragraph; else below it.
    pub above: bool,
    /// The number without the label in front of it. It still counts in the
    /// label's sequence.
    pub without_label: bool,
    /// Counted in its chapter: "2-1".
    pub chapter: Option<InChapter>,
}

/// The number of the chapter in front of a number that is counted in it: a
/// caption's (`Figure 2-1`), a page's (`2-14`).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct InChapter {
    /// The heading a chapter begins with: 1 is Heading 1.
    pub level: u8,
    pub separator: ChapterSeparator,
}

impl InChapter {
    /// The code of the chapter's number.
    fn code(level: u8) -> String {
        format!("STYLEREF {} \\s", level.clamp(1, 9))
    }
}

/// What stands between the number of a chapter and one that is counted in it
/// (ECMA-376 §17.18.6).
#[derive(Serialize, Deserialize, Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ChapterSeparator {
    #[default]
    Hyphen,
    Period,
    Colon,
    EmDash,
    EnDash,
}

impl ChapterSeparator {
    pub fn sign(self) -> char {
        match self {
            Self::Hyphen => '-',
            Self::Period => '.',
            Self::Colon => ':',
            Self::EmDash => '\u{2014}',
            Self::EnDash => '\u{2013}',
        }
    }

    /// `w:chapSep`.
    pub fn token(self) -> &'static str {
        match self {
            Self::Hyphen => "hyphen",
            Self::Period => "period",
            Self::Colon => "colon",
            Self::EmDash => "emDash",
            Self::EnDash => "enDash",
        }
    }

    /// A hyphen for a token that is none.
    pub fn from_token(token: &str) -> Self {
        let all = [Self::Period, Self::Colon, Self::EmDash, Self::EnDash];
        let named = all.into_iter().find(|s| s.token() == token.trim());
        named.unwrap_or_default()
    }
}

/// A label the document's captions use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CaptionLabel {
    pub label: String,
    /// The number a caption made above, and one made below, takes.
    pub above: u32,
    pub below: u32,
}

/// The identifier of a label's `SEQ` fields: Word joins the words with `_`.
/// What would end the identifier in a field code goes the same way.
pub(crate) fn sequence_name(label: &str) -> String {
    label
        .trim()
        .chars()
        .map(|c| match c {
            '"' | '\\' | '{' | '}' => '_',
            c if c.is_whitespace() || c.is_control() => '_',
            c => c,
        })
        .collect()
}

enum Step {
    Next,
    /// `\c`: the number before it again.
    Repeat,
    /// `\r n`
    Reset(u32),
}

/// A `SEQ` field that counts.
struct Sequence {
    /// Lower case: `figure` and `Figure` are one sequence.
    name: String,
    step: Step,
    /// `\s n`: starts over behind a heading of this level or above.
    restart: Option<u8>,
    /// `None`: a spelling of the number we do not have.
    look: Option<NumberLook>,
}

impl Sequence {
    /// `None` for another field, and for a `SEQ` that names a bookmark: it
    /// shows that place's number and counts nothing.
    fn of(field: &Field) -> Option<Self> {
        if !field.is_local() || field.keyword() != "SEQ" {
            return None;
        }
        let ins = field.instruction_parsed();
        let [name] = ins.args.as_slice() else {
            return None;
        };
        let number = |switch| {
            ins.switch_arg(switch)
                .and_then(|n| n.trim().parse::<u32>().ok())
        };
        let step = if ins.has_switch("c") {
            Step::Repeat
        } else {
            number("r").map_or(Step::Next, Step::Reset)
        };
        Some(Self {
            name: name.to_lowercase(),
            step,
            restart: number("s").and_then(|n| u8::try_from(n).ok()),
            look: NumberLook::of(&ins),
        })
    }
}

/// How a field wants its number written: what its `\*` and `\#` switches say
/// (a caption's `SEQ`, issue #1123: `PAGE` and `NUMPAGES`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NumberLook {
    /// Nothing: a page number is written as its section does, any other one in
    /// digits.
    Unsaid,
    /// `\* ROMAN`
    Format(PageNumFormat),
    /// `\# "000"`: in digits, at least so many.
    Digits(u8),
}

impl NumberLook {
    /// `None` for a way to write a number that we do not have. The case of a
    /// switch is the letters' (`roman`, `ROMAN`).
    pub(crate) fn of(ins: &FieldInstruction) -> Option<Self> {
        let mut look = Self::Unsaid;
        for switch in &ins.switches {
            let said = |glued: &'_ str| match glued {
                "" => switch.arg.clone(),
                glued => Some(glued.to_string()),
            };
            if let Some(picture) = switch.name.strip_prefix('#') {
                let picture = said(picture)?;
                let zeros = u8::try_from(picture.trim().len()).ok()?;
                if !(1..=20).contains(&zeros) || picture.trim().contains(|c| c != '0') {
                    return None;
                }
                look = Self::Digits(zeros);
                continue;
            }
            let Some(way) = switch.name.strip_prefix('*').and_then(said) else {
                continue;
            };
            let upper = way.starts_with(|c: char| c.is_ascii_uppercase());
            look = match (way.to_ascii_lowercase().as_str(), upper) {
                /* The look of the result's letters, not of its number. */
                ("mergeformat" | "charformat", _) => look,
                ("arabic", _) => Self::Format(PageNumFormat::Decimal),
                ("alphabetic", false) => Self::Format(PageNumFormat::LowerLetter),
                ("alphabetic", true) => Self::Format(PageNumFormat::UpperLetter),
                ("roman", false) => Self::Format(PageNumFormat::LowerRoman),
                ("roman", true) => Self::Format(PageNumFormat::UpperRoman),
                (other, _) => {
                    let known = |(name, _): &&(&str, _)| name.eq_ignore_ascii_case(other);
                    Self::Format(SWITCHES.iter().find(known)?.1)
                }
            };
        }
        Some(look)
    }

    /// `n` written so.
    pub fn write(self, n: u32, language: DateLanguage) -> String {
        match self {
            Self::Unsaid => n.to_string(),
            Self::Format(format) => format.render(n, language),
            Self::Digits(least) => format!("{n:0>width$}", width = usize::from(least)),
        }
    }
}

/// The number formats whose `\*` name does not depend on its case
/// (ECMA-376 §17.16.4.3.1) and that a list spells the same way.
const SWITCHES: [(&str, PageNumFormat); 5] = [
    ("ArabicAlpha", PageNumFormat::ArabicAlpha),
    ("ArabicAbjad", PageNumFormat::ArabicAbjad),
    ("ArabicDash", PageNumFormat::NumberInDash),
    ("Ordinal", PageNumFormat::Ordinal),
    ("Hex", PageNumFormat::Hex),
];

/// The `\*` switch of `format`; a format without one counts in digits.
fn format_switch(format: PageNumFormat) -> &'static str {
    match format {
        PageNumFormat::LowerLetter => "alphabetic",
        PageNumFormat::UpperLetter => "ALPHABETIC",
        PageNumFormat::LowerRoman => "roman",
        PageNumFormat::UpperRoman => "ROMAN",
        other => SWITCHES
            .iter()
            .find(|(_, f)| *f == other)
            .map_or("ARABIC", |(name, _)| name),
    }
}

/// Headings met so far, by level.
type Headings = [u32; 10];

#[derive(Clone, Default)]
struct Counter {
    /// Per sequence: its number, and the headings in front of it when it was
    /// last counted.
    at: HashMap<String, (u32, Headings)>,
    headings: Headings,
}

impl Counter {
    fn heading(&mut self, level: Option<u8>) {
        if let Some(n) = level.and_then(|l| self.headings.get_mut(usize::from(l))) {
            *n += 1;
        }
    }

    /// The number a `SEQ` takes here. One with `\s` starts over when a
    /// heading came since the last one of its sequence, whatever that one
    /// said.
    fn count(&mut self, seq: &Sequence) -> u32 {
        let headings = self.headings;
        let (number, last) = self.at.entry(seq.name.clone()).or_insert((0, headings));
        let passed = seq.restart.map(|level| usize::from(level).min(9));
        if passed.is_some_and(|level| last[..=level] != headings[..=level]) {
            *number = 0;
        }
        *last = headings;
        match seq.step {
            Step::Next => *number = number.saturating_add(1),
            Step::Repeat => {}
            Step::Reset(n) => *number = n,
        }
        *number
    }
}

/// A counted `SEQ` field: where it is, and its number.
struct Counted {
    story: StoryRef,
    path: BlockPath,
    index: usize,
    sequence: Sequence,
    number: u32,
}

/// How far the counting is where a caption beside the block `beside` would
/// stand.
struct Beside<'a> {
    beside: &'a BlockPath,
    above: Option<Counter>,
    below: Option<Counter>,
}

impl Beside<'_> {
    /// The paragraph at `path` of the body comes next.
    fn pass(&mut self, path: &BlockPath, counter: &Counter) {
        if path.cmp_doc_order(self.beside).is_lt() {
            return;
        }
        self.above.get_or_insert_with(|| counter.clone());
        if !path.steps.starts_with(&self.beside.steps) {
            self.below.get_or_insert_with(|| counter.clone());
        }
    }
}

fn count_in(
    story: &StoryRef,
    blocks: Vec<&Block>,
    levels: &HeadingLevels<'_>,
    counter: &mut Counter,
    place: &mut Option<Beside<'_>>,
    out: &mut Vec<Counted>,
) {
    for_each_paragraph_nested(blocks, &mut |path, p| {
        if let Some(place) = place.as_mut().filter(|_| story.is_body()) {
            place.pass(&path, counter);
        }
        counter.heading(levels.level(p));
        if (story.boxes.len() as u32) < MAX_TEXT_BOX_NESTING {
            for io in &p.inline_objects {
                if let InlineKind::TextBox { story: boxed, .. } = &io.kind {
                    let mut inner = story.clone();
                    inner.boxes.push((path.clone(), io.at));
                    let body = boxed.body.iter().collect();
                    count_in(&inner, body, levels, counter, place, out);
                }
            }
        }
        for (index, f) in p.fields.iter().enumerate() {
            let Some(sequence) = Sequence::of(f) else {
                continue;
            };
            out.push(Counted {
                story: story.clone(),
                path: path.clone(),
                index,
                number: counter.count(&sequence),
                sequence,
            });
        }
    });
}

/// The label in front of the `SEQ` field `f`, when it is one: the
/// identifier's own words. The chapter's number is no part of it.
fn label_before(p: &Paragraph, f: &Field) -> String {
    let words = f.instruction_parsed().args.into_iter().next();
    let name = words.unwrap_or_default();
    let chapter = p.fields.iter().find(|c| {
        let between = p.text.get(c.end as usize..f.start as usize);
        c.keyword() == "STYLEREF" && between.is_some_and(|sign| sign.chars().count() <= 1)
    });
    let start = chapter.map_or(f.start, |c| c.start);
    let before = p.text.get(..start as usize).unwrap_or("").trim();
    if sequence_name(before).eq_ignore_ascii_case(&name) {
        before.to_owned()
    } else {
        name.replace('_', " ")
    }
}

/// Whether `p` holds a caption of the sequence `name` (its number is not
/// hidden): what a table of figures lists.
pub(crate) fn caption_field<'p>(p: &'p Paragraph, name: &str) -> Option<&'p Field> {
    p.fields.iter().find(|f| {
        f.start < f.end
            && f.keyword() == "SEQ"
            && f.instruction_parsed()
                .args
                .first()
                .is_some_and(|n| n.to_lowercase() == sequence_name(name).to_lowercase())
    })
}

/// The first number a `SEQ` field shows in `p`, with the label it counts.
pub(crate) fn caption_number(p: &Paragraph) -> Option<(&Field, String)> {
    let mut shown = p.fields.iter().filter(|f| f.start < f.end);
    let f = shown.find(|f| f.keyword() == "SEQ")?;
    Some((f, label_before(p, f)))
}

impl DocumentTree {
    fn counted_sequences(&self) -> Vec<Counted> {
        self.sequences_counted(&mut None).0
    }

    /// Every `SEQ` field with its number, and the counting behind the last.
    fn sequences_counted(&self, place: &mut Option<Beside<'_>>) -> (Vec<Counted>, Counter) {
        let mut out = Vec::new();
        let mut counter = Counter::default();
        count_in(
            &StoryRef::body(),
            self.blocks.iter().collect(),
            &HeadingLevels::of(self),
            &mut counter,
            place,
            &mut out,
        );
        (out, counter)
    }

    /// Every `SEQ` field shows the number it has now, recorded with
    /// `review`; `None` when all do.
    pub fn renumber_sequences(&self, review: Option<ReviewStamp<'_>>) -> Option<Self> {
        let mut numbers: HashMap<StoryRef, HashMap<(BlockPath, usize), String>> = HashMap::new();
        let language = self.text_language();
        for c in self.counted_sequences() {
            if let Some(look) = c.sequence.look {
                numbers
                    .entry(c.story)
                    .or_default()
                    .insert((c.path, c.index), look.write(c.number, language));
            }
        }
        if numbers.is_empty() {
            return None;
        }
        self.with_field_results(NewResult::asked(review), |site| {
            numbers
                .get(site.story)?
                .get(&(site.path.clone(), site.index))
                .cloned()
        })
    }

    /// The number the sequence `name` has from each of its `SEQ` fields on, as
    /// it is spelled there, with the place of the field in the body, in document
    /// order. A field that hides its number counts too.
    pub(crate) fn sequence_numbers(&self, name: &str) -> Vec<(LogicalPos, String)> {
        let (name, language) = (sequence_name(name).to_lowercase(), self.text_language());
        let mut counted = self.counted_sequences();
        counted.retain(|c| c.sequence.name == name);
        let numbered = |c: Counted| {
            let p = self.story_paragraph(&c.story, &c.path)?;
            let f = p.fields.get(c.index)?;
            let number = match c.sequence.look {
                Some(look) => look.write(c.number, language),
                None => p.text.get(f.start as usize..f.end as usize)?.to_owned(),
            };
            let (path, offset) =
                self.place_in_body(&c.story, &LogicalPos::new(c.path, f.start))?;
            Some((LogicalPos::new(path, offset), number))
        };
        let mut out: Vec<_> = counted.into_iter().filter_map(numbered).collect();
        /* What a text box counts comes before the text it is anchored in. */
        crate::sort::by(&mut out, |(a, _), (b, _)| {
            a.path.cmp_doc_order(&b.path).then(a.offset.cmp(&b.offset))
        });
        out
    }

    /// The labels the captions of the body use, in document order, each with
    /// the numbers a caption beside the block `beside` takes: counted in its
    /// chapter, one behind a heading of level `chapter`.
    pub fn caption_labels(&self, beside: &BlockPath, chapter: Option<u8>) -> Vec<CaptionLabel> {
        let mut place = Some(Beside {
            beside,
            above: None,
            below: None,
        });
        let (counted, end) = self.sequences_counted(&mut place);
        let place = place.map(|p| (p.above, p.below)).unwrap_or_default();
        let mut above = place.0.unwrap_or_else(|| end.clone());
        let mut below = place.1.unwrap_or(end);
        let mut out: Vec<(String, CaptionLabel)> = Vec::new();
        for c in counted {
            if out.iter().any(|(name, _)| *name == c.sequence.name) {
                continue;
            }
            let label = self
                .story_paragraph(&c.story, &c.path)
                .and_then(|p| p.fields.get(c.index).map(|f| label_before(&p, f)))
                .unwrap_or_default();
            let next = Sequence {
                name: c.sequence.name,
                step: Step::Next,
                restart: chapter,
                look: None,
            };
            let numbers = CaptionLabel {
                label,
                above: above.count(&next),
                below: below.count(&next),
            };
            out.push((next.name, numbers));
        }
        out.into_iter().map(|(_, l)| l).collect()
    }

    /// The number of the chapter a caption above (or below) the block
    /// `beside` is in, where chapters begin with a heading of `level`: "0"
    /// when that has none. `None`: the document has no such heading.
    pub fn caption_chapter(&self, beside: &BlockPath, above: bool, level: u8) -> Option<String> {
        let mut at = beside.clone();
        if let Some(PathStep::Block(i)) = at.steps.last_mut().filter(|_| !above) {
            *i += 1;
        }
        let code = StyleRef::of(&FieldInstruction::parse(&InChapter::code(level)))?;
        let shown = Places::of(self).styled(self, &code, (&at, 0), false)?;
        (shown != crate::style_ref::NO_TEXT).then_some(shown)
    }

    pub(crate) fn story_paragraph(&self, story: &StoryRef, path: &BlockPath) -> Option<Paragraph> {
        if story.is_body() {
            return self.paragraph_at_path(path).cloned();
        }
        self.story_tree(story)?.paragraph_at_path(path).cloned()
    }

    /// Word's Insert Caption: `caption` as a paragraph of its own above or
    /// below the block `beside` (a picture's paragraph, a table), or as the
    /// paragraph itself when that is empty. Kept on one page with what it
    /// names, right-to-left with `rtl`, recorded with `review`; the captions
    /// behind it are renumbered. Answers the end of the caption's text;
    /// `None` when `beside` is no block, the label says nothing or there is no
    /// chapter to count in.
    pub fn insert_caption(
        &self,
        beside: &BlockPath,
        caption: &Caption,
        rtl: bool,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let name = sequence_name(&caption.label);
        if name.is_empty() {
            return None;
        }
        let (doc, style) = self.with_style_for("Caption");
        let (PathStep::Block(idx), container) = beside.steps.split_last()? else {
            return None;
        };
        let subject = doc.block_at(beside)?;
        let mut line = doc.new_paragraph_in_style(Some(style.clone()));
        if !caption.without_label {
            line.text = format!("{} ", caption.label.trim());
        }
        let mut fields = Vec::new();
        let mut number = |line: &mut Paragraph, shown: &str, instruction: String| {
            let start = line.text.len() as u32;
            line.text.push_str(shown);
            fields.push(Field {
                start,
                end: line.text.len() as u32,
                instruction,
                span: None,
                source: None,
            });
        };
        let mut code = format!("SEQ {name} \\* {}", format_switch(caption.format));
        if let Some(InChapter { level, separator }) = caption.chapter {
            let shown = self.caption_chapter(beside, caption.above, level)?;
            number(&mut line, &shown, InChapter::code(level));
            line.text.push(separator.sign());
            code.push_str(&format!(" \\s {}", level.clamp(1, 9)));
        }
        number(&mut line, "1", code);
        if caption.text.starts_with(char::is_alphanumeric) {
            line.text.push(' ');
        }
        line.text.push_str(caption.text.trim_end());
        line.dirty = true;

        if let Block::Paragraph(p) = subject
            && p.text.is_empty()
        {
            return doc.captioned_in_place(beside, line, fields, style, rtl, review);
        }
        line.fields = fields;
        if rtl {
            make_rtl(&mut line);
        }
        if caption.above {
            keep_with_next(&mut line);
        }
        /* The picture stays with the caption below it. A section that ends
        with the picture's paragraph now ends with the caption's. */
        let mut doc = doc.clone();
        let is_paragraph = matches!(subject, Block::Paragraph(_));
        if !caption.above
            && let Block::Paragraph(p) = subject
        {
            let (holds_picture, ends_section) =
                (!p.inline_objects.is_empty(), p.section_end.is_some());
            if holds_picture && p.props.keep_next != Some(true) {
                let at = LogicalPos::new(beside.clone(), 0);
                doc = doc
                    .paragraph_command(at.clone(), at, review, |d, at, _| {
                        d.with_paragraph(&at.path, keep_with_next)
                    })
                    .unwrap_or(doc);
            }
            if ends_section {
                doc = doc.with_paragraph(beside, |p| line.section_end = p.section_end.take())?;
            }
        }
        let slot = if caption.above { *idx } else { idx + 1 };
        if let Some(stamp) = review {
            if let Block::Paragraph(stamped) =
                stamp_inserted(&Block::Paragraph(line.clone()), stamp.author, stamp.date)
            {
                line = stamped;
            }
            /* The mark that a rejection takes away is the new line's, or the
            one in front of it when nothing it could join follows, or a
            section ends there (issue #1216). */
            let next = doc.block_at(&block_path_in(container, slot));
            let joins = matches!(next, Some(Block::Paragraph(_))) && line.section_end.is_none();
            if caption.above || joins || !is_paragraph {
                let new = mark_change(RevisionKind::Insert, stamp.author, stamp.date);
                line.mark_revisions = vec![new];
            } else {
                doc = doc.with_paragraph(beside, |p| line.take_over_mark(p, stamp))?;
            }
        }
        let caret = LogicalPos::new(block_path_in(container, slot), line.text.len() as u32);
        let mut blocks = doc.blocks.clone();
        if container.is_empty() {
            blocks.insert_block(slot as usize, Block::Paragraph(line));
        } else {
            mutate_cell_blocks_in_top(&mut blocks, container, |cell| {
                cell.insert_block(slot as usize, Block::Paragraph(line));
            })?;
        }
        let mut out = doc.with_blocks(blocks);
        out.remap_block_splice(container, slot, 0, 1);
        Some(out.captions_settled(caret, review))
    }

    /// The empty paragraph at `at` becomes the caption `line`.
    fn captioned_in_place(
        &self,
        at: &BlockPath,
        line: Paragraph,
        fields: Vec<Field>,
        style: String,
        rtl: bool,
        review: Option<ReviewStamp<'_>>,
    ) -> Option<(Self, LogicalPos)> {
        let start = LogicalPos::new(at.clone(), 0);
        let styled = self
            .paragraph_command(start.clone(), start.clone(), review, |d, s, e| {
                let d = d.set_paragraph_style(s, e, Some(style));
                Some(if rtl {
                    d.with_paragraph(at, make_rtl).unwrap_or(d)
                } else {
                    d
                })
            })
            .unwrap_or_else(|| self.clone());
        let filled = match review {
            Some(s) => {
                styled.tracked_insert_text(start, &line.text, s.author.into(), s.date.into())
            }
            None => styled.insert_text(start, &line.text),
        };
        let caret = LogicalPos::new(at.clone(), line.text.len() as u32);
        let out = filled.with_paragraph(at, |p| p.fields.extend(fields))?;
        Some(out.captions_settled(caret, review))
    }

    /// `self` with its captions renumbered; `caret`, the end of one of them,
    /// follows the length of its number.
    fn captions_settled(
        self,
        caret: LogicalPos,
        review: Option<ReviewStamp<'_>>,
    ) -> (Self, LogicalPos) {
        let out = self.renumber_sequences(review).unwrap_or(self);
        let len = out
            .paragraph_at_path(&caret.path)
            .map_or(0, |p| p.text.len() as u32);
        (out, LogicalPos::new(caret.path, len))
    }

    /// `self` with `f` applied to the paragraph at `path`.
    pub(crate) fn with_paragraph(
        &self,
        path: &BlockPath,
        f: impl FnOnce(&mut Paragraph),
    ) -> Option<Self> {
        let mut blocks = self.blocks.clone();
        mutate_paragraph_in_top(&mut blocks, path, f)?;
        Some(self.with_blocks(blocks))
    }

    /// `self` with `f` applied to the paragraphs at `paths`. A table that
    /// holds many of them is copied once.
    pub fn with_paragraphs(
        &self,
        paths: &[BlockPath],
        mut f: impl FnMut(&BlockPath, &mut Paragraph),
    ) -> Option<Self> {
        let mut blocks = self.blocks.clone();
        for path in paths {
            mutate_paragraph_in_top(&mut blocks, path, |p| f(path, p))?;
        }
        Some(self.with_blocks(blocks))
    }
}

fn make_rtl(p: &mut Paragraph) {
    if p.props.direction != Some(TextDirection::Rtl) {
        p.props.direction = Some(TextDirection::Rtl);
        p.direct_overrides.direction = Some(TextDirection::Rtl);
    }
}

fn keep_with_next(p: &mut Paragraph) {
    if p.props.keep_next != Some(true) {
        p.props.keep_next = Some(true);
        p.direct_overrides.keep_next = Some(true);
    }
}

#[cfg(test)]
#[path = "captions_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "caption_chapter_tests.rs"]
mod chapter_tests;
