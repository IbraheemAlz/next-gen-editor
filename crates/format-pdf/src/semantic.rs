//! Issue #360 — what the document model knows beyond the glyphs: headings
//! (the PDF document outline), and the per-export collector that records
//! where they landed.
//!
//! The layout box tree carries geometry only. [`PdfSemantics`] is the
//! side table the caller (engine-wasm) builds from `engine::DocumentTree`,
//! indexed exactly like `para_texts` — by `ParagraphBox::
//! source_paragraph_id` — so a paragraph split across pages (head + tail
//! share the id) resolves to one entry. An empty table is the pre-#360
//! export: [`crate::export_pdf_with_media`] passes one and its output is
//! byte-identical.
//!
//! [`SemCtx`] rides the content emitters' `Res` (issue #360's only hook
//! into the paint walk): every paragraph the page emitters place reports
//! its absolute top-left once, so the outline's `/Dest` points at the
//! laid-out paragraph rather than a re-derived position.

use pdf_writer::types::{ActionType, AnnotationFlags, AnnotationType};
use pdf_writer::writers::Destination;
use pdf_writer::{Name, Pdf, Rect, Ref, Str, TextStr};
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};

/// Issue #360 — the document-model facts about one source paragraph that
/// the PDF needs and the layout box tree does not carry. Indexed by
/// `source_paragraph_id` in [`PdfSemantics::paragraphs`]; a missing entry
/// is the default (an ordinary body paragraph).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParagraphSemantics {
    /// 1-based outline level (`Heading 1` → 1, … `Heading 9` → 9, or the
    /// resolved `<w:outlineLvl>` + 1) — one `/Outlines` entry per heading.
    pub heading: Option<u8>,
    /// The heading's display text (tabs / breaks folded to spaces) — the
    /// outline entry title. A heading with an empty title gets no entry
    /// (Word parity: empty headings are not bookmarked).
    pub title: String,
    /// Hyperlink ranges over the paragraph's source text (`<w:hyperlink>`,
    /// `engine::Hyperlink`), non-overlapping, in the order of their starts — one
    /// `/Link` annotation per laid-out line and per floating object each range
    /// touches.
    pub links: Vec<LinkSpan>,
    /// Bookmark names anchored in this paragraph (`<w:bookmarkStart
    /// w:name>`) — the destinations of internal links. A bookmark resolves
    /// to the top-left of the paragraph's first laid-out fragment.
    pub bookmarks: Vec<String>,
    /// Tagging — list membership (`L > LI > Lbl + LBody`). A heading
    /// that is also numbered stays a heading (its label joins the `Hn`).
    pub list: Option<ListSemantics>,
    /// Tagging — the enclosing table cells, outermost first (`Table > TR
    /// > TH/TD`); empty outside tables.
    pub cells: Vec<CellSemantics>,
    /// Tagging — the paragraph's natural language (BCP 47) when it
    /// differs from the document's (e.g. an Arabic paragraph in an
    /// English document) — the structure element's `/Lang`.
    pub lang: Option<String>,
    /// Tagging — the pictures anchored in this paragraph (inline and
    /// floating), by sentinel offset — each one's `Figure /Alt`.
    pub objects: Vec<ObjectSemantics>,
    /// Issue #857 — the byte ranges of the paragraph's source text that are
    /// hidden (`<w:vanish/>`): no glyph stands for them, and a link's
    /// description leaves them out.
    pub hidden: Vec<(u32, u32)>,
}

/// Issue #360 — a list paragraph (tagging).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListSemantics {
    /// `w:ilvl` — nesting depth, 0 outermost.
    pub level: u8,
    /// The resolved marker text (`"1."`, `"•"`, `"iv)"`) — classifies the
    /// list's `/ListNumbering` attribute.
    pub marker: String,
}

