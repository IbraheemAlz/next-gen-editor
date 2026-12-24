//! Issue #496 — a part with broken markup, read as far as it goes.
//!
//! `well_formed` repairs what has exactly one faithful repair and refuses the
//! rest. This is the other half: it runs only when the user asked to open what
//! can be read (`opc::salvage`), and it guesses. A tag that closes nothing is
//! left out, one that never closes is closed where the next one needs it, a
//! paragraph inside a paragraph ends the outer one, a row or a cell outside its
//! table gives its text to the page. What comes out is markup the ordinary
//! reader takes ([`mended`]), or, when it still does not, the words alone
//! ([`words_only`]).
//!
//! A setting whose `<w:pPr>` or `<w:rPr>` is lost stood loose in the text: it was
//! forgotten, and Word refuses such a file. It gets another one, and so do the
//! settings of a table, a row, a cell and a section, those of a paragraph or a run
//! that lost its own start ([`SETTINGS`]), and words without their `<w:t>`.
//!
//! A picture, a shape, a chart or a formula has children it cannot be without
//! (ECMA-376 Part 1 §20.2.2.5, §20.4.2.8), and a save writes its bytes as they
//! are. So one that lost a part of itself goes as a whole (issue #1422), and
//! [`Mended::lost_object`] says so. A part can be a tag, an attribute, or the
//! start of the object: then its other half goes ([`Mender::is_loose`]). The
//! text of its boxes stays, behind the paragraph the object stood in: where the
//! end of a box is lost, that is all the text behind it.
//!
//! Bounds: the reading starts again behind a tag that cannot be read at most
//! [`MAX_STARTS`] times, and stops where elements stand deeper than the
//! package limits allow.

use crate::opc::well_formed::{first_invalid_name, is_xml_name, readable_text};
use crate::schema::ct_ppr::ppr_child_rank;
use crate::schema::ct_rpr::{rpr_child_rank, schema_rank};
use crate::schema::ct_sectpr::sect_pr_child_rank;
use crate::schema::ct_tbl::{tbl_pr_child_rank, tc_pr_child_rank, tr_pr_child_rank};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;
use std::ops::Range;

/// How often the reading starts again behind a `<` that opens nothing: each
/// start may cost a look at all that is left.
const MAX_STARTS: usize = 64;

const EMPTY_PARAGRAPH: &[u8] = b"<w:p/>";

/// What an element is to the structure of a document.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// Holds blocks: the body, a header, a note, the text of a box.
    Story,
    Table,
    Row,
    Cell,
    Paragraph,
    Run,
    /// Text and what else only a run holds.
    InRun,
    /// Stands around blocks, rows, cells or runs alike.
    Wrapper,
    Other,
}

fn kind(name: &[u8]) -> Kind {
    match name {
        b"w:body" | b"w:hdr" | b"w:ftr" | b"w:footnote" | b"w:endnote" | b"w:comment"
        | b"w:txbxContent" | b"w:docPartBody" => Kind::Story,
        b"w:tbl" => Kind::Table,
        b"w:tr" => Kind::Row,
        b"w:tc" => Kind::Cell,
        b"w:p" => Kind::Paragraph,
        b"w:r" => Kind::Run,
        b"w:t" | b"w:delText" | b"w:instrText" | b"w:delInstrText" => Kind::InRun,
        b"w:sdt"
        | b"w:sdtContent"
        | b"w:customXml"
        | b"w:smartTag"
        | b"w:ins"
        | b"w:del"
        | b"w:moveFrom"
        | b"w:moveTo"
        | b"mc:AlternateContent"
        | b"mc:Choice"
        | b"mc:Fallback" => Kind::Wrapper,
        _ => Kind::Other,
    }
}

/// What decides where a block, a row, a cell or a run may stand.
const STRUCTURE: &[Kind] = &[
    Kind::Story,
    Kind::Table,
    Kind::Row,
    Kind::Cell,
    Kind::Paragraph,
    Kind::Run,
];

/// The settings of one kind of structure.
struct Settings {
    of: Kind,
    name: &'static [u8],
    /// What stands around them, in front of the content (behind it in a body).
    holder: &'static [u8],
    rank: fn(&[u8]) -> u16,
}

const fn settings(
    of: Kind,
    name: &'static [u8],
    holder: &'static [u8],
    rank: fn(&[u8]) -> u16,
) -> Settings {
    Settings {
        of,
        name,
        holder,
        rank,
    }
}

/// In the order in which two of one kind stand.
const SETTINGS: &[Settings] = &[
    settings(Kind::Paragraph, b"w:p", b"w:pPr", ppr_child_rank),
    settings(Kind::Run, b"w:r", b"w:rPr", rpr_child_rank),
    settings(Kind::Table, b"w:tbl", b"w:tblPr", tbl_pr_child_rank),
    settings(Kind::Table, b"w:tbl", b"w:tblGrid", |name| {
        schema_rank(&[b"w:gridCol"], name, b"w:tblGridChange")
    }),
    settings(Kind::Row, b"w:tr", b"w:tblPrEx", tbl_pr_child_rank),
    settings(Kind::Row, b"w:tr", b"w:trPr", tr_pr_child_rank),
    settings(Kind::Cell, b"w:tc", b"w:tcPr", tc_pr_child_rank),
    settings(Kind::Story, b"w:body", b"w:sectPr", sect_pr_child_rank),
];

impl Settings {
    /// Those of `kind`: what two hold (`<w:jc>` in a row) is of the first here.
    fn of(kind: Kind) -> impl Iterator<Item = (usize, &'static Self)> {
        let all = SETTINGS.iter().enumerate().rev();
        all.filter(move |(_, s)| s.of == kind)
    }

    fn know(&self, name: &[u8]) -> bool {
        (self.rank)(name) != u16::MAX - 1 || name.strip_suffix(b"Change") == Some(self.holder)
    }

    /// Whether the tag `e` is one of them.
    fn hold(&self, e: &BytesStart<'_>) -> bool {
        /* The spacing of letters has a value, that of a paragraph has none. */
        let letters = || matches!(e.try_get_attribute("w:val"), Ok(Some(_)));
        let name = e.name();
        self.know(name.as_ref())
            && (name.as_ref() != b"w:spacing" || letters() == (self.of == Kind::Run))
    }
}

/// `<wp:extent>`, `<v:shape>`, `<m:f>`: what stands in an object and nowhere
/// else in a text.
fn is_of_an_object(name: &[u8]) -> bool {
    let Some(colon) = name.iter().position(|&b| b == b':') else {
        return false;
    };
    let theirs = matches!(
        &name[..colon],
        b"wp"
            | b"wp14"
            | b"a"
            | b"a14"
            | b"pic"
            | b"wps"
            | b"wpg"
            | b"wpc"
            | b"c"
            | b"dgm"
            | b"v"
            | b"o"
            | b"w10"
            | b"m"
    );
    theirs && !matches!(name, b"m:oMath" | b"m:oMathPara")
}

struct Open {
    name: Vec<u8>,
    kind: Kind,
    /// Where its start tag stands in what is written.
    at: usize,
    /// The last block, row or cell in it; of a paragraph the last run, of a run
    /// what it holds beside its settings.
    last: Option<Kind>,
    /// The last one of [`SETTINGS`] whose holder is in it.
    settled: Option<usize>,
    /// Where its content begins.
    content: usize,
    /// A picture, a shape, a chart, a formula: whole or not there.
    object: bool,
    /// An object that lost a part of itself.
    broken: bool,
    /// The blocks of each box in an object, as they stand in what is written;
    /// `true`: of its `<mc:Fallback>`, which says the same again.
    boxes: Vec<(Range<usize>, bool)>,
    /// The blocks of boxes whose object went, for behind this paragraph or the
    /// end of this cell or story.
    words: Vec<u8>,
}

impl Open {
    /// Whether it stands around blocks or runs and has none of its own.
    fn stands_around(&self) -> bool {
        match self.name.as_slice() {
            b"w:hyperlink" | b"w:fldSimple" | b"w:dir" | b"w:bdo" => true,
            name => self.kind == Kind::Wrapper && name != b"w:sdt",
        }
    }

