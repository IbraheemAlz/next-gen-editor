//! Issue #845 — Find: THE text matcher and the search over a document.
//!
//! [`DocumentTree::find_all`] answers every match of a [`FindQuery`] in
//! search order. Nothing else in the engine compares text for a search:
//! the results list, the highlights, "next / previous" and both replace
//! commands ([`crate::replace`]) read the same [`FindResults`].
//!
//! # What a paragraph reads as
//!
//! A match lies inside ONE paragraph, over its text whatever the runs it is
//! cut into. The paragraph is read as its reader sees it:
//!
//! - text in a tracked deletion (or the source of a tracked move) is not
//!   there: it is never found, and a match may span it (`z[c̶]kat` is found
//!   as `zkat`);
//! - hidden text ([`crate::HiddenText`], #857) is not there either. A match
//!   may span it, but a replacement leaves it where it is: nobody can see
//!   what would be lost;
//! - an inline object (a picture, a note mark, a text box's anchor), a page
//!   break, an empty form field and a field whose shown value is not its
//!   stored text (`PAGE`, `NUMPAGES`, a live `DATE`, every field while the
//!   field codes are shown) are WALLS: no match contains one, so a
//!   replacement can never delete one. So are the prompt an empty content
//!   control shows and the boundary of a content control, which takes no
//!   room in the text: a match lies in a control or outside it (issue #862);
//! - a line break is the space between two words (`foo⏎bar` is found as
//!   `foo bar`, the spaces next to the break included), never a space at the
//!   edge of a match, so replacing spaces leaves the breaks alone.
//!
//! # Which characters are the same
//!
//! Both sides are folded the same way ([`Folder`]):
//!
//! - case, unless [`FindQuery::match_case`]: Unicode full folding, so `ß` is
//!   `ss` and `ς` is `σ`;
//! - two spellings of one letter: `é` / `e` + acute, `أ` / `ا` + hamza, a
//!   ligature or an Arabic presentation form and its plain letters. An
//!   accent counts: `cafe` does not find `café`;
//! - every kind of space, curly and straight quotes, the non-breaking hyphen;
//! - characters nobody sees (joiners, direction marks, soft hyphens,
//!   variation selectors) do not count;
//! - Arabic: the kashida never counts. Harakat (and the Hebrew points) count
//!   only with [`FindQuery::match_harakat`]. The alef / hamza forms, ya and
//!   alef maqsura, ta marbuta and ha are different letters unless
//!   [`FindQuery::same_letters`].
//!
//! # Where a match may begin and end
//!
//! At a grapheme cluster, as the caret does: `e` never matches the `e` of a
//! decomposed `é`, a lam never the half of a lam-alef character. A kashida
//! belongs to the letter it stretches, so a match takes the kashidas after
//! its last letter along. [`FindQuery::whole_words`] asks the ONE word model
//! ([`crate::words`]): neither end may lie inside a word.
//!
//! Matches never overlap; the first one from the left wins.

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::HashSet;

use crate::Vector;
use text_pipeline::normalize::{
    canonical_decomposition, combining_class, compatibility_decomposition,
};
use unicode_segmentation::GraphemeCursor;

use crate::fields::{FieldEnv, TypedField};
use crate::nesting::MAX_TEXT_BOX_NESTING;
use crate::stories::{StoryRef, StoryRoot};
use crate::words::{WordClass, word_units};
use crate::{
    Block, BlockPath, DocumentTree, Field, HiddenText, InlineKind, NoteKind, Paragraph, PathStep,
    Table, resolve_cell_layer, visible_pieces,
};

/// What to look for, and how strictly (module docs).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct FindQuery {
    pub text: String,
    /// `Cat` does not find `cat`.
    pub match_case: bool,
    /// Neither end of a match lies inside a word ([`crate::words`]).
    pub whole_words: bool,
    /// Harakat, tanween, shadda, the superscript alef (and the Hebrew
    /// points) count.
    pub match_harakat: bool,
    /// ا أ إ آ ٱ are one letter, so are ي ى, and ة ه, و ؤ, ي ئ.
    pub same_letters: bool,
}

/// What the reader sees where the model holds something else.
#[derive(Clone, Debug, Default)]
pub struct FindView {
    /// The field codes are shown in place of the results.
    pub field_codes: bool,
    /// What live fields show ([`crate::fields::Field::evaluate_in`]).
    pub env: FieldEnv,
}

/// A paragraph holding at least one match.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundParagraph {
    /// Index into [`FindResults::stories`].
    pub story: u32,
    /// Rooted in that story.
    pub path: BlockPath,
}

/// One match: bytes `[start, end)` of a paragraph's text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FoundMatch {
    /// Index into [`FindResults::paragraphs`].
    pub paragraph: u32,
    pub start: u32,
    pub end: u32,
}

/// A place in the document, whatever story it is in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FindPosition {
    pub story: StoryRef,
    pub path: BlockPath,
    pub offset: u32,
}

/// Every match of a query, in search order: the body (table cells row by
/// row, a text box's story at its anchor), then the header parts, the
/// footer parts, the footnotes and the endnotes. A header or footer part
/// shown on many pages is searched once; a part or a note no page shows is
/// not searched.
#[derive(Clone, Debug, Default)]
pub struct FindResults {
    /// The parts searched, in search order.
    pub roots: Vec<StoryRoot>,
    /// The stories holding a match.
    pub stories: Vec<StoryRef>,
    pub paragraphs: Vec<FoundParagraph>,
    pub matches: Vec<FoundMatch>,
}

impl FindResults {
    /// The paragraph match `index` lies in, with its story.
    pub fn place(&self, index: usize) -> Option<(&StoryRef, &BlockPath, FoundMatch)> {
        let m = *self.matches.get(index)?;
        let p = self.paragraphs.get(m.paragraph as usize)?;
        Some((self.stories.get(p.story as usize)?, &p.path, m))
    }

    /// The first match that starts at or after `pos` in search order;
    /// `matches.len()` when none does.
    pub fn first_from(&self, pos: &FindPosition) -> usize {
        let root = self.root_order(&pos.story.root);
        self.matches.partition_point(|m| {
            let p = &self.paragraphs[m.paragraph as usize];
            let story = &self.stories[p.story as usize];
            self.root_order(&story.root)
                .cmp(&root)
                .then_with(|| {
                    cmp_places(
                        (&story.boxes, &p.path, m.start),
                        (&pos.story.boxes, &pos.path, pos.offset),
                    )
                })
                .is_lt()
        })
    }