/// Issue #360 — one table cell enclosing a paragraph (tagging).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CellSemantics {
    /// Distinguishes this table from its siblings at the same nesting
    /// depth (any value unique among them — the caller uses the side-table
    /// index of the table's first paragraph).
    pub table: u32,
    /// Model row index.
    pub row: u32,
    /// Model cell index within the row (`VMergeRole::Continue` cells are
    /// never anyone's enclosing cell).
    pub cell: u32,
    /// `<w:tblHeader/>` row: a `TH` with `/Scope /Column`, else `TD`.
    pub header: bool,
    /// Grid columns spanned (`w:gridSpan`, ≥ 1).
    pub col_span: u32,
    /// Rows spanned (`w:vMerge` restart + its continuations, ≥ 1).
    pub row_span: u32,
    /// Issue #986 — the grid columns the row skips in front of this cell /
    /// behind it: the first one of the row says the first, the last one the
    /// second. PDF rows are all as wide as the table, so an empty `TD`
    /// stands there.
    pub skipped_before: u32,
    pub skipped_after: u32,
}

/// Issue #360 — one picture anchored in a paragraph (tagging).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ObjectSemantics {
    /// Byte offset of the object's U+FFFC sentinel in the paragraph text
    /// (an inline image glyph's cluster, a float's `FloatBox::at`).
    pub at: u32,
    /// The alternate description (`<wp:docPr descr>`, else its `name`).
    pub alt: Option<String>,
    /// Marked decorative (`<adec:decorative val="1"/>`): an artifact,
    /// not a `Figure`.
    pub decorative: bool,
}

/// Issue #360 — one hyperlink range: `[start, end)` byte offsets into the
/// paragraph's source text (the `para_texts` entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSpan {
    pub start: u32,
    pub end: u32,
    pub target: LinkTarget,
}

/// Issue #360 — where a hyperlink goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkTarget {
    /// An external target (the relationship's `Target`): a `/URI` action.
    Uri(String),
    /// An internal target (`<w:hyperlink w:anchor>`): a `/Dest` at the
    /// bookmark's paragraph. A name no paragraph carries gets no
    /// annotation (never a dead link).
    Bookmark(String),
}

/// Issue #360 — the semantic side table [`crate::export_pdf_document`]
/// consumes. `Default` is "nothing known": no outline, the pre-#360
/// output byte for byte.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdfSemantics {
    /// Indexed by `ParagraphBox::source_paragraph_id` (the same flat
    /// table `para_texts` is).
    pub paragraphs: Vec<ParagraphSemantics>,
    /// Document information (`docProps/core.xml`).
    pub metadata: DocumentMetadata,
}

/// Issue #360 — document information from the source package's core
/// properties (`docProps/core.xml`). Every field is optional; a document
/// with none of title / author / subject / keywords writes no `/Info`
/// (X-3 excepted — it always has one) and an unchanged XMP packet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DocumentMetadata {
    /// `dc:title` → `/Title` + XMP `dc:title`.
    pub title: Option<String>,
    /// `dc:creator` → `/Author` + XMP `dc:creator`.
    pub author: Option<String>,
    /// `dc:subject` → `/Subject` + XMP `dc:description` (the ISO 19005
    /// Info ↔ XMP pairing).
    pub subject: Option<String>,
    /// `cp:keywords` → `/Keywords` + XMP `pdf:Keywords`.
    pub keywords: Option<String>,
    /// The document's natural language (BCP 47 — `dc:language`, else the
    /// `<w:docDefaults>` `w:lang`): a tagged export's catalog `/Lang`.
    pub lang: Option<String>,
}

impl DocumentMetadata {
    /// Whether any `/Info` entry exists.
    pub(crate) fn has_info(&self) -> bool {
        self.title.is_some()
            || self.author.is_some()
            || self.subject.is_some()
            || self.keywords.is_some()
    }

