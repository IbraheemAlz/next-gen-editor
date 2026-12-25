//! Issue #360 — tagged PDF (ISO 32000-1 §14.7 logical structure, §14.8
//! tagged PDF): the marked-content recorder the content emitters drive and
//! the structure tree planned from it.
//!
//! **Recording.** With tagging on, every piece of page content is either
//! *real content* inside a `BDC … EMC` sequence carrying an `/MCID`, or an
//! *artifact* inside `/Artifact BMC … EMC` (shading, borders, highlights,
//! underlines, tab leaders, shape outlines, the note separator) or
//! `/Artifact <</Type /Pagination /Subtype /Header|/Footer>> BDC … EMC`
//! (header / footer bands — page numbers included — and table header rows
//! repeated on a continuation page). Each MCID's owner is recorded:
//! a paragraph's content element ([`Owner::Para`]), a list label
//! ([`Owner::Label`]), a hyperlink span ([`Owner::Link`] — the text
//! switches sequences glyph by glyph where a link starts or ends, so the
//! `Link` element holds exactly its own text) or a picture
//! ([`Owner::Figure`]). A paragraph split across pages simply owns
//! sequences on both pages.
//!
//! **The tree** is planned once the contents are final, from the document
//! model's side table (document order) rather than the paint order:
//! `Document` > `P` / `H1`–`H6` / `L` > `LI` > `Lbl` + `LBody` / `Table` >
//! `TR` > `TH` / `TD` (with `/RowSpan`, `/ColSpan`, `/Scope /Column`) /
//! `Figure` (`/Alt`) / `Link` (its text + an `OBJR` per annotation). Notes
//! and text-box stories follow the body (their side-table ids do). Every
//! table cell of the model becomes a `TH` / `TD` (empty when its
//! paragraphs paint nothing) so rows stay regular; a cell holding one
//! plain paragraph carries that paragraph's content directly (no `P`
//! layer), as does a list item's `LBody`.
//!
//! **The text** of a sequence stands in the file as it is painted. Where that
//! is not the order it is read in (a right-to-left line), the element says it
//! as its `/ActualText` ([`crate::reading_order`], issue #1321) and its
//! sequences move into a `Span` below it: MuPDF gives a page's text by the
//! element right above a sequence, and must find the painted order there.
//!
//! **Heading levels** are normalized for PDF/UA (ISO 14289-1 §7.4.2: the
//! first heading is `H1`, a level is never skipped): a heading nested
//! under *n* shallower headings becomes `H(n+1)`, capped at `H6`.

use crate::reading_order::{Painted, Reading, reads_as_space};
use crate::semantic::{AnnotPlan, CellSemantics, Collected, ObjectSemantics, SemCtx};
use crate::text_map::Cluster;
use layout::{ParagraphBox, VisualRun};
use pdf_writer::types::{ArtifactSubtype, ArtifactType, ListNumbering, TableHeaderScope};
use pdf_writer::writers::{StructElement, StructTreeRoot};
use pdf_writer::{Content, Name, Pdf, Ref, TextStr};
use std::collections::{BTreeMap, HashMap};
use text_pipeline::ShapingDirection;

/// The longest string PDF/A-2 allows, in the two bytes of a text string's
/// unit, without its byte-order mark (ISO 19005-2 §6.1.13).
const MAX_TEXT_UNITS: usize = (32_767 - 2) / 2;

/// Who owns a marked-content sequence.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub(crate) enum Owner {
    /// A paragraph's content element (`P`, `Hn`, or a list item's
    /// `LBody`).
    Para(u32),
    /// A list item's label (`Lbl`).
    Label(u32),
    /// Hyperlink `n` of a paragraph (`Link`; `Span` when no annotation
    /// was planned for it — a dangling bookmark, a refused URI, PDF/X-3).
    Link(u32, u32),
    /// The `n`-th figure of the export.
    Figure(u32),
    /// Issue #1189 — the word at a byte of a paragraph that has a small text
    /// over it (`RB` in a `Ruby`), and that small text (`RT` beside it).
    Word(u32, u32),
    SmallText(u32, u32),
}

/// One recorded child of an owner, in paint order. `byte` is the child's
/// position in the paragraph's source text (a sequence's smallest glyph
/// byte, a hyperlink's start, a picture's sentinel): the structure tree
/// orders a paragraph's children by it, so reading order is logical even
/// where the paint order is not (an inline picture paints before the
/// text it sits in; an RTL line paints its logical end first).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Kid {
    Mcr { page: usize, mcid: i32, byte: u32 },
    Child { owner: Owner, byte: u32 },
}

impl Kid {
    fn byte(&self) -> u32 {
        match *self {
            Kid::Mcr { byte, .. } | Kid::Child { byte, .. } => byte,
        }
    }
}

/// A recorded figure: its alternate description (its parent paragraph
/// already lists it as a [`Kid::Child`]), and whether it is a picture or a
/// formula.
#[derive(Debug, Clone)]
struct FigureMeta {
    alt: String,
    role: Role,
}

/// What an artifact sequence marks.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ArtifactKind {
    /// Shading, borders, highlights, decorations, leaders, outlines.
    Decoration,
    /// A header band.
    Header,
    /// A footer band.
    Footer,
    /// Pagination without a subtype (a repeated table header row).
    Pagination,
    /// A layout artifact (the note separator rule).
    Layout,
}

/// How a picture was marked ([`SemCtx::figure_begin`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum FigureMark {
    /// Untagged export, or inside an artifact: nothing written.
    None,
    /// Decorative: an artifact.
    Artifact,
    /// A `Figure` sequence.
    Figure,
}

/// One marked-content sequence.
struct Sequence {
    owner: Owner,
    /// It is the number of a heading, in front of the heading's own text.
    label: bool,
    reading: Reading,
}

/// The marked-content record of one content-building round.
#[derive(Default)]
pub(crate) struct TagState {
    /// Per page, its sequences by MCID.
    mcids: Vec<Vec<Sequence>>,
    kids: HashMap<Owner, Vec<Kid>>,
    figures: Vec<FigureMeta>,
    /// Issue #711 — relationship ids of the figures whose `/Alt` had to be
    /// the generic "Image" (no alternate text in the document), in paint
    /// order, each once.
    alt_missing: Vec<String>,
    artifact_depth: u32,
    open: Option<Owner>,
    /// How many links and formulas the paragraph has in front of the open
    /// sequence.
    before: usize,
    text_para: Option<u32>,
    /// Where the formulas of [`Self::text_para`] stand, in the order of its text.
    formulas: Vec<u32>,
    /// Where its lines end that a break ends: no glyph stands for one.
    breaks: Vec<u32>,
    /// What the open sequence says so far.
    painted: Painted,
    /// Issue #1189 — the paragraph whose text goes on behind the word with a
    /// small text that is being shown: no glyph switches its sequence.
    text_behind_word: Option<u32>,
}