    /// The match that is exactly `[start, end)` of the paragraph at `path`
    /// of `story`.
    pub fn index_of(
        &self,
        story: &StoryRef,
        path: &BlockPath,
        start: u32,
        end: u32,
    ) -> Option<usize> {
        let i = self.first_from(&FindPosition {
            story: story.clone(),
            path: path.clone(),
            offset: start,
        });
        let (s, p, m) = self.place(i)?;
        (s == story && p == path && m.start == start && m.end == end).then_some(i)
    }

    /// Where `root` comes in the search; past every searched one for a
    /// story no page shows.
    fn root_order(&self, root: &StoryRoot) -> usize {
        self.roots
            .iter()
            .position(|r| r == root)
            .unwrap_or(self.roots.len())
    }
}

/// Order two places of one part: the text boxes entered from the outside
/// in, each at its anchor, then the paragraph and the offset.
fn cmp_places(
    a: (&[(BlockPath, u32)], &BlockPath, u32),
    b: (&[(BlockPath, u32)], &BlockPath, u32),
) -> Ordering {
    let steps = |(boxes, path, at): (&'_ [(BlockPath, u32)], &'_ BlockPath, u32)| {
        let mut v: Vec<(BlockPath, u32)> = boxes.to_vec();
        v.push((path.clone(), at));
        v
    };
    let (a, b) = (steps(a), steps(b));
    a.iter()
        .zip(&b)
        .map(|((pa, oa), (pb, ob))| pa.cmp_doc_order(pb).then(oa.cmp(ob)))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| a.len().cmp(&b.len()))
}

/* ================================================================
The walk
================================================================ */

impl DocumentTree {
    /// Every match of `query` (module docs). Empty for a query with
    /// nothing to look for (no text, or only characters that never count).
    pub fn find_all(&self, query: &FindQuery, view: &FindView) -> FindResults {
        let stories = self.searched_stories();
        let mut results = FindResults {
            roots: stories.iter().map(|(at, _)| at.root.clone()).collect(),
            ..FindResults::default()
        };
        let Some(finder) = Finder::new(self, query, view) else {
            return results;
        };
        let mut search = Search {
            finder,
            results: &mut results,
        };
        for (at, blocks) in &stories {
            search.story(at, &mut blocks.iter().copied());
        }
        results
    }

    /// The stories a page shows, in search order ([`FindResults`]). The text
    /// boxes are left out: each is searched from inside the paragraph it is
    /// anchored in.
    fn searched_stories(&self) -> Vec<(StoryRef, Vec<&Block>)> {
        let parts: HashSet<(bool, &str)> = self
            .painted_hf_parts()
            .into_iter()
            .map(|p| (p.header, p.rid))
            .collect();
        let notes: HashSet<(NoteKind, i32)> = self
            .note_references_under(self.hidden_on_screen())
            .into_iter()
            .filter_map(|r| Some((r.anchor.kind, i32::try_from(r.anchor.id).ok()?)))
            .collect();
        let mut stories = self.stories();
        stories.retain(|(at, _)| {
            at.boxes.is_empty()
                && match &at.root {
                    StoryRoot::Body => true,
                    StoryRoot::Header(rid) => parts.contains(&(true, rid.as_str())),
                    StoryRoot::Footer(rid) => parts.contains(&(false, rid.as_str())),
                    StoryRoot::Note(kind, id) => notes.contains(&(*kind, *id)),
                }
        });
        stories
    }
}

/// The blocks of one story, borrowed.
#[derive(Clone, Copy)]
enum StoryBlocks<'a> {
    Body(&'a Vector<Block>),
    Part(&'a [Block]),
}

impl<'a> StoryBlocks<'a> {
    /// The paragraph at `path`, and the innermost table cell it is in.
    #[allow(clippy::type_complexity)]
    fn paragraph(
        self,
        path: &[PathStep],
    ) -> Option<(&'a Paragraph, Option<(&'a Table, usize, usize)>)> {
        let (PathStep::Block(top), mut rest) = path.split_first()? else {
            return None;
        };
        let top = *top as usize;
        let mut block = match self {
            StoryBlocks::Body(blocks) => blocks.get(top),
            StoryBlocks::Part(blocks) => blocks.get(top),
        }?;
        let mut cell = None;
        while let [PathStep::Cell { row, col }, PathStep::Block(at), inner @ ..] = rest {
            let (table, row, col) = (block.as_table()?, *row as usize, *col as usize);
            cell = Some((table, row, col));
            block = table
                .rows
                .get(row)?
                .cells
                .get(col)?
                .blocks
                .get(*at as usize)?;
            rest = inner;
        }
        let p = block.as_paragraph().filter(|_| rest.is_empty())?;
        Some((p, cell))
    }
}

impl DocumentTree {
    fn blocks_of(&self, at: &StoryRef) -> Option<StoryBlocks<'_>> {
        let root = match &at.root {
            StoryRoot::Body => StoryBlocks::Body(&self.blocks),
            StoryRoot::Header(rid) => StoryBlocks::Part(self.headers.get(rid)?),
            StoryRoot::Footer(rid) => StoryBlocks::Part(self.footers.get(rid)?),
            StoryRoot::Note(kind, id) => StoryBlocks::Part(&self.note_stories(*kind).get(id)?.body),
        };
        at.boxes.iter().try_fold(root, |blocks, (host, at)| {
            let (host, _) = blocks.paragraph(&host.steps)?;
            host.inline_objects.iter().find_map(|io| match &io.kind {
                InlineKind::TextBox { story, .. } if io.at == *at => {
                    Some(StoryBlocks::Part(&story.body))
                }
                _ => None,
            })
        })
    }

    /// The paragraph at `path` of the story `at`, where it is.
    /// [`Self::story_tree`] copies the story to answer that, the whole
    /// document when it is the body: never ask it once per paragraph.
    pub fn paragraph_in(&self, at: &StoryRef, path: &BlockPath) -> Option<&Paragraph> {
        Some(self.blocks_of(at)?.paragraph(&path.steps)?.0)
    }
}