    /// Every value with control characters (not representable in the XMP
    /// packet's XML) turned into spaces and trimmed, blanks dropped — so
    /// `/Info` and XMP carry the same string.
    pub(crate) fn cleaned(&self) -> Self {
        let clean = |v: &Option<String>| {
            v.as_deref().and_then(|s| {
                let t: String = s
                    .chars()
                    .map(|c| if c.is_control() { ' ' } else { c })
                    .collect();
                let t = t.trim();
                (!t.is_empty()).then(|| t.to_string())
            })
        };
        Self {
            title: clean(&self.title),
            author: clean(&self.author),
            subject: clean(&self.subject),
            keywords: clean(&self.keywords),
            lang: clean(&self.lang),
        }
    }
}

impl PdfSemantics {
    /// The entry for `id`, when there is one.
    pub(crate) fn paragraph(&self, id: u32) -> Option<&ParagraphSemantics> {
        if id == layout::ParagraphBox::NO_SOURCE_ID {
            return None;
        }
        self.paragraphs.get(id as usize)
    }
}

/// Where a paragraph's first laid-out fragment landed: page index and the
/// PDF-space (`y` up) top-left corner of its box.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placement {
    pub page: usize,
    pub x: f32,
    pub top: f32,
}

/// One laid-out line's share of a hyperlink: the union of the link's
/// glyph boxes on that line, PDF space `[x0, y0, x1, y1]`; or the box of a
/// floating object in it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LinkHit {
    pub para: u32,
    pub link: usize,
    pub page: usize,
    pub rect: [f32; 4],
}

#[derive(Default)]
pub(crate) struct State {
    pub(crate) page: usize,
    page_h: f32,
    /// The top left corner of the first page: where a `#_top` link goes.
    top: Option<Placement>,
    /// First placement of every heading / bookmarked paragraph, by
    /// source id.
    placements: HashMap<u32, Placement>,
    /// Every line × link rectangle, in paint order.
    links: Vec<LinkHit>,
    /// Tagging — marked-content record (only written when tagged).
    pub(crate) tag: crate::tagging::TagState,
}

/// Issue #360 — the collector the content emitters report into. One per
/// content-building round (the issue #327 subset loop may rebuild the
/// contents; a fresh context per round keeps the record exact).
pub(crate) struct SemCtx<'s> {
    pub(crate) sem: &'s PdfSemantics,
    texts: &'s [&'s str],
    /// `false` for PDF/X-3 (no link annotations — see [`plan_links`]).
    ///
    /// [`plan_links`]: Collected::plan_links
    links: bool,
    /// Tagged export: the content emitters write marked content and the
    /// structure tree is planned from what they recorded.
    pub(crate) tagged: bool,
    /// Tagging — each heading paragraph's structure level (`H1`–`H6`),
    /// normalized so the first is `H1` and none skips a level.
    pub(crate) heading_roles: HashMap<u32, u8>,
    /// For each paragraph with links: how far they reach, up to each of them
    /// ([`Self::link_at`]).
    link_reach: HashMap<u32, Vec<u32>>,
    pub(crate) st: RefCell<State>,
}