impl TagState {
    /// Issue #711 — see the field.
    pub(crate) fn alt_missing(&self) -> &[String] {
        &self.alt_missing
    }

    /// Whether `owner`, or anything in it (a link, a picture, a formula), has
    /// content on a page before `page`.
    fn content_before(&self, owner: Owner, page: usize) -> bool {
        self.kids.get(&owner).is_some_and(|kids| {
            kids.iter().any(|k| match *k {
                Kid::Mcr { page: on, .. } => on < page,
                Kid::Child { owner, .. } => self.content_before(owner, page),
            })
        })
    }

    /// `child`, which starts at `byte`, is in `parent`: once.
    fn adopt(&mut self, parent: Owner, child: Owner, byte: u32) {
        let kids = self.kids.entry(parent).or_default();
        let there = |k: &Kid| matches!(*k, Kid::Child { owner, .. } if owner == child);
        if !kids.iter().any(there) {
            kids.push(Kid::Child { owner: child, byte });
        }
    }

    fn figure_role(&self, n: u32) -> Role {
        self.figures
            .get(n as usize)
            .map_or(Role::Figure, |f| f.role)
    }
}

/// Structure types this exporter writes (all standard PDF 1.7 types, so
/// no role map is needed).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Role {
    Document,
    P,
    H(u8),
    L,
    LI,
    Lbl,
    LBody,
    Table,
    TR,
    TH,
    TD,
    Figure,
    Formula,
    Link,
    Span,
    Ruby,
    RB,
    RT,
}

impl Role {
    fn name(self) -> &'static [u8] {
        match self {
            Role::Document => b"Document",
            Role::P => b"P",
            Role::H(1) => b"H1",
            Role::H(2) => b"H2",
            Role::H(3) => b"H3",
            Role::H(4) => b"H4",
            Role::H(5) => b"H5",
            Role::H(_) => b"H6",
            Role::L => b"L",
            Role::LI => b"LI",
            Role::Lbl => b"Lbl",
            Role::LBody => b"LBody",
            Role::Table => b"Table",
            Role::TR => b"TR",
            Role::TH => b"TH",
            Role::TD => b"TD",
            Role::Figure => b"Figure",
            Role::Formula => b"Formula",
            Role::Link => b"Link",
            Role::Span => b"Span",
            Role::Ruby => b"Ruby",
            Role::RB => b"RB",
            Role::RT => b"RT",
        }
    }
}

/// Every heading paragraph's normalized structure level (see the module
/// docs). Headings with an empty title paint nothing and are skipped, so
/// they cannot open a level nobody sees.
pub(crate) fn heading_roles(sem: &crate::PdfSemantics) -> HashMap<u32, u8> {
    let mut out = HashMap::new();
    let mut open: Vec<u8> = Vec::new();
    for (i, p) in sem.paragraphs.iter().enumerate() {
        let Some(level) = p.heading else { continue };
        if p.title.trim().is_empty() {
            continue;
        }
        while open.last().is_some_and(|&top| top >= level) {
            open.pop();
        }
        out.insert(i as u32, (open.len() as u8 + 1).min(6));
        open.push(level);
    }
    out
}

/// `/ListNumbering` from a resolved marker's text.
fn list_numbering(marker: &str) -> ListNumbering {
    let core: String = marker
        .trim()
        .trim_matches(|c: char| matches!(c, '.' | ')' | '(' | ']' | '[' | ':' | '-'))
        .to_string();
    let Some(last) = core.chars().last() else {
        return ListNumbering::None;
    };
    let roman = |s: &str, set: &str| !s.is_empty() && s.chars().all(|c| set.contains(c));
    if last.is_ascii_digit() || last.is_numeric() {
        ListNumbering::Decimal
    } else if roman(&core, "ivxlcdm") {
        ListNumbering::LowerRoman
    } else if roman(&core, "IVXLCDM") {
        ListNumbering::UpperRoman
    } else if core.chars().all(|c| c.is_ascii_lowercase()) {
        ListNumbering::LowerAlpha
    } else if core.chars().all(|c| c.is_ascii_uppercase()) {
        ListNumbering::UpperAlpha
    } else if matches!(last, '○' | 'o' | '◦') {
        ListNumbering::Circle
    } else if matches!(last, '■' | '▪' | '§' | '\u{F0A7}') {
        ListNumbering::Square
    } else {
        ListNumbering::Disc
    }
}

/* ================================================================
The recorder — called by the content emitters.
================================================================ */