/// Reads single paragraphs of a document as its reader sees them (module
/// docs), each where it is.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    doc: &'a DocumentTree,
    hidden: HiddenText<'a>,
}

impl<'a> Reader<'a> {
    pub fn new(doc: &'a DocumentTree) -> Self {
        Self {
            doc,
            hidden: doc.hidden_on_screen(),
        }
    }

    /// The paragraph at `path` of the story `at`.
    pub fn paragraph(&self, at: &StoryRef, path: &BlockPath) -> Option<SeenParagraph<'a>> {
        let blocks = self.doc.blocks_of(at)?;
        let (p, _) = blocks.paragraph(&path.steps)?;
        let hidden = self.hidden_in(Some(blocks), &path.steps, p);
        Some(SeenParagraph::new(p, hidden))
    }

    /// The hidden bytes of `p`, the paragraph at `path` of a story with
    /// `blocks` (asked for only when a table style hides text).
    fn hidden_in(
        &self,
        blocks: Option<StoryBlocks<'_>>,
        path: &[PathStep],
        p: &Paragraph,
    ) -> Vec<(u32, u32)> {
        let layer = blocks
            .filter(|_| self.hidden.reads_tables())
            .and_then(|b| b.paragraph(path)?.1)
            .and_then(|(table, row, col)| {
                resolve_cell_layer(table, row, col, &self.doc.table_styles)
            });
        self.hidden.in_table_cell(layer.as_ref()).ranges(p)
    }
}

/// One paragraph as the reader of its document sees it.
pub struct SeenParagraph<'a> {
    pub paragraph: &'a Paragraph,
    pub(crate) hidden: Vec<(u32, u32)>,
    /// The hidden and the tracked-deleted bytes: sorted, disjoint.
    gone: Vec<(u32, u32)>,
}

impl<'a> SeenParagraph<'a> {
    fn new(paragraph: &'a Paragraph, hidden: Vec<(u32, u32)>) -> Self {
        let mut gone = removed_ranges(paragraph);
        if !hidden.is_empty() {
            gone.extend(&hidden);
            gone.sort_unstable();
            merge_touching(&mut gone);
        }
        Self {
            paragraph,
            hidden,
            gone,
        }
    }

    /// What is seen of bytes `[start, end)`.
    pub fn text(&self, start: u32, end: u32) -> Cow<'a, str> {
        let text = |(s, e): (u32, u32)| {
            self.paragraph
                .text
                .get(s as usize..e as usize)
                .unwrap_or_default()
        };
        match visible_pieces(&self.gone, start, end).as_slice() {
            [piece] => text(*piece).into(),
            pieces => pieces.iter().map(|p| text(*p)).collect::<String>().into(),
        }
    }

    /// Bytes `[start, end)` with the text around them, on one line: what is
    /// not text (objects, what is not seen, invisible characters) left out,
    /// a break or a tab as a space, `…` where the paragraph goes on.
    pub fn context(&self, start: u32, end: u32) -> FoundContext {
        found_context(self.paragraph, &self.gone, start, end)
    }

    /// Bytes `[start, end)` as a search box takes them: what a match may
    /// contain, on one line, plain spaces only, so searching for it finds
    /// it. `None` when nothing is left, or when it holds something no match
    /// may contain (an object, a page break). `doc`: the paragraph's.
    pub fn seed(
        &self,
        doc: &DocumentTree,
        start: u32,
        end: u32,
        view: &FindView,
    ) -> Option<String> {
        find_seed(&ReadText::of(doc, self, view), start, end)
    }
}

/// A query ready to run over the paragraphs of one document, one at a time:
/// a match never leaves its paragraph, so what a page shows can be searched
/// without the rest of the document.
pub struct Finder<'a> {
    reader: Reader<'a>,
    view: &'a FindView,
    matcher: Matcher,
}

impl<'a> Finder<'a> {
    /// `None` for a query with nothing to look for.
    pub fn new(doc: &'a DocumentTree, query: &FindQuery, view: &'a FindView) -> Option<Self> {
        let matcher = Matcher::new(query)?;
        Some(Self {
            reader: Reader::new(doc),
            view,
            matcher,
        })
    }

    /// The matches in the paragraph at `path` of the story `at`, as byte
    /// ranges of its text, in order.
    pub fn matches_at(&mut self, at: &StoryRef, path: &BlockPath) -> Vec<(u32, u32)> {
        let seen = self.reader.paragraph(at, path);
        seen.map(|p| self.matches_in(&p)).unwrap_or_default()
    }

    fn matches_in(&mut self, p: &SeenParagraph<'_>) -> Vec<(u32, u32)> {
        let read = ReadText::of(self.reader.doc, p, self.view);
        self.matcher.search_paragraph(p.paragraph, &read)
    }
}

struct Search<'a> {
    finder: Finder<'a>,
    results: &'a mut FindResults,
}