impl<'s> SemCtx<'s> {
    pub fn new(sem: &'s PdfSemantics, texts: &'s [&'s str], links: bool, tagged: bool) -> Self {
        Self {
            sem,
            texts,
            links,
            tagged,
            heading_roles: if tagged {
                crate::tagging::heading_roles(sem)
            } else {
                HashMap::new()
            },
            link_reach: (0_u32..)
                .zip(&sem.paragraphs)
                .filter(|(_, p)| !p.links.is_empty())
                .map(|(id, p)| {
                    let mut reach = 0;
                    let ends = p.links.iter().map(|l| {
                        reach = l.end.max(reach);
                        reach
                    });
                    (id, ends.collect())
                })
                .collect(),
            st: RefCell::new(State::default()),
        }
    }

    /// The first link of paragraph `id` that holds byte `at`. Asked for every
    /// glyph, so it does not walk the links: they start one behind the other,
    /// and the first one to reach past `at` holds it, or none does.
    pub(crate) fn link_at(&self, id: u32, at: u32) -> Option<usize> {
        let first = self.link_reach.get(&id)?.partition_point(|&end| end <= at);
        let link = self.sem.paragraph(id)?.links.get(first)?;
        (link.start <= at).then_some(first)
    }

    /// The page emitters are about to build page `index` (`page_h` tall).
    pub fn begin_page(&self, index: usize, page_h: f32) {
        let mut st = self.st.borrow_mut();
        st.page = index;
        st.page_h = page_h;
        if index == 0 {
            st.top = Some(Placement {
                page: 0,
                x: 0.0,
                top: page_h,
            });
        }
    }

    /// A paragraph box is being emitted with its layout-space (`y` down)
    /// top-left at `(x, top)`. Records the first fragment of a heading or
    /// bookmarked paragraph, and every line's share of each hyperlink:
    /// the union of the glyph boxes (pen position × `x_advance`, the line
    /// box's full height) whose source byte falls in the link — BiDi runs
    /// are visual, so this is a per-glyph test, not a range clip. `outer` is
    /// what the text it stands in is turned by (issue #1061).
    pub fn paragraph_placed(
        &self,
        para: &layout::ParagraphBox,
        x: f32,
        top: f32,
        outer: layout::Transform,
    ) {
        let id = para.source_paragraph_id;
        let Some(meta) = self.sem.paragraph(id) else {
            return;
        };
        let mut st = self.st.borrow_mut();
        let (page, page_h) = (st.page, st.page_h);
        let on_page = |rect: [f32; 4]| match outer == layout::Transform::IDENTITY {
            true => rect,
            false => outer.map_rect(rect),
        };
        if meta.heading.is_some() || !meta.bookmarks.is_empty() {
            let y = page_h - top;
            let [x, _, _, top] = on_page([x, y - para.size.height, x + para.size.width, y]);
            let placement = Placement { page, x, top };
            st.placements.entry(id).or_insert(placement);
        }
        if !self.links || meta.links.is_empty() {
            return;
        }
        for line in &para.lines {
            let line_x = x + line.origin.x;
            let line_top = top + line.origin.y;
            /* Per link of this line: [min x, max x]. */
            let mut spans: BTreeMap<usize, (f32, f32)> = BTreeMap::new();
            let mut pen = 0.0_f32;
            for run in &line.runs {
                for g in &run.glyphs {
                    let at = run.source_range.start + g.cluster;
                    if let Some(i) = self.link_at(id, at)
                        && g.x_advance > 0.0
                    {
                        let (x0, x1) = (line_x + pen, line_x + pen + g.x_advance);
                        let span = spans.entry(i).or_insert((x0, x1));
                        span.0 = span.0.min(x0);
                        span.1 = span.1.max(x1);
                    }
                    pen += g.x_advance;
                }
            }
            for (link, (x0, x1)) in spans {
                st.links.push(LinkHit {
                    para: id,
                    link,
                    page,
                    rect: on_page([x0, page_h - (line_top + line.height), x1, page_h - line_top]),
                });
            }
        }
    }

    /// The floating object at byte `at` of paragraph `para` covers `rect`
    /// (PDF space): the link it is in, or has itself (issue #894), is there
    /// and at no line of the text.
    pub fn object_placed(&self, para: Option<u32>, at: u32, rect: [f32; 4]) {
        let Some(para) = para.filter(|_| self.links) else {
            return;
        };
        if let Some(link) = self.link_at(para, at) {
            let mut st = self.st.borrow_mut();
            let page = st.page;
            st.links.push(LinkHit {
                para,
                link,
                page,
                rect,
            });
        }
    }

    /// Close the round: what the writers need once every page is built.
    pub fn finish(self) -> Collected<'s> {
        let st = self.st.into_inner();
        Collected {
            sem: self.sem,
            texts: self.texts,
            top: st.top,
            placements: st.placements,
            links: st.links,
            heading_roles: self.heading_roles,
            tag: st.tag,
        }
    }
}