impl SemCtx<'_> {
    /// `true` when content written now is real content to tag.
    pub(crate) fn tagging(&self) -> bool {
        self.tagged && self.st.borrow().tag.artifact_depth == 0
    }

    /// Open an artifact sequence (no-op when untagged; nested artifacts
    /// write nothing — the outermost one already covers them).
    pub(crate) fn begin_artifact(&self, c: &mut Content, kind: ArtifactKind) {
        if !self.tagged {
            return;
        }
        let mut st = self.st.borrow_mut();
        st.tag.artifact_depth += 1;
        if st.tag.artifact_depth > 1 {
            return;
        }
        let (ty, sub) = match kind {
            ArtifactKind::Decoration => {
                c.begin_marked_content(Name(b"Artifact"));
                return;
            }
            ArtifactKind::Header => (ArtifactType::Pagination, Some(ArtifactSubtype::Header)),
            ArtifactKind::Footer => (ArtifactType::Pagination, Some(ArtifactSubtype::Footer)),
            ArtifactKind::Pagination => (ArtifactType::Pagination, None),
            ArtifactKind::Layout => (ArtifactType::Layout, None),
        };
        let mut mc = c.begin_marked_content_with_properties(Name(b"Artifact"));
        let mut art = mc.properties().artifact();
        art.kind(ty);
        if let Some(sub) = sub {
            art.subtype(sub);
        }
    }

    /// Close the artifact sequence [`Self::begin_artifact`] opened.
    pub(crate) fn end_artifact(&self, c: &mut Content) {
        if !self.tagged {
            return;
        }
        let mut st = self.st.borrow_mut();
        st.tag.artifact_depth -= 1;
        if st.tag.artifact_depth == 0 {
            c.end_marked_content();
        }
    }

    /// The structure type of paragraph `id`'s content element.
    fn para_role(&self, id: u32) -> Role {
        if let Some(&n) = self.heading_roles.get(&id) {
            Role::H(n)
        } else if self.sem.paragraph(id).is_some_and(|m| m.list.is_some()) {
            Role::LBody
        } else {
            Role::P
        }
    }

    fn owner_role(&self, owner: Owner) -> Role {
        match owner {
            Owner::Para(id) => self.para_role(id),
            Owner::Label(_) => Role::Lbl,
            Owner::Link(..) => Role::Link,
            Owner::Figure(n) => self.st.borrow().tag.figure_role(n),
            Owner::Word(..) => Role::RB,
            Owner::SmallText(..) => Role::RT,
        }
    }

    /// Begin a tagged sequence owned by `owner` on the current page;
    /// `byte` is its initial source position ([`Kid`]).
    fn open_mc(&self, c: &mut Content, owner: Owner, byte: u32) {
        let role = self.owner_role(owner);
        let mut st = self.st.borrow_mut();
        let page = st.page;
        let tag = &mut st.tag;
        if tag.mcids.len() <= page {
            tag.mcids.resize_with(page + 1, Vec::new);
        }
        let mcid = tag.mcids[page].len() as i32;
        tag.mcids[page].push(Sequence {
            owner,
            label: false,
            reading: Reading::default(),
        });
        tag.kids
            .entry(owner)
            .or_default()
            .push(Kid::Mcr { page, mcid, byte });
        tag.open = Some(owner);
        c.begin_marked_content_with_properties(Name(role.name()))
            .properties()
            .identify(mcid);
    }

    /// End the open tagged sequence, if any.
    fn close_mc(&self, c: &mut Content) {
        let mut st = self.st.borrow_mut();
        let page = st.page;
        let tag = &mut st.tag;
        if tag.open.take().is_none() {
            return;
        }
        c.end_marked_content();
        /* The page's newest one. */
        if let Some(sequence) = tag.mcids.get_mut(page).and_then(|all| all.last_mut()) {
            sequence.reading = tag.painted.take();
        }
    }

    /// Issue #1321 — `cluster` of `run` has been written, in `codes` codes
    /// (none: a tab with a leader, a break): the sequence that is open says its
    /// text.
    pub(crate) fn cluster_done(&self, run: &VisualRun, cluster: &Cluster<'_>, codes: usize) {
        if !self.tagged {
            return;
        }
        let Some(text) = cluster.source_text() else {
            return;
        };
        let tag = &mut self.st.borrow_mut().tag;
        if tag.open.is_some() || tag.text_para.is_some() {
            let at = run.source_range.start + run.glyphs[cluster.glyphs.start].cluster;
            let split = codes > 1 && run.direction == ShapingDirection::Rtl;
            tag.painted.add([at, cluster.at], text, split);
            /* A small text over a word (#1189) counts its bytes for itself. */
            let own = matches!(tag.open, Some(Owner::SmallText(..)));
            let ends = |at| tag.breaks.binary_search(&at).is_ok();
            if cluster.last && !own && ends(run.source_range.end) {
                tag.painted.add([at, cluster.at], " ", false);
            }
        }
    }

    /// A list marker (or a numbered heading's number) is about to show
    /// for paragraph `id`. `true` when a sequence was opened (close it
    /// with [`Self::label_end`]).
    pub(crate) fn label_begin(&self, c: &mut Content, id: u32) -> bool {
        if !self.tagging() {
            return false;
        }
        let owner = if self.para_role(id) == Role::LBody {
            Owner::Label(id)
        } else {
            Owner::Para(id)
        };
        /* A label precedes the paragraph's text. */
        self.open_mc(c, owner, 0);
        let mut st = self.st.borrow_mut();
        let page = st.page;
        if let Some(sequence) = st.tag.mcids[page].last_mut() {
            sequence.label = true;
        }
        true
    }

    /// Close the label sequence.
    pub(crate) fn label_end(&self, c: &mut Content) {
        self.close_mc(c);
    }

    /// The line glyphs of `para`, whose source is `text`, are about to show
    /// (inside its text object): [`Self::glyph`] opens sequences lazily from
    /// here on.
    pub(crate) fn text_begin(&self, para: &ParagraphBox, text: &str) {
        if !self.tagging() {
            return;
        }
        let runs = para.lines.iter().flat_map(|l| &l.runs);
        let formulas = runs.filter(|r| r.math.is_some());
        let breaks = para.lines.windows(2).filter_map(|two| {
            let end = two[0].runs.iter().map(|r| r.source_range.end).max()?;
            let between = text.get(end as usize..two[1].source_start as usize)?;
            between.contains(reads_as_space).then_some(end)
        });
        let tag = &mut self.st.borrow_mut().tag;
        tag.text_para = Some(para.source_paragraph_id);
        tag.formulas.clear();
        tag.formulas.extend(formulas.map(|r| r.source_range.start));
        engine::sort::natural(&mut tag.formulas);
        tag.breaks.clear();
        tag.breaks.extend(breaks);
    }

    /// A glyph whose source byte is `byte` is about to show: switch to the
    /// sequence of the hyperlink containing it (or of the paragraph). Issue
    /// #797: the text in front of a link (or a formula) and the text behind it
    /// are two sequences also where nothing stands between them on the page. A
    /// line written from right to left paints its beginning last, and the next
    /// line goes on from there.
    pub(crate) fn glyph(&self, c: &mut Content, byte: u32) {
        let Some((id, owner, link, before)) = self.place_of(byte) else {
            return;
        };
        if !self.is_open(owner, before) {
            self.close_mc(c);
            if let Some(start) = link {
                self.st
                    .borrow_mut()
                    .tag
                    .adopt(Owner::Para(id), owner, start);
            }
            self.open_mc(c, owner, byte);
            self.st.borrow_mut().tag.before = before;
        }
        /* The open sequence is its owner's newest kid. */
        let mut st = self.st.borrow_mut();
        if let Some(Kid::Mcr { byte: b, .. }) =
            st.tag.kids.get_mut(&owner).and_then(|k| k.last_mut())
        {
            *b = (*b).min(byte);
        }
    }

    /// `true` where the letter at `byte` begins no new sequence.
    pub(crate) fn goes_on(&self, byte: u32) -> bool {
        let place = self.place_of(byte);
        place.is_none_or(|(_, owner, _, before)| self.is_open(owner, before))
    }

    fn is_open(&self, owner: Owner, before: usize) -> bool {
        let tag = &self.st.borrow().tag;
        tag.open == Some(owner) && tag.before == before
    }

    /// The paragraph whose text is written, whom its letter at `byte` belongs to,
    /// where the link it is in begins, and how many formulas and links stand in
    /// front of it. `None` outside a paragraph's text.
    fn place_of(&self, byte: u32) -> Option<(u32, Owner, Option<u32>, usize)> {
        let (id, formulas) = {
            let st = self.st.borrow();
            let formulas = st.tag.formulas.partition_point(|&at| at <= byte);
            (st.tag.text_para?, formulas)
        };
        let (owner, link) = self.text_owner(id, byte);
        let before = match (link, self.sem.paragraph(id)) {
            (None, Some(p)) => formulas + p.links.partition_point(|l| l.start <= byte),
            (None, None) => formulas,
            _ => 0,
        };
        Some((id, owner, link, before))
    }

    /// What the text at `byte` of paragraph `id` belongs to: the hyperlink it
    /// is in, with that one's first byte, or the paragraph.
    fn text_owner(&self, id: u32, byte: u32) -> (Owner, Option<u32>) {
        let link = self.link_at(id, byte).and_then(|i| {
            let start = self.sem.paragraph(id)?.links.get(i)?.start;
            Some((Owner::Link(id, i as u32), start))
        });
        match link {
            Some((owner, start)) => (owner, Some(start)),
            None => (Owner::Para(id), None),
        }
    }

    /// Issue #1189 — letters of the word at byte `start`, which has a small
    /// text over it, are about to show, inside the paragraph's text object.
    /// The word is shown to its end, and its small text next
    /// ([`Self::guide_begin`]).
    pub(crate) fn word_begin(&self, c: &mut Content, start: u32) {
        if !self.tagging() {
            return;
        }
        let (id, open) = {
            let tag = &self.st.borrow().tag;
            let Some(id) = tag.text_para.or(tag.text_behind_word) else {
                return;
            };
            (id, tag.open)
        };
        let owner = Owner::Word(id, start);
        if open == Some(owner) {
            return;
        }
        self.close_mc(c);
        let (around, link) = self.text_owner(id, start);
        {
            let tag = &mut self.st.borrow_mut().tag;
            if let Some(start) = link {
                tag.adopt(Owner::Para(id), around, start);
            }
            tag.adopt(around, owner, start);
            (tag.text_para, tag.text_behind_word) = (None, Some(id));
        }
        self.open_mc(c, owner, start);
    }

    /// The word of [`Self::word_begin`] is shown; its small text is about to.
    pub(crate) fn guide_begin(&self, c: &mut Content, start: u32) {
        let Some(id) = self.st.borrow().tag.text_behind_word else {
            return;
        };
        self.close_mc(c);
        self.open_mc(c, Owner::SmallText(id, start), start);
    }

    /// The word is shown, and its small text: the paragraph's text goes on.
    pub(crate) fn word_end(&self, c: &mut Content) {
        let behind = self.st.borrow_mut().tag.text_behind_word.take();
        if behind.is_some() {
            self.close_mc(c);
            self.st.borrow_mut().tag.text_para = behind;
        }
    }

    /// The paragraph's line glyphs are done: close the open sequence
    /// (before the text object's `ET`).
    pub(crate) fn text_end(&self, c: &mut Content) {
        if !self.tagged {
            return;
        }
        self.close_mc(c);
        let tag = &mut self.st.borrow_mut().tag;
        tag.text_para = None;
        /* What was written while no sequence was open. */
        tag.painted.take();
    }

    /// A picture is about to paint. `parent` is the paragraph it belongs
    /// to (inline, or a float's anchor), `at` its sentinel's byte in that
    /// paragraph and `meta` its side-table entry.
    pub(crate) fn figure_begin(
        &self,
        c: &mut Content,
        rel_id: &str,
        parent: Option<u32>,
        at: u32,
        meta: Option<&ObjectSemantics>,
    ) -> FigureMark {
        if !self.tagging() {
            return FigureMark::None;
        }
        if meta.is_some_and(|m| m.decorative) {
            self.begin_artifact(c, ArtifactKind::Decoration);
            return FigureMark::Artifact;
        }
        let authored = meta
            .and_then(|m| m.alt.as_deref())
            .map(str::trim)
            .filter(|a| !a.is_empty());
        /* PDF/UA-1 §7.3 requires an `/Alt` on every figure; without the
        author's one the generic word keeps the file conformant, and the
        export report says so (issue #711). */
        let alt = authored.unwrap_or("Image").to_string();
        let owner = {
            let mut st = self.st.borrow_mut();
            if authored.is_none() && !st.tag.alt_missing.iter().any(|r| r == rel_id) {
                st.tag.alt_missing.push(rel_id.to_string());
            }
            let n = st.tag.figures.len() as u32;
            st.tag.figures.push(FigureMeta {
                alt,
                role: Role::Figure,
            });
            let owner = Owner::Figure(n);
            if let Some(pid) = parent {
                st.tag
                    .kids
                    .entry(Owner::Para(pid))
                    .or_default()
                    .push(Kid::Child { owner, byte: at });
            }
            owner
        };
        self.open_mc(c, owner, at);
        FigureMark::Figure
    }

    /// Issue #858 — the glyphs of a formula of paragraph `para`, which
    /// reads as `text`, are about to show at source byte `at` (inside the
    /// paragraph's text object). `true` when a sequence was opened (close it
    /// with [`Self::formula_end`]).
    pub(crate) fn formula_begin(&self, c: &mut Content, para: u32, at: u32, text: &str) -> bool {
        if !self.tagging() {
            return false;
        }
        self.close_mc(c);
        let owner = {
            let tag = &mut self.st.borrow_mut().tag;
            let owner = Owner::Figure(tag.figures.len() as u32);
            tag.figures.push(FigureMeta {
                alt: text.to_string(),
                role: Role::Formula,
            });
            tag.kids
                .entry(Owner::Para(para))
                .or_default()
                .push(Kid::Child { owner, byte: at });
            owner
        };
        self.open_mc(c, owner, at);
        true
    }

    /// Close the formula's sequence.
    pub(crate) fn formula_end(&self, c: &mut Content) {
        self.close_mc(c);
    }

    /// Close what [`Self::figure_begin`] opened.
    pub(crate) fn figure_end(&self, c: &mut Content, mark: FigureMark) {
        match mark {
            FigureMark::None => {}
            FigureMark::Artifact => self.end_artifact(c),
            FigureMark::Figure => self.close_mc(c),
        }
    }

    /// `true` when paragraph `id` already got tagged content on an
    /// earlier page — a table header row repeated on a continuation page
    /// is then an artifact, not a second copy of its text.
    pub(crate) fn already_tagged_before(&self, id: u32) -> bool {
        if !self.tagging() {
            return false;
        }
        let st = self.st.borrow();
        let before = |owner| st.tag.content_before(owner, st.page);
        before(Owner::Para(id)) || before(Owner::Label(id))
    }
}