    /// Whether what stands behind the settings is in it already.
    fn has_content(&self) -> bool {
        match self.kind {
            Kind::Table => self.last == Some(Kind::Row),
            Kind::Row => self.last == Some(Kind::Cell),
            _ => self.last.is_some(),
        }
    }
}

struct Mender {
    out: Vec<u8>,
    open: Vec<Open>,
    max_depth: usize,
    /// The first element was written: there is something to close.
    rooted: bool,
    /// The tag in front of this one was a start that cannot be read.
    lost_start: bool,
    /// See [`Mended::lost_object`].
    lost_object: bool,
}

impl Mender {
    /// The innermost open element of one of the kinds `wanted`; one of the
    /// kinds `walls` in front of it ends the search.
    fn nearest(&self, wanted: &[Kind], walls: &[Kind]) -> Option<usize> {
        let mut inwards = self.open.iter().enumerate().rev();
        let (at, found) =
            inwards.find(|(_, o)| wanted.contains(&o.kind) || walls.contains(&o.kind))?;
        wanted.contains(&found.kind).then_some(at)
    }

    /// How many elements stay open when only wrappers may stand in `at`.
    fn with_wrappers(&self, at: usize) -> usize {
        let behind = &self.open[at + 1..];
        at + 1
            + behind
                .iter()
                .take_while(|o| o.kind == Kind::Wrapper)
                .count()
    }

    fn close_down_to(&mut self, keep: usize) {
        while self.open.len() > keep {
            self.close(None);
        }
    }

    /// A part of what is open here is missing. The text of a box is mended by
    /// itself: what is missing in it is not missing in the box.
    fn breaks_objects(&mut self) {
        let around = self.open.iter_mut().rev();
        for open in around.take_while(|o| o.kind != Kind::Story) {
            open.broken |= open.object;
        }
    }

    /// The outermost object that is open here. The text of a box is in none.
    fn object_around(&self) -> Option<usize> {
        let story = self.open.iter().rposition(|o| o.kind == Kind::Story);
        let from = story.map_or(0, |at| at + 1);
        let object = self.open[from..].iter().position(|o| o.object)?;
        Some(from + object)
    }

    /// Whether an element `name` is a part of an object whose start is lost.
    fn is_loose(&self, name: &[u8]) -> bool {
        is_of_an_object(name)
            && self.object_around().is_none()
            && self.nearest(STRUCTURE, &[]).is_some()
    }

    /// The blocks of a box are written, from `from` on: its object can yet go.
    fn note_box(&mut self, from: usize) {
        let Some(at) = self.object_around() else {
            return;
        };
        let blocks = from..self.out.len();
        let run = |w: &[u8]| matches!(w, b"<w:r>" | b"<w:r ");
        if self.out[blocks.clone()].windows(5).any(run) {
            let again = self.open[at..].iter().any(|o| o.name == b"mc:Fallback");
            self.open[at].boxes.push((blocks, again));
        }
    }

    /// `object` is not whole and goes, all but the text of its boxes.
    fn leave_out(&mut self, object: &Open) {
        let first = object.boxes.iter().any(|(_, again)| !again);
        let boxes = object.boxes.iter().filter(|(_, again)| !(first && *again));
        let mut words = Vec::new();
        for (blocks, _) in boxes {
            words.extend_from_slice(&self.out[blocks.clone()]);
        }
        self.out.truncate(object.at);
        self.lost_object = true;
        if let Some(at) = self.nearest(&[Kind::Paragraph, Kind::Cell, Kind::Story], &[]) {
            self.open[at].words.append(&mut words);
        }
    }

    /// Closes the innermost element, with its own end tag or a new one. A cell
    /// and a story end with a paragraph; a row without a cell and a table
    /// without a row say nothing and go, and so does half an object.
    fn close(&mut self, tag: Option<&[u8]>) {
        let Some(mut top) = self.open.pop() else {
            return;
        };
        if tag.is_none() {
            self.breaks_objects();
        }
        let blank = |xml: &[u8]| xml.iter().all(u8::is_ascii_whitespace);
        let nothing_in_it = tag.is_none() && blank(&self.out[top.content..]);
        /* One in another object goes with that, which lost a part as well. */
        if top.object && (top.broken || nothing_in_it) && self.object_around().is_none() {
            self.leave_out(&top);
            return;
        }
        if matches!(top.kind, Kind::Cell | Kind::Story) && !top.words.is_empty() {
            self.out.append(&mut top.words);
            top.last = Some(Kind::Paragraph);
        }
        match top.kind {
            Kind::Row if top.last != Some(Kind::Cell) => {
                self.out.truncate(top.at);
                return;
            }
            Kind::Table if top.last != Some(Kind::Row) => {
                self.out.truncate(top.at);
                return;
            }
            Kind::Cell | Kind::Story if matches!(top.last, None | Some(Kind::Table)) => {
                self.out.extend_from_slice(EMPTY_PARAGRAPH);
            }
            _ => {}
        }
        if top.kind == Kind::Story {
            self.note_box(top.content);
        }
        match tag {
            Some(tag) => self.out.extend_from_slice(tag),
            None => {
                self.out.extend_from_slice(b"</");
                self.out.extend_from_slice(&top.name);
                self.out.push(b'>');
            }
        }
        self.out.append(&mut top.words);
        self.closed(top.kind, top.last, &top.name);
    }

    /// The element around one that closed: what stands last in it now.
    fn closed(&mut self, kind: Kind, last: Option<Kind>, name: &[u8]) {
        let Some(parent) = self.open.last_mut() else {
            return;
        };
        let holder = SETTINGS.iter().position(|s| s.holder == name);
        parent.settled = holder.or(parent.settled);
        match kind {
            Kind::Paragraph | Kind::Table | Kind::Row | Kind::Cell => parent.last = Some(kind),
            Kind::Wrapper if last.is_some() => parent.last = last,
            /* Nothing stands behind the section of the body. */
            _ if name == b"w:sectPr" => parent.last = Some(Kind::Other),
            _ if matches!(parent.kind, Kind::Cell | Kind::Story) || holder.is_some() => {}
            Kind::Run => parent.last = Some(kind),
            /* A link around runs. */
            _ if last == Some(Kind::Run) => parent.last = last,
            _ if parent.kind == Kind::Run => parent.last = Some(Kind::InRun),
            _ => {}
        }
    }

    /// An element of the document's own making.
    fn begin(&mut self, name: &[u8]) {
        let at = self.out.len();
        self.out.push(b'<');
        self.out.extend_from_slice(name);
        self.out.push(b'>');
        self.push(name, at);
    }

    /// The element `name` is open; its start tag, at `at`, is written.
    fn push(&mut self, name: &[u8], at: usize) {
        let loose = self.is_loose(name);
        let object = match name {
            b"w:drawing" | b"w:pict" | b"w:object" | b"m:oMath" | b"m:oMathPara" => true,
            /* Around paragraphs, rows or runs it holds text. */
            b"mc:AlternateContent" => {
                let around = self.nearest(STRUCTURE, &[]);
                around.is_some_and(|at| self.open[at].kind == Kind::Run)
            }
            _ => loose,
        };
        self.open.push(Open {
            name: name.to_vec(),
            kind: kind(name),
            at,
            last: None,
            settled: None,
            content: self.out.len(),
            object,
            broken: loose,
            boxes: Vec::new(),
            words: Vec::new(),
        });
    }

    /// A paragraph or a table may stand next.
    fn room_for_block(&mut self) {
        while let Some(at) = self.nearest(STRUCTURE, &[]) {
            match self.open[at].kind {
                Kind::Paragraph | Kind::Run => self.close_down_to(at),
                Kind::Story | Kind::Cell => return self.close_down_to(self.with_wrappers(at)),
                Kind::Table => {
                    self.close_down_to(self.with_wrappers(at));
                    self.begin(b"w:tr");
                    return self.begin(b"w:tc");
                }
                _ => {
                    self.close_down_to(self.with_wrappers(at));
                    return self.begin(b"w:tc");
                }
            }
        }
        if self.open.first().is_some_and(|o| o.name == b"w:document") {
            self.close_down_to(1);
            self.begin(b"w:body");
        }
    }