impl Search<'_> {
    /// Search the blocks of one story (`dyn`: a text box's story is searched
    /// from inside the walk of its host's).
    fn story(&mut self, story: &StoryRef, blocks: &mut dyn Iterator<Item = &Block>) {
        let mut steps: Vec<PathStep> = Vec::new();
        let mut index = None;
        let reader = self.finder.reader;
        let own = Some(story)
            .filter(|_| reader.hidden.reads_tables())
            .and_then(|at| reader.doc.blocks_of(at));
        crate::visit_rendered_paragraphs(blocks, &mut steps, 0, &mut |path, p| {
            let p = SeenParagraph::new(p, reader.hidden_in(own, path, p));
            self.paragraph(story, &mut index, path, &p);
        });
    }

    /// Search one paragraph and the text boxes anchored in it: a box's
    /// matches come where its anchor stands in the text. A box anchored in
    /// hidden text is not shown.
    fn paragraph(
        &mut self,
        story: &StoryRef,
        index: &mut Option<u32>,
        path: &[PathStep],
        p: &SeenParagraph<'_>,
    ) {
        let found = self.finder.matches_in(p);
        let mut boxes: Vec<(u32, &[Block])> = Vec::new();
        if story.boxes.len() < MAX_TEXT_BOX_NESTING as usize {
            for io in &p.paragraph.inline_objects {
                if let InlineKind::TextBox { story, .. } = &io.kind
                    && !p.hidden.iter().any(|&(s, e)| s <= io.at && io.at < e)
                {
                    boxes.push((io.at, &story.body));
                }
            }
            crate::sort::by_key(&mut boxes, |(at, _)| *at);
        }
        if found.is_empty() && boxes.is_empty() {
            return;
        }
        let path = BlockPath {
            steps: path.to_vec(),
        };
        let mut slot = None;
        let mut rest = found.as_slice();
        for (at, body) in boxes {
            let before = rest.partition_point(|(s, _)| *s < at);
            let (head, tail) = rest.split_at(before);
            self.record(story, index, &path, &mut slot, head);
            rest = tail;
            let mut inner = story.clone();
            inner.boxes.push((path.clone(), at));
            self.story(&inner, &mut body.iter());
        }
        self.record(story, index, &path, &mut slot, rest);
    }

    /// Append `found` (of the paragraph at `path`), minting the story's and
    /// the paragraph's rows with their first match.
    fn record(
        &mut self,
        story: &StoryRef,
        index: &mut Option<u32>,
        path: &BlockPath,
        slot: &mut Option<u32>,
        found: &[(u32, u32)],
    ) {
        if found.is_empty() {
            return;
        }
        let r = &mut *self.results;
        let story = *index.get_or_insert_with(|| {
            r.stories.push(story.clone());
            r.stories.len() as u32 - 1
        });
        let paragraph = *slot.get_or_insert_with(|| {
            r.paragraphs.push(FoundParagraph {
                story,
                path: path.clone(),
            });
            r.paragraphs.len() as u32 - 1
        });
        r.matches
            .extend(found.iter().map(|&(start, end)| FoundMatch {
                paragraph,
                start,
                end,
            }));
    }
}

/* ================================================================
Folding
================================================================ */

const KASHIDA: char = '\u{640}';
const ALEF: char = '\u{627}';
const MADDAH_ABOVE: char = '\u{653}';
const DOT_ABOVE: char = '\u{307}';
/// How far a mark moves back over the marks before it.
const MOST_MARKS: usize = 32;

/// Stand for what no match may contain, and for a line break. Noncharacters:
/// no text door lets one in ([`crate::text_input`]), and one that got in
/// reads as a wall.
const WALL: char = '\u{FFFF}';
const BREAK: char = '\u{FFFE}';
/// A wall without a character of its own: it stands BEFORE the byte it names.
const SEAM: char = '\u{10FFFF}';

/// [`Folder::entry`] answers that are not one folded character.
const DROPPED: u32 = u32::MAX;
/// More than one character, or one that depends on its neighbours.
const SPELLED_OUT: u32 = u32::MAX - 1;
const WALLED: u32 = u32::MAX - 2;
const LINE_BREAK: u32 = u32::MAX - 3;

/// Characters nobody sees: joiners, direction marks and isolates, the soft
/// hyphen, variation selectors.
fn is_invisible(c: char) -> bool {
    matches!(c,
        '\u{AD}'
        | '\u{34F}'
        | '\u{61C}'
        | '\u{180B}'..='\u{180F}'
        | '\u{200B}'..='\u{200F}'
        | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{2064}'
        | '\u{2066}'..='\u{2069}'
        | '\u{FE00}'..='\u{FE0F}'
        | '\u{FEFF}'
        | '\u{E0100}'..='\u{E01EF}')
}

/// Vowel and reading marks over the letters: Arabic harakat, tanween,
/// shadda, sukun, the superscript alef and the Quranic signs; Hebrew points
/// and cantillation. The marks that make another letter (U+0653..U+0655:
/// maddah and hamza) are not among them.
fn is_haraka(c: char) -> bool {
    matches!(c,
        '\u{64B}'..='\u{652}'
        | '\u{656}'..='\u{65F}'
        | '\u{670}'
        | '\u{610}'..='\u{61A}'
        | '\u{6D6}'..='\u{6DC}'
        | '\u{6DF}'..='\u{6E4}'
        | '\u{6E7}'..='\u{6E8}'
        | '\u{6EA}'..='\u{6ED}'
        | '\u{898}'..='\u{89F}'
        | '\u{8CA}'..='\u{8E1}'
        | '\u{8E3}'..='\u{8FF}'
        | '\u{591}'..='\u{5BD}'
        | '\u{5BF}'
        | '\u{5C1}'..='\u{5C2}'
        | '\u{5C4}'..='\u{5C5}'
        | '\u{5C7}')
}

/// Latin, Armenian and Hebrew ligatures and the Arabic presentation forms:
/// characters that are only another way to draw plain letters.
fn is_presentation_form(c: char) -> bool {
    matches!(c,
        '\u{FB00}'..='\u{FB06}'
        | '\u{FB13}'..='\u{FB17}'
        | '\u{FB1D}'..='\u{FB4F}'
        | '\u{FB50}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFC}')
}

/// The spelling rules of one query, as a table filled where text needs it.
struct Folder {
    match_case: bool,
    keep_harakat: bool,
    keep_kashida: bool,
    same_letters: bool,
    /// One page per 256 characters of the basic plane.
    pages: Vec<Option<Box<[u32; 256]>>>,
}

/// One folded character and the byte its source character starts at.
#[derive(Clone, Copy, Debug)]
struct Unit {
    ch: char,
    at: u32,
}

impl Folder {
    fn new(query: &FindQuery, keep_kashida: bool) -> Self {
        Self {
            match_case: query.match_case,
            /* A query of kashidas looks for bare ones: a kashida carrying
            a haraka is not one, and replacing it would delete the mark. */
            keep_harakat: query.match_harakat || keep_kashida,
            keep_kashida,
            same_letters: query.same_letters,
            pages: vec![None; 256],
        }
    }