/* ================================================================
The structure tree.
================================================================ */

#[derive(Debug, Clone, Copy)]
enum NKid {
    Mcr { page: usize, mcid: i32 },
    Objr { page: usize, annot: Ref },
    Node(usize),
}

#[derive(Debug, Clone, Copy)]
enum Attr {
    None,
    List(ListNumbering),
    Cell {
        header: bool,
        row_span: u32,
        col_span: u32,
    },
}

#[derive(Debug)]
struct Node {
    role: Role,
    parent: usize,
    kids: Vec<NKid>,
    alt: Option<String>,
    /// Its text in the order it is read, and the page it stands on.
    text: Option<(String, usize)>,
    lang: Option<String>,
    attr: Attr,
}

/// An allocated, not yet written, structure tree.
pub(crate) struct StructPlan {
    pub root: Ref,
    refs: Vec<Ref>,
    nodes: Vec<Node>,
    /// Per page, the node owning each MCID.
    page_mcids: Vec<Vec<usize>>,
    /// `(parent-tree key, node)` per annotation, in [`AnnotPlan`] order.
    annot_nodes: Vec<Option<(i32, usize)>>,
    next_key: i32,
}

impl StructPlan {
    /// The `/StructParents` key of page `index` (`None`: no tagged
    /// content on it).
    pub fn page_key(&self, index: usize) -> Option<i32> {
        self.page_mcids
            .get(index)
            .is_some_and(|m| !m.is_empty())
            .then_some(index as i32)
    }