/// What one content-building round collected, for the object writers.
pub(crate) struct Collected<'s> {
    pub(crate) sem: &'s PdfSemantics,
    pub(crate) texts: &'s [&'s str],
    top: Option<Placement>,
    placements: HashMap<u32, Placement>,
    links: Vec<LinkHit>,
    pub(crate) heading_roles: HashMap<u32, u8>,
    pub(crate) tag: crate::tagging::TagState,
}

impl Collected<'_> {
    /// Issue #711 — the pictures whose `/Alt` is the generic "Image"
    /// (tagged exports only), by relationship id.
    pub fn figures_without_alt(&self) -> &[String] {
        self.tag.alt_missing()
    }
}

/// One planned `/Link` annotation.
pub(crate) struct AnnotPlan {
    pub id: Ref,
    pub page: usize,
    /// The source paragraph and link index it belongs to (tagging: the
    /// annotation's `Link` structure element).
    pub para: u32,
    pub link: u32,
    pub rect: [f32; 4],
    /// `/Contents` — the link's visible text (the target when it has none).
    pub contents: String,
    pub action: LinkAction,
}

/// What activating a planned link does.
pub(crate) enum LinkAction {
    /// `/A << /S /URI /URI (…) >>` — 7-bit ASCII, percent-encoded.
    Uri(Vec<u8>),
    /// `/Dest [page /XYZ left top 0]`.
    Dest(Placement),
}

impl AnnotPlan {
    /// Write the `/Link` annotation (ISO 32000-1 §12.5.6.5): no border
    /// (`/Border [0 0 0]` — the text keeps its own styling), `/F 4`
    /// (Print — PDF/A requires it; never Hidden / NoView), `/Contents`,
    /// and a `/URI` action or a `/Dest`. No JavaScript, no appearance
    /// stream (a link is never drawn). `struct_parent` is the annotation's
    /// key in the structure parent tree when the export is tagged.
    pub fn write(&self, pdf: &mut Pdf, page_refs: &[Ref], struct_parent: Option<i32>) {
        let [x0, y0, x1, y1] = self.rect;
        let mut annot = pdf.annotation(self.id);
        annot.subtype(AnnotationType::Link);
        annot.rect(Rect::new(x0, y0, x1, y1));
        annot.border(0.0, 0.0, 0.0, None);
        annot.flags(AnnotationFlags::PRINT);
        annot.contents(TextStr(&self.contents));
        if let Some(key) = struct_parent {
            annot.struct_parent(key);
        }
        match &self.action {
            LinkAction::Uri(bytes) => {
                annot.action().action_type(ActionType::Uri).uri(Str(bytes));
            }
            LinkAction::Dest(p) => {
                annot
                    .insert(Name(b"Dest"))
                    .start::<Destination>()
                    .page(page_refs[p.page])
                    .xyz(p.x, p.top, None);
            }
        }
    }
}

/// Issue #360: a hyperlink target as a PDF `/URI` byte string, every byte
/// outside printable ASCII percent-encoded (ISO 32000-1 §12.6.4.7: a URI is
/// 7-bit ASCII). `None` for an address the editor does not open either
/// ([`engine::openable_url`], the one rule): a script (PDF/A forbids
/// JavaScript), a `file:` path, a network share, an application's own scheme
/// or a relative path of an untrusted document is not made clickable in the
/// PDF.
pub(crate) fn sanitize_uri(target: &str) -> Option<Vec<u8>> {
    let url = engine::openable_url(target)?.trim_end();
    let mut out = Vec::with_capacity(url.len());
    for &b in url.as_bytes() {
        if (0x21..0x7f).contains(&b) {
            out.push(b);
        } else {
            out.extend_from_slice(format!("%{b:02X}").as_bytes());
        }
    }
    Some(out)
}

/// One outline entry before its objects are written.
struct OutlineEntry {
    level: u8,
    title: String,
    dest: Placement,
}