    /// What `c` folds to: a character, or one of the answers above.
    fn entry(&mut self, c: char) -> u32 {
        let cp = c as u32;
        if cp > 0xFFFF {
            return self.compute(c);
        }
        let page = (cp >> 8) as usize;
        if self.pages[page].is_none() {
            let mut table = Box::new([SPELLED_OUT; 256]);
            for (i, slot) in table.iter_mut().enumerate() {
                if let Some(c) = char::from_u32((page as u32) << 8 | i as u32) {
                    *slot = self.compute(c);
                }
            }
            self.pages[page] = Some(table);
        }
        self.pages[page]
            .as_ref()
            .map_or(SPELLED_OUT, |t| t[(cp & 0xFF) as usize])
    }

    fn compute(&self, c: char) -> u32 {
        match c {
            '\u{FFFC}' | '\u{C}' | '\u{E}' | WALL | BREAK | SEAM => return WALLED,
            '\n' | '\u{B}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => return LINE_BREAK,
            MADDAH_ABOVE | DOT_ABOVE => return SPELLED_OUT,
            _ => {}
        }
        let mut first = None;
        let mut more = false;
        self.spell(c, &mut |f| {
            more |= first.is_some();
            first = first.or(Some(f));
        });
        match first {
            None => DROPPED,
            Some(f) if !more && combining_class(f) == 0 => f as u32,
            Some(_) => SPELLED_OUT,
        }
    }

    /// The folded characters of `c`, before its neighbours have a say.
    fn spell(&self, c: char, out: &mut dyn FnMut(char)) {
        match c {
            '\u{A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}' => out(' '),
            '\u{2018}'..='\u{201B}' => out('\''),
            '\u{201C}'..='\u{201F}' => out('"'),
            '\u{2010}' | '\u{2011}' => out('-'),
            _ if is_presentation_form(c) => {
                /* A stand-alone haraka form is spelled on a space. */
                let marks = ('\u{FE70}'..='\u{FE7F}').contains(&c);
                compatibility_decomposition(c)
                    .filter(|d| !(marks && *d == ' '))
                    .for_each(|d| self.fold_letter(d, out));
            }
            _ => canonical_decomposition(c).for_each(|d| self.fold_letter(d, out)),
        }
    }

    /// One fully decomposed character: dropped, or folded.
    fn fold_letter(&self, d: char, out: &mut dyn FnMut(char)) {
        if is_invisible(d)
            || (d == KASHIDA && !self.keep_kashida)
            || (!self.keep_harakat && is_haraka(d))
        {
            return;
        }
        let d = match d {
            '\u{653}'..='\u{655}' if self.same_letters => return,
            '\u{671}'..='\u{673}' | '\u{675}' if self.same_letters => ALEF,
            '\u{649}' | '\u{6CC}' if self.same_letters => '\u{64A}',
            '\u{629}' if self.same_letters => '\u{647}',
            '\u{6A9}' if self.same_letters => '\u{643}',
            d => d,
        };
        /* The dotless i is a letter of its own, not a capital I's. */
        if self.match_case || d == '\u{131}' {
            out(d);
        } else if d.is_ascii() {
            out(d.to_ascii_lowercase());
        } else {
            /* Full case folding: down, up and down again, so letters
            that only meet in the capitals (`ß` / `SS`, `ς` / `Σ`, `ſ` / `S`)
            meet. */
            d.to_lowercase()
                .flat_map(char::to_uppercase)
                .flat_map(char::to_lowercase)
                .for_each(out);
        }
    }

    /// Append `c` (at byte `at`) to `units`, minding what stands before it:
    /// marks take canonical order, a maddah over anything but an alef is a
    /// reading mark, and the dot of a capital İ is not a letter's accent.
    fn push_spelled(&self, c: char, at: u32, units: &mut Vec<Unit>) {
        self.spell(c, &mut |ch| {
            let last = units.last().map(|u| u.ch);
            if ch == MADDAH_ABOVE && last != Some(ALEF) && !self.keep_harakat {
                return;
            }
            if ch == DOT_ABOVE && last == Some('i') && !self.match_case {
                return;
            }
            let class = combining_class(ch);
            let mut slot = units.len();
            if class != 0 {
                /* Bounded: no letter carries this many marks (UAX #15 asks
                for 30), and a file with 100 000 on one would cost the
                square of that per keystroke. */
                let far = slot.saturating_sub(MOST_MARKS);
                while slot > far && combining_class(units[slot - 1].ch) > class {
                    slot -= 1;
                }
            }
            units.insert(slot, Unit { ch, at });
        });
    }
}

/* ================================================================
Matching
================================================================ */

/// A query ready to run.
struct Matcher {
    folder: Folder,
    needle: Vec<char>,
    /// Knuth-Morris-Pratt: the longest proper border of each prefix.
    borders: Vec<usize>,
    whole_words: bool,
    /// The query has a space between two other characters, so it may match
    /// across a line break.
    crosses_breaks: bool,
    units: Vec<Unit>,
}

/// The folded text of one paragraph with every white-space run holding a
/// line break as ONE space, listed in `joints` (unit indices, ascending).
struct Joined {
    units: Vec<Unit>,
    joints: Vec<usize>,
}

impl Joined {
    fn of(units: &[Unit]) -> Self {
        let mut out = Self {
            units: Vec::with_capacity(units.len()),
            joints: Vec::new(),
        };
        let mut rest = units;
        while let Some(first) = rest.first() {
            let run = rest
                .iter()
                .take_while(|u| matches!(u.ch, ' ' | BREAK))
                .count();
            let (head, tail) = rest.split_at(run.max(1));
            if head.iter().any(|u| u.ch == BREAK) {
                out.joints.push(out.units.len());
                out.units.push(Unit {
                    ch: ' ',
                    at: first.at,
                });
            } else {
                out.units.extend_from_slice(head);
            }
            rest = tail;
        }
        out
    }

    /// `units[i..j]` holds a line break, and neither begins nor ends with
    /// one.
    fn crossed_inside(&self, i: usize, j: usize) -> bool {
        let k = self.joints.partition_point(|&k| k <= i);
        let begins = k > 0 && self.joints[k - 1] == i;
        !begins
            && self.joints.get(k).is_some_and(|&k| k < j)
            && self.joints.binary_search(&(j - 1)).is_err()
    }
}