    /// A row or a cell may stand next; `false`: there is no table for it.
    fn room_for_row(&mut self) -> bool {
        let Some(table) = self.nearest(&[Kind::Table], &[Kind::Story]) else {
            return false;
        };
        self.close_down_to(self.with_wrappers(table));
        true
    }

    fn room_for_cell(&mut self) -> bool {
        let Some(at) = self.nearest(&[Kind::Row, Kind::Table], &[Kind::Story]) else {
            return false;
        };
        self.close_down_to(self.with_wrappers(at));
        if self.open[at].kind == Kind::Table {
            self.begin(b"w:tr");
        }
        true
    }

    /// A run or its text is next. No drawing holds one but in a box, and a
    /// formula holds runs of its own: an object that is open here lost its end.
    fn leave_object(&mut self) {
        let Some(at) = self.object_around() else {
            return;
        };
        /* `<w:sdtContent>`, `<w:hyperlink>` in one. */
        let formula = self.open[at].name.starts_with(b"m:");
        let holds_runs = |o: &Open| formula && o.name.starts_with(b"w:");
        if self.open.last().is_none_or(|o| !holds_runs(o)) {
            self.close_down_to(at);
        }
    }

    fn room_for_run(&mut self) {
        let Some(at) = self.nearest(STRUCTURE, &[]) else {
            return;
        };
        let inside = &self.open[at + 1..];
        match self.open[at].kind {
            /* Ruby text and the like hold runs inside a run. */
            Kind::Run
                if inside
                    .iter()
                    .any(|o| o.kind != Kind::InRun && o.name != b"w:rPr") => {}
            Kind::Run => self.close_down_to(at),
            Kind::Paragraph => {
                if let Some(properties) = inside.iter().position(|o| o.name == b"w:pPr") {
                    self.close_down_to(at + 1 + properties);
                }
            }
            _ => {
                self.room_for_block();
                self.begin(b"w:p");
            }
        }
    }

    fn room_for_text(&mut self) {
        if self.open.last().is_some_and(|o| o.kind == Kind::InRun) {
            self.close(None);
        }
        /* `<mc:Fallback>` holds text, nothing else in an object does. */
        let in_reading = self.open.last().is_some_and(|o| o.kind == Kind::Wrapper);
        if !in_reading && self.nearest(STRUCTURE, &[]) < self.object_around() {
            self.leave_object();
        }
        match self.nearest(STRUCTURE, &[]) {
            None => {}
            Some(run) if self.open[run].kind == Kind::Run => {
                let mut inside = self.open[run + 1..].iter();
                if let Some(properties) = inside.position(|o| o.name == b"w:rPr") {
                    self.close_down_to(run + 1 + properties);
                }
            }
            Some(_) => {
                self.room_for_run();
                self.begin(b"w:r");
            }
        }
    }

    /// The element `name` is next, in no object: one that is an object stands
    /// in a run, a formula beside the runs.
    fn room_for_object(&mut self, name: &[u8]) {
        let around = self.nearest(STRUCTURE, &[]).map(|at| self.open[at].kind);
        let in_run = around == Some(Kind::Run);
        match name {
            b"w:drawing" | b"w:pict" | b"w:object" => self.room_for_text(),
            b"mc:AlternateContent" if in_run => self.room_for_text(),
            b"m:oMath" | b"m:oMathPara" if in_run => self.room_for_run(),
            _ => {}
        }
    }

    /// One reading of a choice is next. A choice that lost its start gets
    /// another one, in front of its first reading; `false`: the tag of an older
    /// reading that is left of a choice stays out, its content stands alone.
    fn room_for_reading(&mut self, name: &[u8]) -> bool {
        let Some(at) = self.nearest(STRUCTURE, &[]) else {
            return true;
        };
        let mut inside = self.open[at + 1..].iter();
        if inside.any(|o| o.name == b"mc:AlternateContent") {
            return true;
        }
        let first = name == b"mc:Choice";
        if first {
            self.begin(b"mc:AlternateContent");
        }
        first
    }

    /// Whether the innermost element is a choice that has a reading: what is
    /// none stands behind its lost end.
    fn has_readings(&self) -> bool {
        let choice = self.open.last();
        let Some(choice) = choice.filter(|o| o.name == b"mc:AlternateContent") else {
            return false;
        };
        let inside = &self.out[choice.content..];
        let last = inside.iter().rposition(|&b| b == b'<').unwrap_or(0);
        let readings = [&b"</mc:Choice"[..], b"</mc:Fallback", b"<mc:Fallback"];
        readings.iter().any(|tag| inside[last..].starts_with(tag))
    }

    /// `e` is next, in no object. A setting, or what holds settings, gets the
    /// elements around it that lost their start; what is no setting stands behind
    /// the lost end of a `<w:pPr>`.
    fn room_for_setting(&mut self, e: &BytesStart<'_>, empty: bool) {
        let name = e.name();
        let name = name.as_ref();
        if !name.starts_with(b"w:") {
            return;
        }
        while let Some(open) = self.open.last() {
            let Some(around) = SETTINGS.iter().find(|s| s.holder == open.name) else {
                break;
            };
            /* The mark of a paragraph is inserted or deleted. */
            let tracked = matches!(name, b"w:ins" | b"w:del" | b"w:moveFrom" | b"w:moveTo");
            let is_mark = || {
                self.open
                    .iter()
                    .rev()
                    .nth(1)
                    .is_some_and(|o| o.name == b"w:pPr")
            };
            if around.hold(e) || (tracked && is_mark()) {
                return;
            }
            /* That mark and a section have settings of their own in a `<w:pPr>`. */
            let own = |s: &&Settings| matches!(s.of, Kind::Run | Kind::Story) && s.hold(e);
            if around.of == Kind::Paragraph
                && let Some(own) = SETTINGS.iter().find(own)
            {
                return self.begin(own.holder);
            }
            if around.know(name) {
                return;
            }
            self.close(None);
        }
        /* `<w:ins>` around rows is no setting of a row. */
        if kind(name) == Kind::Wrapper && !empty {
            return;
        }
        let Some(at) = self.nearest(STRUCTURE, &[]) else {
            return;
        };
        let open = &self.open[at];
        let of = open.kind;
        if !self.open[at + 1..].iter().all(Open::stands_around) {
            return;
        }
        if of != Kind::Story && self.open.len() == at + 1 && !open.has_content() {
            for (i, own) in Settings::of(of) {
                if name == own.holder && open.settled != Some(i) {
                    return;
                }
                if own.hold(e) && open.settled < Some(i) {
                    return self.begin(own.holder);
                }
            }
        }
        let inside: &[Kind] = match of {
            Kind::Story | Kind::Cell => &[Kind::Paragraph, Kind::Table],
            Kind::Table => &[Kind::Row],
            Kind::Row => &[Kind::Cell],
            Kind::Paragraph => &[Kind::Run],
            _ => &[],
        };
        let is_of = |s: &Settings| s.hold(e) || name == s.holder;
        let mut lost = inside.iter().flat_map(|kind| Settings::of(*kind));
        let lost = lost.find(|(_, s)| is_of(s));
        /* One more of the same kind, whose start is lost with the end of this. */
        let next = || {
            Settings::of(of).find(|(_, s)| is_of(s) && (of != Kind::Story || open.name == s.name))
        };
        let Some((_, lost)) = lost.or_else(next) else {
            return;
        };
        match lost.of {
            Kind::Story => {
                self.close_down_to(at + 1);
                return self.begin(lost.holder);
            }
            Kind::Row => _ = self.room_for_row(),
            Kind::Cell => _ = self.room_for_cell(),
            Kind::Run => self.room_for_run(),
            _ => {
                if of == Kind::Table {
                    self.close_down_to(at);
                }
                self.room_for_block();
            }
        }
        self.begin(lost.name);
        if lost.hold(e) {
            self.begin(lost.holder);
        }
    }