/// Where bookmarks resolve: the first placed paragraph (in document order)
/// carrying the name, in its spelling, else in another case; `_top` is the top
/// of the first page. The rule a link is followed by in the editor
/// ([`engine::DocumentTree::anchor_place`]).
struct Places<'s> {
    top: Option<Placement>,
    by_name: HashMap<&'s str, Placement>,
    any_case: HashMap<String, Placement>,
}

impl Places<'_> {
    fn of(&self, name: &str) -> Option<Placement> {
        if name == engine::TOP_OF_DOCUMENT {
            return self.top;
        }
        self.by_name
            .get(name)
            .or_else(|| self.any_case.get(&name.to_lowercase()))
            .copied()
    }
}

impl<'s> Collected<'s> {
    fn places(&self) -> Places<'s> {
        let mut places = Places {
            top: self.top,
            by_name: HashMap::new(),
            any_case: HashMap::new(),
        };
        for (id, at) in self.in_order() {
            for name in self.sem.paragraph(id).iter().flat_map(|p| &p.bookmarks) {
                places.by_name.entry(name).or_insert(at);
                places.any_case.entry(name.to_lowercase()).or_insert(at);
            }
        }
        places
    }

    /// The headings and bookmarked paragraphs that reached a page, in document
    /// order (source id order — the body walk that numbers paragraphs is
    /// document order).
    fn in_order(&self) -> Vec<(u32, Placement)> {
        let mut out: Vec<_> = self.placements.iter().map(|(id, at)| (*id, *at)).collect();
        engine::sort::by_key(&mut out, |(id, _)| *id);
        out
    }

    /// Allocate one `/Link` annotation per collected line × link, in paint
    /// order. A bookmark no placed paragraph carries, and a URI
    /// [`sanitize_uri`] refuses, plan nothing — the text stays, unlinked.
    pub fn plan_links(&self, alloc: &mut impl FnMut() -> Ref) -> Vec<AnnotPlan> {
        let mut out = Vec::new();
        /* Read once, for the first link that needs it: a book has thousands
        of links and as many bookmarks. */
        let mut places = None;
        for hit in &self.links {
            let Some(meta) = self.sem.paragraph(hit.para) else {
                continue;
            };
            let Some(span) = meta.links.get(hit.link) else {
                continue;
            };
            let action = match &span.target {
                LinkTarget::Uri(uri) => match sanitize_uri(uri) {
                    Some(bytes) => LinkAction::Uri(bytes),
                    None => continue,
                },
                LinkTarget::Bookmark(name) => {
                    match places.get_or_insert_with(|| self.places()).of(name) {
                        Some(p) => LinkAction::Dest(p),
                        None => continue,
                    }
                }
            };
            let source = self.texts.get(hit.para as usize).copied().unwrap_or("");
            let text: String = engine::visible_pieces(&meta.hidden, span.start, span.end)
                .into_iter()
                .filter_map(|(lo, hi)| source.get(lo as usize..hi as usize))
                .flat_map(str::chars)
                .map(|c| if c.is_control() { ' ' } else { c })
                .filter(|&c| c != '\u{FFFC}')
                .collect();
            let contents = match text.trim() {
                "" => match &span.target {
                    LinkTarget::Uri(u) => u.trim().to_string(),
                    LinkTarget::Bookmark(b) => b.clone(),
                },
                t => t.to_string(),
            };
            out.push(AnnotPlan {
                id: alloc(),
                page: hit.page,
                para: hit.para,
                link: hit.link as u32,
                rect: hit.rect,
                contents,
                action,
            });
        }
        out
    }

    /// Every heading that reached a page, in document order.
    fn outline_entries(&self) -> Vec<OutlineEntry> {
        self.in_order()
            .into_iter()
            .filter_map(|(id, dest)| {
                let meta = self.sem.paragraph(id)?;
                let level = meta.heading?.clamp(1, 9);
                let title = meta.title.trim();
                (!title.is_empty()).then(|| OutlineEntry {
                    level,
                    title: title.to_string(),
                    dest,
                })
            })
            .collect()
    }

    /// Allocate the `/Outlines` tree's objects — `None` when there is no
    /// heading (nothing allocated: the pre-#360 object numbering). The
    /// catalog needs the root ref before the items are written, so
    /// planning and writing ([`OutlinePlan::write`]) are separate steps.
    pub fn plan_outline(&self, alloc: &mut impl FnMut() -> Ref) -> Option<OutlinePlan> {
        let entries = self.outline_entries();
        if entries.is_empty() {
            return None;
        }
        let root = alloc();
        let refs: Vec<Ref> = entries.iter().map(|_| alloc()).collect();
        Some(OutlinePlan {
            root,
            refs,
            entries,
        })
    }
}