impl Matcher {
    fn new(query: &FindQuery) -> Option<Self> {
        let bare = || query.text.chars().filter(|c| !is_invisible(*c));
        let kashidas = bare().next().is_some() && bare().all(|c| c == KASHIDA);
        let mut folder = Folder::new(query, kashidas);
        let mut units: Vec<Unit> = Vec::new();
        for c in query.text.chars() {
            match folder.entry(c) {
                DROPPED => {}
                WALLED => return None,
                LINE_BREAK => units.push(Unit { ch: ' ', at: 0 }),
                SPELLED_OUT => folder.push_spelled(c, 0, &mut units),
                f => units.push(Unit {
                    ch: char::from_u32(f)?,
                    at: 0,
                }),
            }
        }
        let needle: Vec<char> = units.iter().map(|u| u.ch).collect();
        if needle.is_empty() {
            return None;
        }
        let mut borders = vec![0usize; needle.len()];
        let mut k = 0;
        for i in 1..needle.len() {
            while k > 0 && needle[k] != needle[i] {
                k = borders[k - 1];
            }
            if needle[k] == needle[i] {
                k += 1;
            }
            borders[i] = k;
        }
        let trimmed = {
            let from = needle.iter().position(|c| *c != ' ');
            let to = needle.iter().rposition(|c| *c != ' ');
            from.zip(to).map_or(&[][..], |(a, b)| &needle[a..=b])
        };
        let crosses_breaks = trimmed.contains(&' ');
        Some(Self {
            folder,
            borders,
            whole_words: query.whole_words,
            crosses_breaks,
            needle,
            units,
        })
    }

    /// The matches in `p`, which reads as `read`: byte ranges of its text,
    /// in order.
    fn search_paragraph(&mut self, p: &Paragraph, read: &ReadText<'_>) -> Vec<(u32, u32)> {
        let mut found = self.search_text(&read.text, &read.walls);
        if !read.pieces.is_empty() {
            for m in &mut found {
                *m = read.to_source(&p.text, *m);
            }
            /* Widening over a letter's deleted mark can only touch a
            neighbour that starts inside the same letter. */
            let mut end = 0;
            found.retain(|m| {
                let ok = m.0 >= end;
                end = end.max(m.1);
                ok
            });
        }
        found
    }

    /// The matches in `text`; no match contains a byte of `walls`.
    fn search_text(&mut self, text: &str, walls: &[(u32, u32)]) -> Vec<(u32, u32)> {
        let mut units = std::mem::take(&mut self.units);
        units.clear();
        let breaks = self.fold_text(text, walls, &mut units);
        let mut words = None;
        let mut found: Vec<(u32, u32)> = Vec::new();
        if breaks && self.crosses_breaks {
            /* Both readings of the text: breaks as walls, and breaks as the
            space between two words. Every candidate of either, the first
            from the left wins. */
            let mut all: Vec<(u32, u32)> = Vec::new();
            self.hits(&units, |m, i, j| {
                all.extend(m.confirm(text, &units, i, j, &mut words));
            });
            let joined = Joined::of(&units);
            self.hits(&joined.units, |m, i, j| {
                if joined.crossed_inside(i, j) {
                    all.extend(m.confirm(text, &joined.units, i, j, &mut words));
                }
            });
            all.sort_unstable();
            for m in all {
                if found.last().is_none_or(|l| m.0 >= l.1) {
                    found.push(m);
                }
            }
        } else {
            self.hits(&units, |m, i, j| {
                if found.last().is_none_or(|l| units[i].at >= l.1)
                    && let Some(range) = m.confirm(text, &units, i, j, &mut words)
                {
                    found.push(range);
                }
            });
        }
        self.units = units;
        found
    }

    /// Fold `text` into `units`, every line break a [`BREAK`]. Returns
    /// whether there was one.
    fn fold_text(&mut self, text: &str, walls: &[(u32, u32)], units: &mut Vec<Unit>) -> bool {
        let mut breaks = false;
        let mut wall = 0;
        for (at, c) in text.char_indices() {
            let at = at as u32;
            while let Some(&(from, to)) = walls.get(wall)
                && from == to
                && at >= from
            {
                wall += 1;
                units.push(Unit { ch: SEAM, at });
            }
            if let Some(&(from, to)) = walls.get(wall)
                && at >= from
            {
                if at + c.len_utf8() as u32 >= to {
                    wall += 1;
                    units.push(Unit { ch: WALL, at });
                }
                continue;
            }
            match self.folder.entry(c) {
                DROPPED => {}
                WALLED => units.push(Unit { ch: WALL, at }),
                LINE_BREAK => {
                    breaks = true;
                    units.push(Unit { ch: BREAK, at });
                }
                SPELLED_OUT => self.folder.push_spelled(c, at, units),
                f => units.push(Unit {
                    ch: char::from_u32(f).unwrap_or(WALL),
                    at,
                }),
            }
        }
        breaks
    }

    /// Call `hit(self, i, j)` for every `units[i..j]` that spells the
    /// needle, overlapping ones included.
    fn hits(&self, units: &[Unit], mut hit: impl FnMut(&Self, usize, usize)) {
        let n = self.needle.len();
        let mut k = 0;
        for (i, u) in units.iter().enumerate() {
            while k > 0 && self.needle[k] != u.ch {
                k = self.borders[k - 1];
            }
            if self.needle[k] == u.ch {
                k += 1;
            }
            if k == n {
                hit(self, i + 1 - n, i + 1);
                k = self.borders[k - 1];
            }
        }
    }

    /// The byte range `units[i..j]` stands for, or `None` when it begins or
    /// ends inside a letter, or inside a word with "whole words only".
    fn confirm(
        &self,
        text: &str,
        units: &[Unit],
        i: usize,
        j: usize,
        words: &mut Option<Vec<(usize, usize)>>,
    ) -> Option<(u32, u32)> {
        let start = self.letter_start(text, units[i].at as usize);
        let end = self.letter_end(text, units[j - 1].at as usize);
        if i > 0 {
            let u = &units[i - 1];
            let at = u.at as usize;
            if at > start || (at == start && u.ch != SEAM) {
                return None;
            }
        }
        if units.get(j).is_some_and(|u| (u.at as usize) < end) {
            return None;
        }
        if self.whole_words {
            let words = words.get_or_insert_with(|| {
                word_units(text)
                    .into_iter()
                    .filter(|u| u.class == WordClass::Text)
                    .map(|u| (u.start, u.end))
                    .collect()
            });
            let inside = |o: usize| {
                let k = words.partition_point(|w| w.1 <= o);
                words.get(k).is_some_and(|w| w.0 < o)
            };
            /* Only marks riding on a leading kashida are skipped here: a
            letter before them keeps the start inside its word. */
            let from = text[..start]
                .trim_end_matches(|c: char| is_invisible(c) || c == KASHIDA || is_haraka(c))
                .len();
            let rest = text[end..].trim_start_matches(is_invisible);
            if inside(from) || inside(text.len() - rest.len()) {
                return None;
            }
        }
        Some((start as u32, end as u32))
    }