    /// The `/StructParent` key of annotation `index`.
    pub fn annot_key(&self, index: usize) -> Option<i32> {
        self.annot_nodes
            .get(index)
            .copied()
            .flatten()
            .map(|(k, _)| k)
    }
}

struct Builder<'a, 'c> {
    col: &'a Collected<'c>,
    nodes: Vec<Node>,
    owner_node: HashMap<Owner, usize>,
    /// Annotation indices per `(paragraph, link)`.
    annots_of: BTreeMap<(u32, u32), Vec<usize>>,
    annots: &'a [AnnotPlan],
    annot_node: Vec<Option<usize>>,
    root_lang: &'a str,
}

impl Builder<'_, '_> {
    fn kids(&self, owner: Owner) -> &[Kid] {
        self.col.tag.kids.get(&owner).map_or(&[][..], Vec::as_slice)
    }

    fn present(&self, id: u32) -> bool {
        !self.kids(Owner::Para(id)).is_empty() || !self.kids(Owner::Label(id)).is_empty()
    }

    fn cells(&self, id: u32) -> &[CellSemantics] {
        self.col.sem.paragraph(id).map_or(&[][..], |m| &m.cells)
    }

    fn heading(&self, id: u32) -> Option<u8> {
        self.col.heading_roles.get(&id).copied()
    }

    fn is_list_item(&self, id: u32) -> bool {
        self.heading(id).is_none() && self.col.sem.paragraph(id).is_some_and(|m| m.list.is_some())
    }

    fn level(&self, id: u32) -> u8 {
        self.col
            .sem
            .paragraph(id)
            .and_then(|m| m.list.as_ref())
            .map_or(0, |l| l.level)
    }