    fn room_for_section(&mut self) {
        /* A paragraph that lost its `<w:pPr>`, not the one in front of the end. */
        let fresh = |o: &Open| o.name == b"w:p" && !o.has_content() && o.settled.is_none();
        if self.lost_start && self.open.last().is_some_and(fresh) {
            self.begin(b"w:pPr");
        }
        let there = [&b"w:pPr"[..], b"w:body", b"w:sectPrChange"];
        if self
            .open
            .last()
            .is_none_or(|o| !there.contains(&o.name.as_slice()))
        {
            /* That of the body, whatever lost its end in front of it. */
            match self.open.iter().position(|o| o.name == b"w:body") {
                Some(body) => self.close_down_to(body + 1),
                None => self.room_for_block(),
            }
        }
    }

    /// `false`: the elements stand too deep to go on.
    fn start(&mut self, e: &BytesStart<'_>, raw: &[u8], empty: bool) -> bool {
        let name = e.name();
        let name = name.as_ref();
        let Some(tag) = usable_tag(e, raw, empty) else {
            self.breaks_objects();
            self.lost_start = !empty;
            return true;
        };
        let mut attributes = e.attributes();
        if matches!(tag, Cow::Owned(_)) || attributes.with_checks(false).any(|a| a.is_err()) {
            /* An attribute is gone, or goes when the part is read. */
            self.breaks_objects();
        }
        let reading = matches!(name, b"mc:Choice" | b"mc:Fallback");
        if !reading && self.has_readings() {
            self.close(None);
        }
        if empty && self.is_loose(name) {
            self.lost_object = true;
            return true;
        }
        let is_open = |name: &[u8]| self.open.iter().any(|o| o.name == name);
        let fits = match kind(name) {
            /* A second document or body goes on in the first one. */
            _ if matches!(name, b"w:body" | b"w:document") => !is_open(name),
            Kind::Paragraph | Kind::Table => {
                self.room_for_block();
                true
            }
            Kind::Row => self.room_for_row(),
            Kind::Cell => self.room_for_cell(),
            Kind::Run => {
                self.leave_object();
                self.room_for_run();
                true
            }
            Kind::InRun => {
                self.room_for_text();
                true
            }
            _ if name == b"w:sectPr" => {
                self.room_for_section();
                true
            }
            _ => {
                if self.object_around().is_none() {
                    self.room_for_object(name);
                    self.room_for_setting(e, empty);
                }
                let fits = !reading || self.room_for_reading(name);
                /* Nothing stands beside the root. */
                fits && (!self.rooted || !self.open.is_empty())
            }
        };
        self.lost_start = false;
        if !fits {
            return true;
        }
        if self.open.len() >= self.max_depth {
            return false;
        }
        self.rooted = true;
        let at = self.out.len();
        self.out.extend_from_slice(&tag);
        if empty {
            self.closed(kind(name), None, name);
        } else {
            self.push(name, at);
        }
        true
    }

    /// An end tag closes the innermost element of its name, and all in it. The
    /// ends of the body and of the root are written last: what stands behind
    /// them is not lost.
    fn end(&mut self, name: &[u8], raw: &[u8]) {
        let first = self.open.first().is_some_and(|o| o.name == name);
        if first || name == b"w:body" {
            return;
        }
        /* A paragraph of the text around a box does not end inside the box. */
        let walls: &[Kind] = match kind(name) {
            Kind::Paragraph | Kind::Run | Kind::InRun => &[Kind::Story, Kind::Cell],
            Kind::Other if name.starts_with(b"w:") => &[Kind::Story, Kind::Cell],
            _ => &[],
        };
        let found = self.open.iter().rposition(|o| o.name == name);
        let Some(at) = found else {
            if is_xml_name(name) {
                /* Its start is lost. */
                self.breaks_objects();
            }
            return;
        };
        if self.open[at + 1..].iter().any(|o| walls.contains(&o.kind)) {
            return;
        }
        self.close_down_to(at + 1);
        self.close(Some(raw));
    }

    /// Whether the innermost element is one of the text that holds none itself.
    fn holds_no_text(&self) -> bool {
        let is_one = |o: &Open| {
            STRUCTURE.contains(&o.kind)
                || o.stands_around()
                || SETTINGS.iter().any(|s| s.holder == o.name)
        };
        self.object_around().is_none() && self.open.last().is_some_and(is_one)
    }

    /// `text` stands where none can: words of a run or a paragraph whose `<w:t>` is
    /// lost, or what is left of a tag (`;w:t>words`), which goes.
    fn loose_words(&mut self, text: &[u8]) {
        let from = text.iter().rposition(|&b| b == b'>').map_or(0, |at| at + 1);
        let words = &text[from..];
        let around = self.nearest(STRUCTURE, &[]).map(|at| self.open[at].kind);
        if words.iter().all(u8::is_ascii_whitespace)
            || !matches!(around, Some(Kind::Run | Kind::Paragraph))
        {
            return;
        }
        self.room_for_text();
        let at = self.out.len();
        self.out.extend_from_slice(b"<w:t xml:space=\"preserve\">");
        self.push(b"w:t", at);
        self.out.extend_from_slice(words);
    }

    fn other(&mut self, event: &Event<'_>, raw: &[u8], last: bool) {
        let written = match event {
            /* The text the part breaks off in: half a character is none. */
            Event::Text(_) if last => whole_characters(raw),
            Event::Text(_) | Event::CData(_) | Event::Comment(_) | Event::PI(_) => raw,
            Event::Decl(_) if self.out.is_empty() => raw,
            _ => return,
        };
        /* `;v:rect/>` is a tag that lost its beginning. */
        let holds_text = |o: &Open| o.kind == Kind::InRun || o.name == b"m:t";
        let in_text = self.open.last().is_some_and(holds_text);
        if !in_text && matches!(event, Event::Text(_)) && written.contains(&b'>') {
            self.breaks_objects();
        }
        let blank = written.iter().all(u8::is_ascii_whitespace);
        if matches!(event, Event::Text(_)) && !blank && self.holds_no_text() {
            return self.loose_words(written);
        }
        if !self.open.is_empty() || blank || matches!(event, Event::Decl(_)) {
            self.out.extend_from_slice(written);
        }
    }
}

/// `raw`, without the attributes whose names are none; `None` for a tag whose
/// own name is none.
fn usable_tag<'r>(e: &BytesStart<'_>, raw: &'r [u8], empty: bool) -> Option<Cow<'r, [u8]>> {
    if !is_xml_name(e.name().as_ref()) {
        return None;
    }
    if first_invalid_name(e).is_none() {
        return Some(Cow::Borrowed(raw));
    }
    let tag = tag_with(e, empty, |key, value| {
        is_xml_name(key).then_some(Cow::Borrowed(value))
    });
    Some(Cow::Owned(tag))
}

/// The tag `e` with the value `each` gives for an attribute `(key, value)`,
/// markup in it escaped; without the attributes it gives none for.
pub(crate) fn tag_with(
    e: &BytesStart<'_>,
    empty: bool,
    mut each: impl for<'v> FnMut(&'v [u8], &'v [u8]) -> Option<Cow<'v, [u8]>>,
) -> Vec<u8> {
    let mut tag = [b"<", e.name().as_ref()].concat();
    for a in e.attributes().flatten() {
        if let Some(value) = each(a.key.as_ref(), &a.value) {
            tag.push(b' ');
            tag.extend_from_slice(a.key.as_ref());
            tag.extend_from_slice(b"=\"");
            for &b in value.iter() {
                match b {
                    b'"' => tag.extend_from_slice(b"&quot;"),
                    b => tag.push(b),
                }
            }
            tag.push(b'"');
        }
    }
    tag.extend_from_slice(if empty { b"/>" } else { b">" });
    tag
}

/// `text` without the beginning of a character or of a reference (`&am`) at
/// its end.
fn whole_characters(text: &[u8]) -> &[u8] {
    let text = match std::str::from_utf8(text) {
        Err(e) if e.error_len().is_none() => &text[..e.valid_up_to()],
        _ => text,
    };
    let tail = text.len().saturating_sub(12);
    match text[tail..].iter().rposition(|b| matches!(b, b'&' | b';')) {
        Some(at) if text[tail + at] == b'&' => &text[..tail + at],
        _ => text,
    }
}

/// Where a piece of markup stands.
#[derive(Clone, Copy)]
pub(crate) struct Place {
    /// Nothing follows.
    pub(crate) last: bool,
    /// What stood in front of it cannot be read.
    pub(crate) behind_a_gap: bool,
}