    /// Where the letter holding byte `at` begins: its grapheme cluster, and
    /// for a kashida the letter it stretches.
    fn letter_start(&self, text: &str, at: usize) -> usize {
        let mut start = cluster_start(text, at);
        while !self.folder.keep_kashida && text[start..].starts_with(KASHIDA) {
            match text[..start].chars().next_back() {
                Some(c) if c == KASHIDA || c.is_alphabetic() || combining_class(c) != 0 => {
                    start = cluster_start(text, start - c.len_utf8());
                }
                _ => break,
            }
        }
        start
    }

    /// Where the letter holding byte `at` ends: its grapheme cluster and the
    /// kashidas that stretch it.
    fn letter_end(&self, text: &str, at: usize) -> usize {
        let mut end = cluster_end(text, at);
        if !self.folder.keep_kashida
            && text[end..].starts_with(KASHIDA)
            && text[cluster_start(text, at)..].starts_with(char::is_alphabetic)
        {
            while text[end..].starts_with(KASHIDA) {
                end = cluster_end(text, end);
            }
        }
        end
    }
}

/// A character that is a grapheme cluster of its own next to another such
/// character (no extending mark, no prepended or conjoining character): the
/// letters nearly every candidate stands on, answered without the cursor.
fn stands_alone(c: char) -> bool {
    matches!(c,
        ' '..='~'
        | '\u{C0}'..='\u{24F}'
        | '\u{391}'..='\u{482}'
        | '\u{48A}'..='\u{52F}'
        | '\u{5D0}'..='\u{5EA}'
        | '\u{620}'..='\u{64A}'
        | '\u{671}'..='\u{6D3}'
        | '\u{4E00}'..='\u{9FFF}')
}

/// The start of the grapheme cluster holding byte `at` of `text`.
fn cluster_start(text: &str, at: usize) -> usize {
    let alone = |c: Option<char>| c.is_none_or(stands_alone);
    if alone(text[at..].chars().next()) && alone(text[..at].chars().next_back()) {
        return at;
    }
    let mut cursor = GraphemeCursor::new(at, text.len(), true);
    if matches!(cursor.is_boundary(text, 0), Ok(true)) {
        return at;
    }
    cursor.prev_boundary(text, 0).ok().flatten().unwrap_or(0)
}

/// The end of the grapheme cluster holding byte `at` of `text` (a byte a
/// character starts at).
fn cluster_end(text: &str, at: usize) -> usize {
    let mut chars = text[at..].chars();
    let first = chars.next();
    if first.is_some_and(stands_alone) && chars.next().is_none_or(stands_alone) {
        return at + first.map_or(0, char::len_utf8);
    }
    GraphemeCursor::new(at, text.len(), true)
        .next_boundary(text, 0)
        .ok()
        .flatten()
        .unwrap_or(text.len())
}

/* ================================================================
What a paragraph reads as
================================================================ */

/// A paragraph's text as its reader sees it (module docs).
struct ReadText<'a> {
    text: Cow<'a, str>,
    /// The kept stretches of the paragraph's text as `(offset in `text`,
    /// offset in the paragraph, length)`, when some of it was cut out;
    /// empty when `text` is all of it.
    pieces: Vec<(u32, u32, u32)>,
    /// Bytes of `text` no match may contain, sorted and disjoint; an empty
    /// range is a place no match may lie across.
    walls: Vec<(u32, u32)>,
}

impl<'a> ReadText<'a> {
    fn of(doc: &DocumentTree, seen: &SeenParagraph<'a>, view: &FindView) -> Self {
        let (p, gone) = (seen.paragraph, seen.gone.as_slice());
        let local = p.fields.iter().filter(|f| f.is_local());
        let coded = local.filter(|f| view.field_codes || is_blank_form(p, f));
        let live = p.self_updating_fields().map(|(_, f)| f);
        let live = live.filter(|f| shows_another_text(doc, p, f, view));
        let mut walls: Vec<(u32, u32)> = coded
            .chain(live)
            .filter(|f| f.start < f.end)
            .map(|f| (p.snap_offset(f.start), p.snap_offset(f.end)))
            .collect();
        walls.extend(crate::content_control::search_walls(p));
        walls.sort_unstable();
        merge_touching(&mut walls);
        if gone.is_empty() {
            return Self {
                text: Cow::Borrowed(&p.text),
                pieces: Vec::new(),
                walls,
            };
        }
        let mut text = String::with_capacity(p.text.len());
        let mut pieces = Vec::with_capacity(gone.len() + 1);
        let mut from = 0u32;
        for (s, e) in gone
            .iter()
            .copied()
            .chain([(p.text.len() as u32, p.text.len() as u32)])
        {
            if from < s {
                pieces.push((text.len() as u32, from, s - from));
                text.push_str(&p.text[from as usize..s as usize]);
            }
            from = e;
        }
        let read = |o: u32| {
            let k = pieces.partition_point(|&(_, src, _)| src <= o);
            k.checked_sub(1).map_or(0, |k| {
                let (at, src, len) = pieces[k];
                at + (o - src).min(len)
            })
        };
        let walls = walls
            .into_iter()
            .map(|(s, e)| (s == e, read(s), read(e)))
            .filter(|(seam, s, e)| *seam || s < e)
            .map(|(_, s, e)| (s, e))
            .collect();
        Self {
            text: Cow::Owned(text),
            /* All of it deleted: no piece, and no text to match either. */
            pieces,
            walls,
        }
    }