/// An allocated, not yet written, document outline.
pub(crate) struct OutlinePlan {
    pub root: Ref,
    refs: Vec<Ref>,
    entries: Vec<OutlineEntry>,
}

impl OutlinePlan {
    /// Write the `/Outlines` tree (ISO 32000-1 §12.3.3): one item per
    /// heading, nested by level (a deeper level becomes a child of the
    /// nearest shallower heading before it; a skipped level nests
    /// directly), every item open, `/Dest [page /XYZ left top 0]` at
    /// the paragraph's laid-out top-left.
    pub fn write(&self, pdf: &mut Pdf, page_refs: &[Ref]) {
        let (entries, refs, root) = (&self.entries, &self.refs, self.root);
        /* Parent of each entry: the nearest earlier entry with a smaller
        level (a stack of open ancestors), else the root. */
        let mut parent: Vec<Option<usize>> = Vec::with_capacity(entries.len());
        let mut stack: Vec<usize> = Vec::new();
        for (i, e) in entries.iter().enumerate() {
            while stack
                .last()
                .is_some_and(|&top| entries[top].level >= e.level)
            {
                stack.pop();
            }
            parent.push(stack.last().copied());
            stack.push(i);
        }
        /* The children of each entry and of the root, in one pass; `place` is
        an entry's own among its siblings. */
        let mut top: Vec<usize> = Vec::new();
        let mut kids: Vec<Vec<usize>> = vec![Vec::new(); entries.len()];
        let mut place: Vec<usize> = Vec::with_capacity(entries.len());
        for (i, p) in parent.iter().enumerate() {
            let siblings = p.map_or(&mut top, |p| &mut kids[p]);
            place.push(siblings.len());
            siblings.push(i);
        }
        /* Every item is open, so `/Count` is the number of descendants. */
        let mut descendants = vec![0_i32; entries.len()];
        for i in (0..entries.len()).rev() {
            if let Some(p) = parent[i] {
                descendants[p] += 1 + descendants[i];
            }
        }
        {
            let mut outline = pdf.outline(root);
            outline.first(refs[top[0]]);
            outline.last(refs[*top.last().expect("non-empty")]);
            outline.count(entries.len() as i32);
        }
        for (i, e) in entries.iter().enumerate() {
            let siblings = parent[i].map_or(&top, |p| &kids[p]);
            let (pos, kids) = (place[i], &kids[i]);
            let mut item = pdf.outline_item(refs[i]);
            item.title(TextStr(&e.title));
            item.parent(parent[i].map_or(root, |p| refs[p]));
            if pos > 0 {
                item.prev(refs[siblings[pos - 1]]);
            }
            if let Some(&next) = siblings.get(pos + 1) {
                item.next(refs[next]);
            }
            if let (Some(&first), Some(&last)) = (kids.first(), kids.last()) {
                item.first(refs[first]);
                item.last(refs[last]);
                item.count(descendants[i]);
            }
            item.dest()
                .page(page_refs[e.dest.page])
                .xyz(e.dest.x, e.dest.top, None);
        }
    }
}