/// Every piece of markup of `body` in order, `(event, its bytes, its place)`,
/// until `each` answers `false`. Behind a `<` that opens nothing readable it
/// goes on with the next one.
pub(crate) fn walk(body: &[u8], mut each: impl FnMut(&Event<'_>, &[u8], Place) -> bool) {
    let mut from = 0;
    let mut behind_a_gap = false;
    for _ in 0..MAX_STARTS {
        let part = &body[from..];
        let mut reader = Reader::from_reader(part);
        let config = reader.config_mut();
        config.trim_text(false);
        config.check_end_names = false;
        config.check_comments = false;
        config.allow_unmatched_ends = true;
        let mut prev = 0;
        while let Ok(event) = reader.read_event() {
            if matches!(event, Event::Eof) {
                return;
            }
            let pos = reader.buffer_position() as usize;
            let place = Place {
                last: pos == part.len(),
                behind_a_gap: std::mem::take(&mut behind_a_gap),
            };
            if !each(&event, &part[prev..pos], place) {
                return;
            }
            prev = pos;
        }
        behind_a_gap = true;
        from += prev + 1;
        match body
            .get(from..)
            .and_then(|b| b.iter().position(|&b| b == b'<'))
        {
            Some(next) => from += next,
            None => return,
        }
    }
}

/// A part whose markup is closed.
pub(crate) struct Mended {
    pub(crate) xml: Vec<u8>,
    /// A picture, a shape, a chart or a formula was not whole and went.
    pub(crate) lost_object: bool,
}

/// The part `xml` as markup the readers take; `None` when no element of it can
/// be read.
pub(crate) fn mended(xml: &[u8], max_depth: usize) -> Option<Mended> {
    let body = readable_text(xml);
    let mut mender = Mender {
        out: Vec::with_capacity(body.len() + 64),
        open: Vec::new(),
        max_depth,
        rooted: false,
        lost_start: false,
        lost_object: false,
    };
    walk(&body, |event, raw, place| {
        if place.behind_a_gap {
            mender.breaks_objects();
        }
        match event {
            Event::Start(e) => return mender.start(e, raw, false),
            Event::Empty(e) => return mender.start(e, raw, true),
            Event::End(e) => mender.end(e.name().as_ref(), raw),
            other => mender.other(other, raw, place.last),
        }
        true
    });
    mender.close_down_to(0);
    mender.rooted.then_some(Mended {
        xml: mender.out,
        lost_object: mender.lost_object,
    })
}

/// A main part that holds the words of `xml` and nothing else, a paragraph for
/// each of its paragraphs: the last resort for one no reader takes. `None`
/// when there are no words.
pub(crate) fn words_only(xml: &[u8]) -> Option<Vec<u8>> {
    let mut out = br#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>"#
        .to_vec();
    let mut run: Vec<u8> = Vec::new();
    let mut in_text = false;
    let mut found = false;
    let mut paragraph = |run: &mut Vec<u8>| {
        if !run.is_empty() {
            out.extend_from_slice(b"<w:p><w:r>");
            out.append(run);
            out.extend_from_slice(b"</w:r></w:p>");
        }
    };
    walk(&readable_text(xml), |event, raw, place| {
        match event {
            Event::Start(e) | Event::Empty(e) => match e.local_name().as_ref() {
                b"p" => paragraph(&mut run),
                b"t" => in_text = matches!(event, Event::Start(_)),
                b"tab" if !run.is_empty() => run.extend_from_slice(b"<w:tab/>"),
                b"br" | b"cr" if !run.is_empty() => run.extend_from_slice(b"<w:br/>"),
                _ => {}
            },
            Event::End(e) => match e.local_name().as_ref() {
                b"p" => paragraph(&mut run),
                b"t" => in_text = false,
                _ => {}
            },
            Event::Text(_) if in_text => {
                let text = if place.last {
                    whole_characters(raw)
                } else {
                    raw
                };
                found |= !text.is_empty();
                run.extend_from_slice(b"<w:t xml:space=\"preserve\">");
                run.extend_from_slice(text);
                run.extend_from_slice(b"</w:t>");
            }
            _ => {}
        }
        true
    });
    paragraph(&mut run);
    out.extend_from_slice(b"<w:sectPr/></w:body></w:document>");
    found.then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::opc::limits::{PackageLimits, read_package_entries};

    const HEAD: &str = "<w:document xmlns:w=\"urn:w\" xmlns:mc=\"urn:mc\" xmlns:wp=\"urn:wp\" xmlns:a=\"urn:a\" \
                        xmlns:pic=\"urn:pic\" xmlns:wps=\"urn:wps\" xmlns:v=\"urn:v\" xmlns:o=\"urn:o\" \
                        xmlns:r=\"urn:r\" xmlns:m=\"urn:m\"><w:body>";
    const TAIL: &str = "</w:body></w:document>";

    fn mend(inner: &str) -> String {
        mend_and_say(inner).0
    }

    /// The body, and whether an object went.
    fn mend_and_say(inner: &str) -> (String, bool) {
        let out = mended(format!("{HEAD}{inner}").as_bytes(), 256).expect("a root");
        let lost = out.lost_object;
        let out = String::from_utf8(out.xml).expect("utf-8");
        assert_eq!(crate::opc::well_formed::defects(out.as_bytes()), None);
        let body = out.strip_prefix(HEAD).and_then(|s| s.strip_suffix(TAIL));
        (body.unwrap_or_else(|| panic!("{out}")).to_string(), lost)
    }

    /// Issue #1422: a drawing lacks a child it cannot be without wherever it
    /// breaks off, and a save writes its bytes as they are.
    #[test]
    fn half_an_object_goes_as_a_whole() {
        const IN_FRONT: &str = "<w:p><w:r><w:t>a</w:t></w:r>";
        let picture = "<wp:inline><wp:extent cx=\"1\" cy=\"1\"/><wp:docPr id=\"1\"/><a:graphic>\
                       <pic:pic><pic:spPr/></pic:pic></a:graphic></wp:inline>";
        let shape = "<mc:Choice Requires=\"wps\"><w:drawing><wps:txbx><w:txbxContent><w:p><w:r>\
                     <w:t>b</w:t></w:r></w:p></w:txbxContent></wps:txbx><wps:bodyPr/></w:drawing>\
                     </mc:Choice><mc:Fallback><w:pict><v:rect/></w:pict></mc:Fallback>";
        let part = "<m:f><m:num><m:r><m:t>1</m:t></m:r></m:num><m:den/></m:f>";
        for (name, inside, run) in [
            ("w:drawing", picture, true),
            ("w:pict", "<v:shape><v:textbox/></v:shape>", true),
            ("w:object", "<v:shape/><o:OLEObject r:id=\"r\"/>", true),
            ("mc:AlternateContent", shape, true),
            ("m:oMath", part, false),
        ] {
            let (open, close) = if run { ("<w:r>", "</w:r>") } else { ("", "") };
            let whole = format!("{IN_FRONT}{open}<{name}>{inside}</{name}>{close}</w:p>");
            let (kept, lost) = mend_and_say(&format!("{whole}{TAIL}"));
            assert_eq!((kept.as_str(), lost), (&*whole, false), "{name}");

            /* Wherever it breaks off: all of it, or nothing but the text of its
            box as far as that came, behind the paragraph. */
            let from = IN_FRONT.len() + open.len();
            let to = from + format!("<{name}>{inside}").len();
            let gone = format!("{IN_FRONT}{open}{close}</w:p>");
            for cut in from + 1..to {
                let (left, lost) = mend_and_say(&whole[..cut]);
                if !left.contains(&format!("<{name}>")) {
                    let text = left.strip_prefix(&gone).expect(&left);
                    let texts = text.matches("<w:p>").count();
                    assert!(texts <= usize::from(inside.contains("<w:t>")), "{left}");
                    assert!(text.is_empty() || text.starts_with("<w:p><w:r>"), "{left}");
                    let begun = cut >= from + name.len() + 2;
                    assert_eq!(lost, begun, "{cut}: {left}");
                    continue;
                }
                /* What broke off between two of its children is whole. */
                let end = left.find(&format!("</{name}>")).expect("an end");
                assert_eq!(left[..end], whole[..end], "{name} at {cut}");
                assert!(inside.contains(&whole[from..end][name.len() + 2..]) && !lost);
            }
        }
        /* One tag of it is damaged: the text behind it stays. */
        let line = format!(
            "{IN_FRONT}<w:r><w:drawing>{picture}</w:drawing></w:r><w:r><w:t>c</w:t></w:r></w:p>"
        );
        let hit = line.replacen("<wp:docPr", "<wp;docPr", 1);
        assert_eq!(
            mend_and_say(&format!("{hit}{TAIL}")),
            (
                format!("{IN_FRONT}<w:r></w:r><w:r><w:t>c</w:t></w:r></w:p>"),
                true
            )
        );
    }

    /// An object can lose a part and still be closed: a tag, an attribute, its
    /// own start. Word opens none of them.
    #[test]
    fn an_object_that_lost_a_tag_goes_and_the_text_beside_it_stays() {
        let inline = "<wp:inline><wp:extent cx=\"1\" cy=\"1\"/><wp:docPr id=\"1\"/><a:graphic>\
                      <pic:pic><pic:spPr/></pic:pic></a:graphic></wp:inline>";
        let line = |object: &str| {
            format!(
                "<w:p><w:r><w:t>a</w:t></w:r><w:r>{object}</w:r><w:r><w:t>c</w:t></w:r></w:p>{TAIL}"
            )
        };
        let whole = line(&format!("<w:drawing>{inline}</w:drawing>"));
        let without = line("").strip_suffix(TAIL).expect("a tail").to_string();
        for (part, damaged) in [
            ("cx=", "c;x="),
            /* The quote that is gone hides the tag up to the end. */
            ("cx=\"1\"", "cx=\"1"),
            ("cx=\"1\"", "cx=;\"1\""),
            ("<wp:docPr", "<!p:docPr"),
            ("<wp:docPr", ";wp:docPr"),
            ("<wp:inline>", ";wp:inline>"),
            ("<wp:inline>", ""),
            ("<w:drawing>", "<w;drawing>"),
            ("<w:drawing><wp:inline><wp:extent", "<w;"),
            ("<w:drawing><wp:inline>", ""),
            /* The end of the object and of its run are gone. */
            ("</a:graphic></wp:inline></w:drawing></w:r>", ""),
        ] {
            assert!(whole.contains(part), "{part}");
            let hit = whole.replacen(part, damaged, 1);
            assert_eq!(
                mend_and_say(&hit),
                (without.clone(), true),
                "{part} -> {damaged}"
            );
        }
        for shape in ["<v:shape/>", "<w:pict><v:shape/></w:pict>"] {
            let lost = shape.starts_with("<v:");
            let (left, said) = mend_and_say(&line(shape));
            assert_eq!((left.contains("<v:shape/>"), said), (!lost, lost), "{left}");
        }
        assert_eq!(
            mend_and_say("<w:p><w:r><w:drawing>\n  "),
            ("<w:p><w:r></w:r></w:p>".to_string(), true),
            "nothing but white space is nothing"
        );
        /* Only end tags are gone: all of it is there. */
        let open = whole.replacen("</w:drawing></w:r>", "", 1);
        let sound = whole.strip_suffix(TAIL).expect("a tail").to_string();
        assert_eq!(mend_and_say(&open), (sound, false));
    }

    /// The frame around two readings: another one for a lost start, and where
    /// its end is lost the text behind it is not in it.
    #[test]
    fn a_choice_that_lost_a_tag_is_whole_again() {
        let readings = "<mc:Choice Requires=\"wps\"><w:drawing><wp:inline/></w:drawing></mc:Choice>\
                        <mc:Fallback><w:pict><v:rect/></w:pict></mc:Fallback>";
        let whole =
            format!("<w:p><w:r><mc:AlternateContent>{readings}</mc:AlternateContent></w:r></w:p>");
        for tag in ["<mc:AlternateContent>", "</mc:AlternateContent>"] {
            let hit = whole.replacen(tag, &tag.replace(':', ";"), 1);
            assert_eq!(
                mend_and_say(&format!("{hit}{TAIL}")),
                (whole.clone(), false),
                "{tag}"
            );
        }
        /* Its first reading is lost: the older one is a shape like any other. */
        let start = "<mc:AlternateContent><mc:Choice Requires=\"wps\">";
        let hit = whole.replacen(start, "", 1);
        let drawings = "<w:drawing><wp:inline/></w:drawing><w:pict><v:rect/></w:pict>";
        assert_eq!(
            mend_and_say(&format!("{hit}{TAIL}")),
            (format!("<w:p><w:r>{drawings}</w:r></w:p>"), false)
        );
        let hit = whole.replacen("<mc:Choice", "<mc;Choice", 1);
        assert_eq!(
            mend_and_say(&format!("{hit}{TAIL}")),
            ("<w:p><w:r></w:r></w:p>".to_string(), true)
        );
        let around = "<mc:AlternateContent><mc:Choice><w:p/></mc:Choice></mc:AlternateContent>\
                      <w:p><w:r><w:t>b</w:t></w:r></w:p>";
        let hit = around.replacen("</mc:A", "</mc;A", 1);
        assert_eq!(
            mend_and_say(&format!("{hit}{TAIL}")),
            (around.to_string(), false)
        );
    }

    /// An object is whole, and a tag beside it is lost: it stands in a run, a
    /// formula beside the runs, and no text stands in it.
    #[test]
    fn an_object_stands_where_it_can_be_read() {
        let picture = "<w:drawing><wp:inline/></w:drawing>";
        let formula = "<m:oMath><m:r><m:t>1</m:t></m:r></m:oMath>";
        let text = "<w:r><w:t>b</w:t></w:r>";
        for (hit, mended) in [
            (
                format!("<w:p>{picture}</w:r>{text}</w:p>"),
                format!("<w:p><w:r>{picture}</w:r>{text}</w:p>"),
            ),
            (
                format!("{picture}</w:r>{text}</w:p>"),
                format!("<w:p><w:r>{picture}</w:r>{text}</w:p>"),
            ),
            (
                format!("<w:p><w:r><w:rPr><w:b/>{picture}</w:r></w:p>"),
                format!("<w:p><w:r><w:rPr><w:b/></w:rPr>{picture}</w:r></w:p>"),
            ),
            (
                "<w:p><w:r><w:rPr><w:b/><w:t>b</w:t></w:r></w:p>".to_string(),
                "<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>b</w:t></w:r></w:p>".to_string(),
            ),
            (
                format!("<w:p><w:r><w:t>a{formula}{text}</w:p>"),
                format!("<w:p><w:r><w:t>a</w:t></w:r>{formula}{text}</w:p>"),
            ),
            (
                format!(
                    "<w:p>{}<w:t>b</w:t></w:r></w:p>",
                    &formula[..formula.len() - 10]
                ),
                format!("<w:p>{formula}{text}</w:p>"),
            ),
            (
                format!(
                    "<w:p><w:r>{}<w:t>b</w:t></w:r></w:p>",
                    &picture[..picture.len() - 12]
                ),
                format!("<w:p><w:r>{picture}<w:t>b</w:t></w:r></w:p>"),
            ),
        ] {
            assert_eq!(
                mend_and_say(&format!("{hit}{TAIL}")),
                (mended, false),
                "{hit}"
            );
        }
        /* A letter of the older reading is no object that lost its end. */
        let emoji = "<w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"w16se\"/><mc:Fallback>\
                     <w:t>☺</w:t></mc:Fallback></mc:AlternateContent></w:r></w:p>";
        assert_eq!(
            mend_and_say(&format!("{emoji}{TAIL}")),
            (emoji.to_string(), false)
        );
    }

    /// Where the end of a box is lost the rest of the document stands in the
    /// box: the box goes, and not one word with it.
    #[test]
    fn the_text_behind_a_box_without_an_end_stays() {
        let text = |t: &str| format!("<w:p><w:r><w:t>{t}</w:t></w:r></w:p>");
        let section = "<w:sectPr><w:pgSz w:w=\"1\"/></w:sectPr>";
        let rest = format!("{}{}", text("b"), text("c"));
        let boxed = |fallback: &str| {
            format!(
                "<w:p><w:r><mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><wps:txbx>\
                 <w:txbxContent>{}</w:txbxContent></wps:txbx></w:drawing></mc:Choice>{fallback}",
                text("a"),
            )
        };
        let ends = "</w:txbxContent></wps:txbx></w:drawing></mc:Choice>";
        let gone = "<w:p><w:r></w:r></w:p>";
        let open = boxed("").replacen(ends, "", 1);
        assert_eq!(
            mend_and_say(&format!("{open}{rest}{section}{TAIL}")),
            (format!("{gone}{}{rest}{section}", text("a")), true)
        );
        /* In a cell it is the text of the cell. */
        let cell = |inside: &str| format!("<w:tbl><w:tr><w:tc>{inside}</w:tc></w:tr></w:tbl>");
        assert_eq!(
            mend_and_say(&format!("<w:tbl><w:tr><w:tc>{open}{rest}{section}{TAIL}")),
            (
                format!("{}{section}", cell(&format!("{gone}{}{rest}", text("a")))),
                true
            )
        );
        /* The older reading of the box says the same: once is enough. */
        let twice = boxed(&format!(
            "<mc:Fallback><w:pict><w:txbxContent>{}</w:txbxContent></w:pict><v;rect/></mc:Fallback>\
             </mc:AlternateContent></w:r></w:p>",
            text("a"),
        ));
        assert_eq!(
            mend_and_say(&format!("{twice}{rest}{TAIL}")),
            (format!("{gone}{}{rest}", text("a")), true)
        );
    }

    /// The text of a box is mended as any other; around paragraphs a choice
    /// between two readings holds text and stays.
    #[test]
    fn a_box_whose_text_is_mended_stays() {
        let boxed = |text: &str| {
            format!("<w:p><w:r><w:pict><w:txbxContent>{text}</w:txbxContent></w:pict></w:r></w:p>")
        };
        let broken = boxed("<w:p><w:r><w:t>a</w:p>");
        let whole = boxed("<w:p><w:r><w:t>a</w:t></w:r></w:p>");
        assert_eq!(mend_and_say(&format!("{broken}{TAIL}")), (whole, false));
        assert_eq!(
            mend_and_say("<mc:AlternateContent><mc:Choice><w:p><w:r><w:t>a"),
            (
                "<mc:AlternateContent><mc:Choice><w:p><w:r><w:t>a</w:t></w:r></w:p></mc:Choice>\
                 </mc:AlternateContent>"
                    .to_string(),
                false
            )
        );
    }

    #[test]
    fn sound_markup_stays_as_it_is() {
        let sound = "<w:p w:rsidR=\"1\"><w:pPr><w:sectPr/></w:pPr><w:r><w:rPr><w:b/></w:rPr><w:t>a</w:t>\
                     <w:br/><w:t xml:space=\"preserve\"> b</w:t></w:r></w:p><w:sdt><w:sdtPr/><w:sdtContent>\
                     <w:tbl><w:tblPr/><w:tr><w:tc><w:tcPr/><w:p/></w:tc></w:tr></w:tbl></w:sdtContent>\
                     </w:sdt><w:p/><w:sectPr><w:pgSz w:w=\"1\"/></w:sectPr>";
        assert_eq!(mend(&format!("{sound}{TAIL}")), sound);
    }

    #[test]
    fn a_part_that_breaks_off_ends_where_it_breaks() {
        for (cut, mended) in [
            (
                "<w:p><w:r><w:t>Hello wor",
                "<w:p><w:r><w:t>Hello wor</w:t></w:r></w:p>",
            ),
            (
                "<w:p><w:r><w:t>a &am",
                "<w:p><w:r><w:t>a </w:t></w:r></w:p>",
            ),
            ("<w:p/><w:p w:rsidR=\"00", "<w:p/>"),
            (
                "<w:tbl><w:tblPr/><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:tcPr>",
                "<w:tbl><w:tblPr/><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p></w:tc><w:tc><w:tcPr>\
                 </w:tcPr><w:p/></w:tc></w:tr></w:tbl><w:p/>",
            ),
            ("<w:p/><w:tbl><w:tblPr/><w:tr><w:trPr>", "<w:p/>"),
        ] {
            assert_eq!(mend(cut), mended, "{cut}");
        }
        /* Half a letter: ب is two bytes. */
        let cut = [HEAD.as_bytes(), b"<w:p><w:r><w:t>\xD8\xA8\xD8"].concat();
        let out = String::from_utf8(mended(&cut, 256).unwrap().xml).expect("utf-8");
        assert!(out.contains("<w:t>\u{628}</w:t>"), "{out}");
    }

    #[test]
    fn tags_that_do_not_belong_together_keep_every_word() {
        for (broken, mended) in [
            /* An end tag is missing, one is too many. */
            (
                "<w:p><w:r><w:t>a</w:p><w:p><w:r><w:t>b</w:t></w:r></w:r></w:p>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>",
            ),
            /* A paragraph in a paragraph. */
            (
                "<w:p><w:r><w:t>a</w:t></w:r><w:p><w:r><w:t>b</w:t></w:r></w:p></w:p>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:r><w:t>b</w:t></w:r></w:p>",
            ),
            /* Text without its run and its paragraph. */
            (
                "<w:t>a</w:t><w:p/>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p/>",
            ),
            /* The end of a cell and its row is missing. */
            (
                "<w:tbl><w:tr><w:tc><w:p/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
                "<w:tbl><w:tr><w:tc><w:p/></w:tc></w:tr><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
            ),
            /* A row whose table is gone gives its text to the page. */
            (
                "<w:tr><w:tc><w:p><w:r><w:t>a</w:t></w:r></w:p></w:tc></w:tr></w:tbl>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p>",
            ),
            /* A name that is none. */
            (
                "<w:p><w;r></w;r><w:r a;=\"1\" b=\"2\"/></w:p>",
                "<w:p><w:r b=\"2\"/></w:p>",
            ),
        ] {
            assert_eq!(mend(&format!("{broken}{TAIL}")), mended, "{broken}");
        }
    }

    /// Every sound part of the test documents comes out as it went in, but for a
    /// byte order mark, white space and the paragraph Word wants behind a table in
    /// a cell.
    #[test]
    fn sound_documents_stay_as_they_are() {
        let said = |xml: &[u8]| -> Vec<u8> {
            let xml = xml.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(xml);
            let said = xml.iter().filter(|b| !b.is_ascii_whitespace());
            let said = String::from_utf8(said.copied().collect()).expect("UTF-8");
            said.replace("<w:p/>", "").into_bytes()
        };
        let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
        let mut parts = 0;
        for file in std::fs::read_dir(folder).expect("a folder") {
            let path = file.expect("a file").path();
            if path.extension().is_none_or(|e| e != "docx") {
                continue;
            }
            let bytes = std::fs::read(&path).expect("a file");
            for (name, data) in
                read_package_entries(&bytes, &PackageLimits::DEFAULT).expect("a package")
            {
                if !name.starts_with("word/") || !name.ends_with(".xml") {
                    continue;
                }
                parts += 1;
                let (was, is) = (said(&data), mended(&data, 4096).expect("text"));
                let is = said(&is.xml);
                let at = was.iter().zip(&is).position(|(a, b)| a != b);
                let at = at.unwrap_or(was.len().min(is.len()));
                let near = |x: &[u8]| {
                    let x = &x[at.saturating_sub(80)..(at + 80).min(x.len())];
                    String::from_utf8_lossy(x).into_owned()
                };
                assert!(was == is, "{path:?} {name}\n{}\n{}", near(&was), near(&is));
            }
        }
        assert!(parts > 150, "{parts}");
    }

    /// A setting stands in its `<w:pPr>`, or Word refuses the file: one that lost
    /// it, or the start of its paragraph, run, table, row or cell, has it again.
    #[test]
    fn settings_whose_start_is_lost_are_no_loose_ones() {
        let cell = |settings: &str, text: &str| {
            format!(
                "<w:tc><w:tcPr>{settings}</w:tcPr><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:tc>"
            )
        };
        let whole = format!(
            "<w:p><w:pPr><w:keepNext/><w:tabs><w:tab w:val=\"left\"/></w:tabs><w:bidi/>\
             <w:spacing w:before=\"2\"/><w:jc w:val=\"center\"/><w:rPr><w:b/><w:sz w:val=\"2\"/></w:rPr>\
             </w:pPr><w:hyperlink w:anchor=\"a\"><w:r><w:rPr><w:u/></w:rPr><w:t>l</w:t></w:r></w:hyperlink><w:r><w:rPr><w:b/><w:spacing w:val=\"2\"/></w:rPr><w:t>a</w:t></w:r><w:r><w:rPr>\
             <w:i/></w:rPr><w:t>b</w:t></w:r></w:p>\
             <w:tbl><w:tblPr><w:tblW w:w=\"0\"/><w:jc w:val=\"center\"/></w:tblPr><w:tblGrid>\
             <w:gridCol w:w=\"1\"/></w:tblGrid><w:tr><w:tblPrEx><w:tblBorders/></w:tblPrEx><w:trPr>\
             <w:cantSplit/><w:jc w:val=\"end\"/></w:trPr>{}{}</w:tr></w:tbl>\
             <w:p><w:pPr><w:sectPr><w:pgSz w:w=\"1\"/><w:cols w:num=\"2\"/></w:sectPr></w:pPr></w:p>\
             <w:p><w:r><w:t>c</w:t></w:r></w:p>\
             <w:sectPr><w:headerReference r:id=\"r\"/><w:pgSz w:w=\"1\"/><w:bidi/></w:sectPr>",
            cell("<w:tcW w:w=\"1\"/><w:shd w:fill=\"F\"/>", "x"),
            cell("<w:tcW w:w=\"2\"/>", "y"),
        );
        assert_eq!(mend(&format!("{whole}{TAIL}")), whole);
        let mut hits = 0;
        for tag in [
            "<w:p>",
            "<w:pPr>",
            "<w:r>",
            "<w:rPr>",
            "<w:t>",
            "<w:tbl>",
            "<w:tblPr>",
            "<w:tblGrid>",
            "<w:tblPrEx>",
            "<w:tr>",
            "<w:trPr>",
            "<w:tc>",
            "<w:tcPr>",
            "<w:sectPr>",
        ] {
            for (at, _) in whole.match_indices(tag) {
                hits += 1;
                /* The first letter of the name, the bracket, the whole tag. */
                for lost in [
                    tag.replacen(':', ";", 1),
                    tag.replacen('<', ";", 1),
                    String::new(),
                ] {
                    let hit = format!("{}{lost}{}{TAIL}", &whole[..at], &whole[at + tag.len()..]);
                    let mended = mend(&hit).replace(" xml:space=\"preserve\"", "");
                    /* `<w:p>` in front of nothing but a section is that of the body;
                    a paragraph without settings joins the one before it. */
                    let rest = &whole[at..];
                    let section = rest.starts_with("<w:pPr><w:sectPr>") && !lost.contains(";p");
                    if section || (tag == "<w:p>" && !rest.starts_with("<w:p><w:pPr>")) {
                        continue;
                    }
                    assert_eq!(mended, whole, "{lost:?} for {tag} at {at}");
                }
            }
        }
        assert!(hits > 25, "{hits}");
    }

    /// What is no setting stands behind the lost end of a `<w:pPr>`, a tag that lost
    /// its bracket is no word, and words that lost theirs are.
    #[test]
    fn a_lost_end_or_bracket_leaves_nothing_loose() {
        for (hit, mended) in [
            (
                "<w:p><w:pPr><w:jc/><w:bookmarkStart w:id=\"1\"/><w:r><w:t>a</w:t></w:r></w:p>",
                "<w:p><w:pPr><w:jc/></w:pPr><w:bookmarkStart w:id=\"1\"/><w:r><w:t>a</w:t></w:r></w:p>",
            ),
            (
                "<w:tbl><w:tblPr><w:tblW/><w:tblGrid/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
                "<w:tbl><w:tblPr><w:tblW/></w:tblPr><w:tblGrid/><w:tr><w:tc><w:p/></w:tc></w:tr></w:tbl><w:p/>",
            ),
            (
                "<w:p><w:r><w:rPr><w:b/><w:tab/><w:t>a</w:t></w:r></w:p>",
                "<w:p><w:r><w:rPr><w:b/></w:rPr><w:tab/><w:t>a</w:t></w:r></w:p>",
            ),
            /* The end of a paragraph and the start of the next one. */
            (
                "<w:p><w:r><w:t>a</w:t></w:r><w:keepNext/></w:pPr><w:r><w:t>b</w:t></w:r></w:p>",
                "<w:p><w:r><w:t>a</w:t></w:r></w:p><w:p><w:pPr><w:keepNext/></w:pPr><w:r><w:t>b</w:t></w:r></w:p>",
            ),
            (
                "<w:p>;w:jc w:val=\"center\"/><w:r>;w:t>a</w:t></w:r>w:r><w:r>b</w:t></w:r></w:p>",
                "<w:p><w:r><w:t xml:space=\"preserve\">a</w:t></w:r><w:r><w:t xml:space=\"preserve\">b</w:t></w:r></w:p>",
            ),
            /* The settings of a content control are not those of a run. */
            (
                "<w:p><w:sdt><w:sdtPr><w:rPr><w:b/></w:rPr><w:alias/></w:sdtPr><w:sdtContent>\
                 <w:r><w:t>a</w:t></w:r></w:sdtContent></w:sdt></w:p><w;p/>",
                "<w:p><w:sdt><w:sdtPr><w:rPr><w:b/></w:rPr><w:alias/></w:sdtPr><w:sdtContent>\
                 <w:r><w:t>a</w:t></w:r></w:sdtContent></w:sdt></w:p>",
            ),
        ] {
            assert_eq!(mend(&format!("{hit}{TAIL}")), mended, "{hit}");
        }
    }

    #[test]
    fn what_stands_behind_the_end_is_not_lost() {
        let twice = format!("<w:p/>{TAIL}{HEAD}<w:p><w:r><w:t>b</w:t></w:r></w:p>{TAIL}");
        assert_eq!(mend(&twice), "<w:p/><w:p><w:r><w:t>b</w:t></w:r></w:p>");
    }

    #[test]
    fn the_end_of_a_box_is_not_the_end_of_the_text_around_it() {
        let boxed = "<w:p><w:r><w:pict><w:box><w:txbxContent></w:p><w:p/></w:txbxContent>\
                     </w:box></w:pict></w:r></w:p>";
        assert_eq!(
            mend(&format!("{boxed}{TAIL}")),
            boxed.replacen("</w:p>", "", 1)
        );
    }

    #[test]
    fn no_element_is_no_part() {
        assert!(mended(b"", 256).is_none());
        assert!(mended(b"\x00\x01 nothing", 256).is_none());
        assert_eq!(words_only(b"<w:document><w:body><w:p/>"), None);
    }

    #[test]
    fn hostile_markup_ends() {
        let started = std::time::Instant::now();
        let deep = format!("{HEAD}{}", "<w:sdt>".repeat(200_000));
        assert!(mended(deep.as_bytes(), 256).is_some());
        let unreadable = format!("{HEAD}{}", "<!--".repeat(500_000));
        assert!(mended(unreadable.as_bytes(), 256).is_some());
        assert!(started.elapsed().as_secs() < 60);
    }

    #[test]
    fn the_words_alone_are_paragraphs() {
        let xml = "<x:document><x:body><x:p><x:r><x:t>a &amp; b</x:t><x:tab/></x:r><x:tbl><x:p><x:t>c</x:t>";
        let out = String::from_utf8(words_only(xml.as_bytes()).expect("words")).expect("utf-8");
        assert_eq!(crate::opc::well_formed::defects(out.as_bytes()), None);
        for text in [
            "preserve\">a &amp; b</w:t><w:tab/></w:r></w:p><w:p>",
            ">c</w:t></w:r></w:p>",
        ] {
            assert!(out.contains(text), "{out}");
        }
    }
}