    /// The paragraph's `/Lang` when it differs from the document's.
    fn lang(&self, id: u32) -> Option<String> {
        self.col
            .sem
            .paragraph(id)
            .and_then(|m| m.lang.as_deref())
            .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case(self.root_lang))
            .map(str::to_string)
    }

    fn add(&mut self, role: Role, parent: usize, attr: Attr) -> usize {
        let n = self.nodes.len();
        self.nodes.push(Node {
            role,
            parent,
            kids: Vec::new(),
            alt: None,
            text: None,
            lang: None,
            attr,
        });
        if n != parent {
            self.nodes[parent].kids.push(NKid::Node(n));
        }
        n
    }

    /// Every recorded MCR of `owner` into `node`, in reading order.
    fn attach_mcrs(&mut self, node: usize, owner: Owner) {
        self.owner_node.insert(owner, node);
        let mut kids = self.kids(owner).to_vec();
        engine::sort::by_key(&mut kids, Kid::byte);
        let mcrs: Vec<NKid> = kids
            .iter()
            .filter_map(|k| match *k {
                Kid::Mcr { page, mcid, .. } => Some(NKid::Mcr { page, mcid }),
                Kid::Child { .. } => None,
            })
            .collect();
        self.nodes[node].kids.extend(mcrs);
    }

    /// Paragraph `id`'s content (its sequences, links, inline figures)
    /// into `node`, plus any link of it that only has annotations.
    fn attach_para(&mut self, node: usize, id: u32) {
        self.attach_kids(node, Owner::Para(id));
        let annotation_only: Vec<u32> = self
            .annots_of
            .range((id, 0)..=(id, u32::MAX))
            .map(|(&(_, l), _)| l)
            .filter(|&l| !self.owner_node.contains_key(&Owner::Link(id, l)))
            .collect();
        for l in annotation_only {
            self.link(Owner::Link(id, l), node);
        }
    }

    /// Issue #1321 — what `sequences` say together, in reading order: `None`
    /// where a reader gets it from the file as it is, or where it is more than
    /// one string may hold.
    fn turned_text(&self, sequences: &[NKid]) -> Option<String> {
        let of = |kid: &NKid| match *kid {
            NKid::Mcr { page, mcid } => self.col.tag.mcids[page].get(mcid as usize),
            _ => None,
        };
        let all = || sequences.iter().filter_map(of);
        if !all().any(|s| s.reading.turned) {
            return None;
        }
        let mut text = String::new();
        let mut behind_label = false;
        for s in all() {
            if behind_label && !text.ends_with(char::is_whitespace) {
                text.push(' ');
            }
            text.push_str(&s.reading.text);
            behind_label = s.label;
        }
        (text.encode_utf16().count() <= MAX_TEXT_UNITS).then_some(text)
    }

    /// Issue #1321 — gives every element whose text is painted in another order
    /// than it is read that text, page by page, and its sequences to a `Span`
    /// below it. An element that holds more than one page's sequences (links,
    /// pictures, a list in the list, the next page) keeps them and has a `Span`
    /// for each stretch of text instead. `owners` are the elements by page and
    /// MCID.
    fn say_in_reading_order(&mut self, owners: &mut [Vec<usize>]) {
        let page_of = |kid: &NKid| match *kid {
            NKid::Mcr { page, .. } => Some(page),
            _ => None,
        };
        for node in 0..self.nodes.len() {
            if self.nodes[node].alt.is_some() {
                continue; /* That is read for it. */
            }
            let kids = std::mem::take(&mut self.nodes[node].kids);
            let stretches =
                || kids.chunk_by(|a, b| page_of(a).is_some() && page_of(a) == page_of(b));
            let text_only = stretches().filter(|s| page_of(&s[0]).is_some()).count() == 1
                && !kids.iter().any(|k| matches!(k, NKid::Node(_)));
            for stretch in stretches() {
                let Some((page, text)) = page_of(&stretch[0]).zip(self.turned_text(stretch)) else {
                    self.nodes[node].kids.extend_from_slice(stretch);
                    continue;
                };
                let says = match text_only {
                    true => node,
                    false => self.add(Role::Span, node, Attr::None),
                };
                self.nodes[says].text = Some((text, page));
                let holds = self.add(Role::Span, says, Attr::None);
                self.nodes[holds].kids = stretch.to_vec();
                for kid in stretch {
                    if let NKid::Mcr { page, mcid } = *kid {
                        owners[page][mcid as usize] = holds;
                    }
                }
            }
        }
    }

    /// Everything recorded of `owner` into `node`.
    fn attach_kids(&mut self, node: usize, owner: Owner) {
        self.owner_node.insert(owner, node);
        let mut kids: Vec<Kid> = self.kids(owner).to_vec();
        /* Logical reading order (stable: equal positions keep paint
        order — a sequence split across pages, a label before text). */
        engine::sort::by_key(&mut kids, Kid::byte);
        for kid in kids {
            match kid {
                Kid::Mcr { page, mcid, .. } => {
                    self.nodes[node].kids.push(NKid::Mcr { page, mcid });
                }
                Kid::Child { owner, .. } => match owner {
                    Owner::Link(..) => self.link(owner, node),
                    Owner::Figure(_) => self.figure(owner, node),
                    Owner::Word(..) => self.ruby(owner, node),
                    Owner::Para(_) | Owner::Label(_) | Owner::SmallText(..) => {}
                },
            }
        }
    }

    /// Issue #1189 — a word and the small text over it.
    fn ruby(&mut self, owner: Owner, parent: usize) {
        let Owner::Word(id, start) = owner else {
            return;
        };
        if self.owner_node.contains_key(&owner) {
            return;
        }
        let ruby = self.add(Role::Ruby, parent, Attr::None);
        let word = self.add(Role::RB, ruby, Attr::None);
        self.attach_mcrs(word, owner);
        let small = self.add(Role::RT, ruby, Attr::None);
        self.attach_mcrs(small, Owner::SmallText(id, start));
    }

    fn link(&mut self, owner: Owner, parent: usize) {
        let Owner::Link(p, l) = owner else { return };
        if self.owner_node.contains_key(&owner) {
            return;
        }
        let annots = self.annots_of.get(&(p, l)).cloned().unwrap_or_default();
        let role = if annots.is_empty() {
            Role::Span
        } else {
            Role::Link
        };
        let node = self.add(role, parent, Attr::None);
        self.attach_kids(node, owner);
        for i in annots {
            let a = &self.annots[i];
            self.nodes[node].kids.push(NKid::Objr {
                page: a.page,
                annot: a.id,
            });
            self.annot_node[i] = Some(node);
        }
    }

    fn figure(&mut self, owner: Owner, parent: usize) {
        let Owner::Figure(n) = owner else { return };
        if self.owner_node.contains_key(&owner) {
            return;
        }
        let node = self.add(self.col.tag.figure_role(n), parent, Attr::None);
        self.nodes[node].alt = self.col.tag.figures.get(n as usize).map(|f| f.alt.clone());
        self.attach_mcrs(node, owner);
    }

    fn paragraph(&mut self, id: u32, parent: usize) {
        let role = self.heading(id).map_or(Role::P, Role::H);
        let node = self.add(role, parent, Attr::None);
        self.nodes[node].lang = self.lang(id);
        self.attach_para(node, id);
    }

    /// Document-order paragraphs `ids` at table nesting `depth`.
    fn seq(&mut self, ids: &[u32], depth: usize, parent: usize) {
        let mut i = 0;
        while i < ids.len() {
            let id = ids[i];
            if let Some(cell) = self.cells(id).get(depth).copied() {
                let n = ids[i..]
                    .iter()
                    .take_while(|&&x| self.cells(x).get(depth).map(|c| c.table) == Some(cell.table))
                    .count();
                self.table(&ids[i..i + n], depth, parent);
                i += n;
            } else if self.is_list_item(id) {
                let n = ids[i..]
                    .iter()
                    .take_while(|&&x| self.cells(x).len() == depth && self.is_list_item(x))
                    .count();
                let items: Vec<u32> = ids[i..i + n]
                    .iter()
                    .copied()
                    .filter(|&x| self.present(x))
                    .collect();
                if !items.is_empty() {
                    self.list(&items, parent);
                }
                i += n;
            } else {
                if self.present(id) {
                    self.paragraph(id, parent);
                }
                i += 1;
            }
        }
    }

    /// One table: every model row × cell its paragraphs name (painted or
    /// not, so the rows stay regular), skipped entirely when nothing of
    /// it painted.
    fn table(&mut self, ids: &[u32], depth: usize, parent: usize) {
        if !ids.iter().any(|&id| self.present(id)) {
            return;
        }
        let table = self.add(Role::Table, parent, Attr::None);
        let mut i = 0;
        while i < ids.len() {
            let row = self.cells(ids[i])[depth].row;
            let n = ids[i..]
                .iter()
                .take_while(|&&x| self.cells(x)[depth].row == row)
                .count();
            let tr = self.add(Role::TR, table, Attr::None);
            let row_ids = &ids[i..i + n];
            let mut j = 0;
            while j < row_ids.len() {
                let cell = self.cells(row_ids[j])[depth];
                self.skipped_columns(cell.skipped_before, tr);
                let m = row_ids[j..]
                    .iter()
                    .take_while(|&&x| self.cells(x)[depth].cell == cell.cell)
                    .count();
                let role = if cell.header { Role::TH } else { Role::TD };
                let td = self.add(
                    role,
                    tr,
                    Attr::Cell {
                        header: cell.header,
                        row_span: cell.row_span.max(1),
                        col_span: cell.col_span.max(1),
                    },
                );
                let cell_ids = &row_ids[j..j + m];
                let only = cell_ids[0];
                if cell_ids.len() == 1
                    && self.cells(only).len() == depth + 1
                    && self.heading(only).is_none()
                    && !self.is_list_item(only)
                    && self.lang(only).is_none()
                {
                    /* One plain paragraph: its content sits in the cell
                    directly (no `P` layer). */
                    if self.present(only) {
                        self.attach_para(td, only);
                    }
                } else {
                    self.seq(cell_ids, depth + 1, td);
                }
                self.skipped_columns(cell.skipped_after, tr);
                j += m;
            }
            i += n;
        }
    }

    /// The empty `TD` for grid columns a row skips (issue #986).
    fn skipped_columns(&mut self, col_span: u32, tr: usize) {
        if col_span > 0 {
            let attr = Attr::Cell {
                header: false,
                row_span: 1,
                col_span,
            };
            self.add(Role::TD, tr, attr);
        }
    }

    /// One list of painted items (`L`), nesting deeper levels inside the
    /// preceding item's `LBody`.
    fn list(&mut self, ids: &[u32], parent: usize) {
        let numbering = self
            .col
            .sem
            .paragraph(ids[0])
            .and_then(|m| m.list.as_ref())
            .map_or(ListNumbering::None, |l| list_numbering(&l.marker));
        let l = self.add(Role::L, parent, Attr::List(numbering));
        let base = ids.iter().map(|&id| self.level(id)).min().unwrap_or(0);
        let mut i = 0;
        while i < ids.len() {
            let id = ids[i];
            let li = self.add(Role::LI, l, Attr::None);
            if !self.kids(Owner::Label(id)).is_empty() {
                let lbl = self.add(Role::Lbl, li, Attr::None);
                self.attach_mcrs(lbl, Owner::Label(id));
            }
            let body = self.add(Role::LBody, li, Attr::None);
            self.nodes[body].lang = self.lang(id);
            self.attach_para(body, id);
            let nested = ids[i + 1..]
                .iter()
                .take_while(|&&x| self.level(x) > base)
                .count();
            if nested > 0 {
                self.list(&ids[i + 1..i + 1 + nested], body);
            }
            i += 1 + nested;
        }
    }
}