    /// The paragraph bytes `m` (bytes of [`Self::text`]) stands for: from
    /// its first character to its last one, whole letters of the paragraph.
    fn to_source(&self, source: &str, m: (u32, u32)) -> (u32, u32) {
        let at = |o: u32, end: bool| {
            let k = self
                .pieces
                .partition_point(|&(at, _, _)| if end { at < o } else { at <= o });
            k.checked_sub(1).map_or(0, |k| {
                let (at, src, _) = self.pieces[k];
                src + (o - at)
            }) as usize
        };
        let start = cluster_start(source, at(m.0, false));
        let end = at(m.1, true);
        let end = if cluster_start(source, end) == end {
            end
        } else {
            cluster_end(source, cluster_start(source, end))
        };
        (start as u32, end as u32)
    }
}

/// Whether `f`, a field of `p`, is a form field nobody has filled in: its
/// text is blanks.
fn is_blank_form(p: &Paragraph, f: &Field) -> bool {
    let stored = p.text.get(f.start as usize..f.end as usize);
    f.keyword() == "FORMTEXT" && stored.is_some_and(|s| s.chars().all(|c| c == '\u{2002}'))
}

/// Whether the reader sees something else than the stored text of `f`, a live
/// field of `p`: a page number, a clock that moved on.
fn shows_another_text(doc: &DocumentTree, p: &Paragraph, f: &Field, view: &FindView) -> bool {
    let stored = p.text.get(f.start as usize..f.end as usize);
    let differs = |shown: Option<String>| shown.is_some_and(|s| stored != Some(s.as_str()));
    match f.typed() {
        /* The chapter a page is in is a text to look for all the same. */
        TypedField::StyleRef { .. } => false,
        typed if typed.is_of_the_page() => true,
        typed @ (TypedField::Date { .. } | TypedField::Time { .. }) => {
            let language = doc.field_language(p, f);
            differs(typed.evaluate_in(&view.env.with_language(language)))
        }
        typed => differs(typed.evaluate_in(&view.env)),
    }
}

/// The bytes of `p` a tracked deletion (or the source of a tracked move)
/// covers: sorted, disjoint, on character boundaries.
fn removed_ranges(p: &Paragraph) -> Vec<(u32, u32)> {
    let mut out: Vec<(u32, u32)> = p
        .revisions
        .iter()
        .filter(|r| r.kind.removes_on_accept())
        .map(|r| (p.snap_offset(r.start), p.snap_offset(r.end)))
        .filter(|(s, e)| s < e)
        .collect();
    out.sort_unstable();
    merge_touching(&mut out);
    out
}

/// Merge the overlapping or adjacent ranges of a sorted list.
fn merge_touching(ranges: &mut Vec<(u32, u32)>) {
    ranges.dedup_by(|next, kept| {
        let joined = next.0 <= kept.1;
        if joined {
            kept.1 = kept.1.max(next.1);
        }
        joined
    });
}

/* ================================================================
A match as a line of the results list
================================================================ */

/// How much of a paragraph a result shows on either side of its match.
const CONTEXT_BEFORE: usize = 32;
const CONTEXT_AFTER: usize = 64;
const CONTEXT_MATCH: usize = 200;

/// A match with the text around it, as one line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FoundContext {
    pub before: String,
    pub found: String,
    pub after: String,
}

/// [`SeenParagraph::context`].
fn found_context(p: &Paragraph, gone: &[(u32, u32)], start: u32, end: u32) -> FoundContext {
    let shown = |from: usize, to: usize| {
        p.text[from..to].char_indices().filter_map(move |(i, c)| {
            let at = (from + i) as u32;
            let k = gone.partition_point(|&(_, e)| e <= at);
            if gone.get(k).is_some_and(|&(s, _)| s <= at) || c == '\u{FFFC}' || is_invisible(c) {
                None
            } else if c.is_whitespace() || c.is_control() {
                Some(' ')
            } else {
                Some(c)
            }
        })
    };
    let (start, end) = (p.snap_offset(start) as usize, p.snap_offset(end) as usize);
    let end = end.max(start);
    /* Read back from the match, a word at a time where one begins. */
    let mut before: Vec<char> = shown(0, start).rev().take(CONTEXT_BEFORE + 1).collect();
    let cut = before.len() > CONTEXT_BEFORE;
    if cut {
        before.truncate(CONTEXT_BEFORE);
        if let Some(space) = before.iter().rposition(|c| *c == ' ').filter(|s| *s > 0) {
            before.truncate(space);
        }
        before.push('…');
    }
    let head = |from: usize, to: usize, room: usize| {
        let mut chars = shown(from, to);
        let mut s: String = chars.by_ref().take(room).collect();
        if chars.next().is_some() {
            s.push('…');
        }
        s
    };
    FoundContext {
        before: before.into_iter().rev().collect(),
        found: head(start, end, CONTEXT_MATCH),
        after: head(end, p.text.len(), CONTEXT_AFTER),
    }
}

/// [`SeenParagraph::seed`].
fn find_seed(read: &ReadText<'_>, start: u32, end: u32) -> Option<String> {
    let mut out = String::new();
    for (at, c) in read.text.char_indices() {
        let src = read
            .pieces
            .iter()
            .rev()
            .find(|(o, _, _)| *o <= at as u32)
            .map_or(at as u32, |(o, src, _)| src + (at as u32 - o));
        if src < start || src >= end {
            continue;
        }
        let walled = read
            .walls
            .iter()
            .any(|&(s, e)| s <= at as u32 && (at as u32) < e);
        match c {
            '\u{FFFC}' | '\u{C}' | '\u{E}' | WALL | BREAK => return None,
            _ if walled => return None,
            '\n' | '\u{B}' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => {
                out.truncate(out.trim_end_matches(' ').len());
                out.push('\n');
            }
            '\u{A0}' | '\u{202F}' | ' ' if !out.ends_with('\n') => out.push(' '),
            '\u{A0}' | '\u{202F}' | ' ' => {}
            c if is_invisible(c) && c != '\u{200C}' && c != '\u{200D}' => {}
            c => out.push(c),
        }
    }
    let seed = out.replace('\n', " ");
    let seed = seed.trim();
    (!seed.is_empty()).then(|| seed.to_string())
}