impl Collected<'_> {
    /// Issue #360 — a title for a PDF/UA export of a document without a
    /// core-properties one: the first heading's text, else the first
    /// non-empty paragraph text, cut to at most 100 characters at a word
    /// boundary, else a fixed placeholder.
    pub fn fallback_title(&self) -> String {
        const MAX: usize = 100;
        let clean = |s: &str| -> String {
            let t: String = s
                .chars()
                .filter(|&c| c != '\u{FFFC}')
                .map(|c| if c.is_control() { ' ' } else { c })
                .collect();
            let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
            if t.chars().count() <= MAX {
                return t;
            }
            let head: String = t.chars().take(MAX).collect();
            match head.rfind(' ') {
                Some(i) if i > 0 => head[..i].to_string(),
                _ => head,
            }
        };
        let heading = self
            .sem
            .paragraphs
            .iter()
            .filter(|p| p.heading.is_some())
            .map(|p| clean(&p.title))
            .find(|t| !t.is_empty());
        let text = || self.texts.iter().map(|t| clean(t)).find(|t| !t.is_empty());
        heading
            .or_else(text)
            .unwrap_or_else(|| "Untitled document".to_string())
    }

    /// Plan the structure tree from the recorded marked content (see the
    /// module docs) and allocate its objects. `root_lang` is the catalog
    /// `/Lang` (paragraphs in another language carry their own).
    pub fn plan_structure(
        &self,
        annots: &[AnnotPlan],
        page_count: usize,
        root_lang: &str,
        alloc: &mut impl FnMut() -> Ref,
    ) -> StructPlan {
        let mut annots_of: BTreeMap<(u32, u32), Vec<usize>> = BTreeMap::new();
        for (i, a) in annots.iter().enumerate() {
            annots_of.entry((a.para, a.link)).or_default().push(i);
        }
        let mut b = Builder {
            col: self,
            nodes: Vec::new(),
            owner_node: HashMap::new(),
            annots_of,
            annots,
            annot_node: vec![None; annots.len()],
            root_lang,
        };
        let doc = b.add(Role::Document, 0, Attr::None);

        /* Document order: the side table, then any recorded paragraph
        beyond it (text-box stories). */
        let mut ids: Vec<u32> = (0..self.sem.paragraphs.len() as u32).collect();
        let mut extra: Vec<u32> = self
            .tag
            .kids
            .keys()
            .filter_map(|o| match *o {
                Owner::Para(id) | Owner::Label(id) if id as usize >= self.sem.paragraphs.len() => {
                    Some(id)
                }
                _ => None,
            })
            .collect();
        extra.sort_unstable();
        extra.dedup();
        ids.extend(extra);
        b.seq(&ids, 0, doc);

        /* Anything recorded but not yet placed (a float whose anchor is
        unknown, a paragraph outside every story) hangs off the document,
        so every MCID has a parent. */
        let mut orphans: Vec<Owner> = self
            .tag
            .kids
            .keys()
            .copied()
            .filter(|o| !b.owner_node.contains_key(o))
            .collect();
        engine::sort::by_key(&mut orphans, |o| match *o {
            Owner::Para(id) => (0, id, 0),
            Owner::Label(id) => (0, id, 1),
            Owner::Link(id, l) => (1, id, l),
            Owner::Figure(n) => (2, n, 0),
            Owner::Word(id, start) => (3, id, start),
            Owner::SmallText(id, start) => (4, id, start),
        });
        for o in orphans {
            if b.owner_node.contains_key(&o) {
                continue;
            }
            match o {
                Owner::Para(id) => {
                    let node = b.add(Role::P, doc, Attr::None);
                    b.attach_para(node, id);
                }
                Owner::Label(_) => {
                    let node = b.add(Role::P, doc, Attr::None);
                    b.attach_mcrs(node, o);
                }
                Owner::Link(..) => b.link(o, doc),
                Owner::Figure(_) => b.figure(o, doc),
                Owner::Word(..) => b.ruby(o, doc),
                Owner::SmallText(..) => {
                    let node = b.add(Role::Span, doc, Attr::None);
                    b.attach_mcrs(node, o);
                }
            }
        }
        /* An annotation whose link never got an element (its paragraph
        painted nothing tagged): a `Link` holding just the annotation. */
        for (i, a) in annots.iter().enumerate() {
            let o = Owner::Link(a.para, a.link);
            if b.annot_node[i].is_none() && !b.owner_node.contains_key(&o) {
                b.link(o, doc);
            }
        }

        let mut page_mcids: Vec<Vec<usize>> = (0..page_count)
            .map(|p| {
                self.tag.mcids.get(p).map_or_else(Vec::new, |sequences| {
                    sequences.iter().map(|s| b.owner_node[&s.owner]).collect()
                })
            })
            .collect();
        b.say_in_reading_order(&mut page_mcids);
        let mut next_key = page_count as i32;
        let annot_nodes: Vec<Option<(i32, usize)>> = b
            .annot_node
            .iter()
            .map(|n| {
                n.map(|node| {
                    let key = next_key;
                    next_key += 1;
                    (key, node)
                })
            })
            .collect();
        let root = alloc();
        let refs: Vec<Ref> = b.nodes.iter().map(|_| alloc()).collect();
        StructPlan {
            root,
            refs,
            nodes: b.nodes,
            page_mcids,
            annot_nodes,
            next_key,
        }
    }
}

impl StructPlan {
    /// Write the structure tree root (with its parent tree) and every
    /// structure element. Each element names the page of its first
    /// sequence (`/Pg`), so same-page sequences are bare MCIDs.
    pub fn write(&self, pdf: &mut Pdf, page_refs: &[Ref]) {
        {
            let mut root = pdf.indirect(self.root).start::<StructTreeRoot>();
            root.child(self.refs[0]);
            {
                let mut tree = root.insert(Name(b"ParentTree")).dict();
                let mut nums = tree.insert(Name(b"Nums")).array();
                for (page, nodes) in self.page_mcids.iter().enumerate() {
                    if nodes.is_empty() {
                        continue;
                    }
                    nums.item(page as i32);
                    nums.push()
                        .array()
                        .items(nodes.iter().map(|&n| self.refs[n]));
                }
                for &(key, node) in self.annot_nodes.iter().flatten() {
                    nums.item(key);
                    nums.item(self.refs[node]);
                }
            }
            root.parent_tree_next_key(self.next_key);
        }
        for (i, node) in self.nodes.iter().enumerate() {
            let mut e = pdf.indirect(self.refs[i]).start::<StructElement>();
            e.custom_kind(Name(node.role.name()));
            e.parent(if i == 0 {
                self.root
            } else {
                self.refs[node.parent]
            });
            let elem_page = node.kids.iter().find_map(|k| match *k {
                NKid::Mcr { page, .. } => Some(page),
                _ => None,
            });
            let elem_page = elem_page.or(node.text.as_ref().map(|(_, page)| *page));
            if let Some(page) = elem_page {
                e.page(page_refs[page]);
            }
            if let Some(alt) = &node.alt {
                e.alt(TextStr(alt));
            }
            if let Some((text, _)) = &node.text {
                e.actual_text(TextStr(text));
            }
            if let Some(lang) = &node.lang {
                e.lang(TextStr(lang));
            }
            match node.attr {
                Attr::None => {}
                Attr::List(numbering) => {
                    e.attributes().push().list().list_numbering(numbering);
                }
                Attr::Cell {
                    header,
                    row_span,
                    col_span,
                } => {
                    if header || row_span > 1 || col_span > 1 {
                        let mut attrs = e.attributes();
                        let mut t = attrs.push().table();
                        if row_span > 1 {
                            t.row_span(row_span as i32);
                        }
                        if col_span > 1 {
                            t.col_span(col_span as i32);
                        }
                        if header {
                            t.scope(TableHeaderScope::Column);
                        }
                    }
                }
            }
            if node.kids.is_empty() {
                continue;
            }
            let mut kids = e.children();
            for kid in &node.kids {
                match *kid {
                    NKid::Mcr { page, mcid } if Some(page) == elem_page => {
                        kids.marked_content_id(mcid);
                    }
                    NKid::Mcr { page, mcid } => {
                        kids.marked_content_ref()
                            .page(page_refs[page])
                            .marked_content_id(mcid);
                    }
                    NKid::Objr { page, annot } => {
                        kids.object_ref().page(page_refs[page]).object(annot);
                    }
                    NKid::Node(n) => {
                        kids.struct_element(self.refs[n]);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ParagraphSemantics, PdfSemantics};

    #[test]
    fn heading_levels_start_at_one_and_never_skip() {
        let h = |level: u8| ParagraphSemantics {
            heading: Some(level),
            title: "t".into(),
            ..Default::default()
        };
        let sem = PdfSemantics {
            paragraphs: vec![
                h(2),
                h(4),
                ParagraphSemantics::default(),
                h(4),
                h(3),
                h(1),
                ParagraphSemantics {
                    heading: Some(2),
                    ..Default::default()
                },
                h(9),
            ],
            ..Default::default()
        };
        let roles = heading_roles(&sem);
        let got: Vec<(u32, u8)> = {
            let mut v: Vec<_> = roles.into_iter().collect();
            v.sort_unstable();
            v
        };
        assert_eq!(got, [(0, 1), (1, 2), (3, 2), (4, 2), (5, 1), (7, 2)]);
    }

    #[test]
    fn list_numbering_follows_the_marker() {
        assert_eq!(list_numbering("1."), ListNumbering::Decimal);
        assert_eq!(list_numbering("1.2.3"), ListNumbering::Decimal);
        assert_eq!(list_numbering("iv)"), ListNumbering::LowerRoman);
        assert_eq!(list_numbering("(B)"), ListNumbering::UpperAlpha);
        assert_eq!(list_numbering("a."), ListNumbering::LowerAlpha);
        assert_eq!(list_numbering("•"), ListNumbering::Disc);
        assert_eq!(list_numbering("o"), ListNumbering::LowerAlpha);
        assert_eq!(list_numbering("■"), ListNumbering::Square);
        assert_eq!(list_numbering("٣."), ListNumbering::Decimal);
        assert_eq!(list_numbering(""), ListNumbering::None);
    }
}
