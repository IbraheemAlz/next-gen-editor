//! Issue #1277 — the comments on text that is cut or copied go where it is
//! pasted.
//!
//! The copy that never leaves the page names them at the two ends of their
//! text: the number of each and a fingerprint of what it says. The words of a
//! comment are not in it, and they are never read from markup: the document
//! that is pasted into looks its own comment up, and a name it does not know
//! brings nothing.
//!
//! On its way through a slice, the markup and the pasted blocks a name is a
//! [`SourceMarker`] without bytes ([`is_name`]); the marks a file has always
//! have some.

use crate::content_control::hash;
use crate::envelope::Enveloped;
use crate::html::{HtmlTarget, PastePlace, push_attr};
use crate::html_tags::attr;
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, CommentAnchor, CommentAnchorKind, CommentDef,
    CommentRange, DocumentTree, LogicalPos, Paragraph, RangeTarget, SourceMarker, SourceMarkup,
    TableCell, TableRow, for_each_paragraph_nested, mutate_paragraph_in_top,
};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The end of a comment's text an element stands at: which end, the number,
/// the fingerprint.
const COMMENT: &str = "data-nge-comment";

/// Whether `mk` is the name of a comment that is on its way.
pub(crate) fn is_name(mk: &SourceMarker) -> bool {
    mk.comment.is_some() && mk.xml.is_empty()
}

/// The names in `p`.
fn names(p: &Paragraph) -> impl Iterator<Item = (u32, CommentAnchor)> + '_ {
    let markers = p.source_markup.iter().flat_map(|m| &m.markers);
    let names = markers.filter(|mk| is_name(mk));
    names.filter_map(|mk| Some((mk.at, mk.comment?)))
}

/// Whether nothing is left of the markup but the length of its text.
fn says_nothing(markup: &SourceMarkup) -> bool {
    let empty = SourceMarkup {
        text_len: markup.text_len,
        ..SourceMarkup::default()
    };
    *markup == empty
}

impl CommentDef {
    /// Tells this comment from every other one a document could have under its
    /// number.
    fn fingerprint(&self) -> u64 {
        let mut all = Vec::new();
        for part in [&self.author, &self.date]
            .into_iter()
            .chain(&self.paragraphs)
        {
            all.extend_from_slice(part.as_bytes());
            /* No text has this byte. */
            all.push(0xff);
        }
        hash(&all)
    }
}

impl CommentRange {
    fn on_text(&self) -> bool {
        self.start != self.end
    }
}

/// What the markup of `p`, a paragraph of `source`, says of the comments on
/// it, by place.
pub(crate) fn places(p: &Paragraph, source: Option<&DocumentTree>) -> Vec<(u32, String)> {
    let written = names(p).filter_map(|(at, CommentAnchor { kind, id })| {
        let said = source?.comment_defs.get(&id)?.fingerprint();
        let end = match kind {
            CommentAnchorKind::RangeStart => "start",
            CommentAnchorKind::RangeEnd => "end",
            CommentAnchorKind::Reference => return None,
        };
        let mut element = String::from("<span");
        push_attr(&mut element, COMMENT, &format!("{end} {id} {said:016x}"));
        element.push_str("></span>");
        Some((at, element))
    });
    written.collect()
}

impl HtmlTarget<'_> {
    /// The text may bring comments of the document it is pasted into.
    pub fn taking_comments(mut self, takes: bool) -> Self {
        self.comments = takes.then(HashSet::new);
        self
    }

    /// The end of a comment's text that the element of the tag `body` stands
    /// at. Each is asked for once, so what is read is bounded by the comments
    /// the document has.
    pub(crate) fn named_comment(&mut self, body: &str) -> Option<CommentAnchor> {
        if !body.contains(COMMENT) || self.place != PastePlace::Body {
            return None;
        }
        let doc = self.document()?;
        let read = self.comments.as_mut()?;
        let says = attr(body, COMMENT)?;
        let mut words = says.split_ascii_whitespace();
        let kind = match words.next()? {
            "start" => CommentAnchorKind::RangeStart,
            "end" => CommentAnchorKind::RangeEnd,
            _ => return None,
        };
        let id: u32 = words.next()?.parse().ok()?;
        let said = u64::from_str_radix(words.next()?, 16).ok()?;
        let known = doc.comment_defs.get(&id)?;
        let first = read.insert((id, kind == CommentAnchorKind::RangeStart));
        (first && known.fingerprint() == said).then_some(CommentAnchor { kind, id })
    }
}

impl Paragraph {
    /// Put the name of a comment at `at`.
    pub(crate) fn name_comment(&mut self, at: u32, comment: CommentAnchor) {
        self.add_marker(SourceMarker {
            at,
            comment: Some(comment),
            ..SourceMarker::default()
        });
    }
}

/// The number in the tag of a mark.
fn number_in(tag: &str) -> Option<u32> {
    let (_, id) = tag.split_once("w:id=\"")?;
    id.split_once('"')?.0.trim().parse().ok()
}

/// The comment `xml`, markup between two paragraphs, is a mark of.
fn marked_by(xml: &[u8]) -> Option<u32> {
    let mark = std::str::from_utf8(xml).ok()?.trim();
    let mark = mark.strip_prefix("<w:commentRange")?;
    number_in(mark).filter(|_| !mark.contains('<'))
}

/// The marks of the comments that are asked about: in a line, and between
/// blocks.
struct Marks<'a>(&'a dyn Fn(u32) -> bool);

impl Marks<'_> {
    fn in_line(&self, mk: &SourceMarker) -> bool {
        mk.comment.is_some_and(|c| (self.0)(c.id))
    }

    fn between(&self, f: &BodyFragment) -> bool {
        match f {
            BodyFragment::Verbatim { xml } => marked_by(xml).is_some_and(self.0),
            _ => false,
        }
    }

    fn are_around(&self, markup: Option<&BodyPassthrough>) -> bool {
        let fragments = markup.map(|b| b.before.iter().chain(&b.after));
        fragments.into_iter().flatten().any(|f| self.between(f))
    }

    fn are_on(&self, p: &Paragraph) -> bool {
        let mut markers = p.source_markup.iter().flat_map(|m| &m.markers);
        markers.any(|mk| self.in_line(mk))
    }

    /// Whether the bytes a paragraph or a table was read from have one. A mark
    /// without a number may be any.
    fn are_in_bytes(&self, source_xml: Option<&[u8]>) -> bool {
        const MARK: &[u8] = b"<w:comment";
        let xml = source_xml.unwrap_or_default();
        let mut tags = xml.windows(MARK.len()).enumerate().filter(|t| t.1 == MARK);
        tags.any(|(at, _)| {
            let tag = xml[at..].split(|b| *b == b'>').next();
            let number = tag.and_then(|tag| number_in(std::str::from_utf8(tag).ok()?));
            number.is_none_or(self.0)
        })
    }

    /// Whether one is in `block` or around it. Between the rows and the cells
    /// of a table there are some too.
    fn are_in(&self, block: &Block) -> bool {
        let in_cell = |cell: &TableCell| {
            let markup = cell.source_markup.as_deref();
            self.are_around(markup.and_then(|m| m.body_xml.as_deref()))
                || cell.blocks.iter().any(|b| self.are_in(b))
        };
        let in_row =
            |row: &TableRow| self.are_around(row.envelope()) || row.cells.iter().any(in_cell);
        self.are_around(block.body_xml())
            || match block {
                Block::Paragraph(p) => self.are_on(p),
                Block::Table(t) => t.rows.iter().any(in_row),
            }
    }

    fn drop_around(&self, markup: &mut Option<Box<BodyPassthrough>>) -> bool {
        let found = self.are_around(markup.as_deref());
        if let Some(around) = markup.as_deref_mut().filter(|_| found) {
            around.before.retain(|f| !self.between(f));
            around.after.retain(|f| !self.between(f));
            if around.is_empty() {
                *markup = None;
            }
        }
        found
    }

    /// Take them out of `block` and away from around it: whether there were
    /// any. Whose own bytes have one is written anew.
    fn drop_in(&self, block: &mut Block) -> bool {
        let around = self.drop_around(block.body_xml_mut());
        let inside = match block {
            Block::Paragraph(p) => {
                let inside = self.are_on(p) || self.are_in_bytes(p.source_xml.as_deref());
                if inside {
                    if let Some(markup) = p.source_markup.as_deref_mut() {
                        markup.markers.retain(|mk| !self.in_line(mk));
                    }
                    if p.source_markup.as_deref().is_some_and(says_nothing) {
                        p.source_markup = None;
                    }
                    (p.dirty, p.source_xml) = (true, None);
                }
                inside
            }
            Block::Table(t) => {
                let mut inside = self.are_in_bytes(t.source_xml.as_deref());
                for row in t.rows.iter_mut() {
                    let markup = row.source_markup.as_deref_mut();
                    inside |= markup.is_some_and(|m| self.drop_around(&mut m.body_xml));
                    for cell in &mut row.cells {
                        let markup = cell.source_markup.as_deref_mut();
                        inside |= markup.is_some_and(|m| self.drop_around(&mut m.body_xml));
                        for block in &mut cell.blocks {
                            inside |= self.drop_in(block);
                        }
                    }
                }
                if inside {
                    (t.dirty, t.source_xml) = (true, None);
                }
                inside
            }
        };
        around || inside
    }
}

/// `blocks` are for a file of their own, where nothing says what the comments
/// on them are: their marks stay behind, or that file refers to comments it
/// does not have.
pub(crate) fn name_no_comments(blocks: &mut [Block]) {
    let any = |_: u32| true;
    for block in blocks {
        Marks(&any).drop_in(block);
    }
}

impl DocumentTree {
    /// The blocks of `targets` as they stay in the page
    /// ([`Self::slice_with_hidden`]), with the names of the comments all of
    /// whose text is among them. `None`: there is no such comment.
    pub fn slice_with_comments(&self, targets: &[RangeTarget]) -> Option<Vec<Block>> {
        let named = self.with_names_in(targets)?;
        let mut whole = named.slice(targets, named.hidden_text().shown(true));
        crate::control_copy::drop_controls_around_all(&mut whole);
        Some(whole)
    }

    fn with_names_in(&self, targets: &[RangeTarget]) -> Option<Self> {
        if self.comment_ranges.is_empty() {
            return None;
        }
        let place: HashMap<&BlockPath, usize> = targets.iter().map(|t| &t.path).zip(0..).collect();
        let reached = |pos: &LogicalPos| {
            let i = *place.get(&pos.path)?;
            let t = &targets[i];
            (t.lo <= pos.offset && pos.offset <= t.hi).then_some(i)
        };
        let len = |t: &RangeTarget| {
            let p = self.paragraph_at_path(&t.path);
            p.map_or(0, |p| p.text.len() as u32)
        };
        let lens: Vec<u32> = targets.iter().map(len).collect();
        let mut out = None;
        for range in self.comment_ranges.iter().filter(|r| r.on_text()) {
            /* Its answers go where it goes. */
            if !self.begins_a_thread(range.id) {
                continue;
            }
            let (Some(a), Some(b)) = (reached(&range.start), reached(&range.end)) else {
                continue;
            };
            /* An empty line has no text for a name to stand at. */
            let with_text = |i: &usize| lens[*i] > 0;
            let (Some(from), Some(to)) = ((a..=b).find(with_text), (a..=b).rfind(with_text)) else {
                continue;
            };
            let start = if from == a { range.start.offset } else { 0 };
            let end = if to == b { range.end.offset } else { lens[to] };
            let out: &mut Self = out.get_or_insert_with(|| self.clone());
            for (i, at, kind) in [
                (from, start, CommentAnchorKind::RangeStart),
                (to, end, CommentAnchorKind::RangeEnd),
            ] {
                let comment = CommentAnchor { kind, id: range.id };
                let name = |p: &mut Paragraph| p.name_comment(at, comment);
                let _ = mutate_paragraph_in_top(&mut out.blocks, &targets[i].path, name);
            }
        }
        out
    }

    /// Whether `id` is a comment and no answer to one.
    fn begins_a_thread(&self, id: u32) -> bool {
        let known = |id| self.comment_defs.contains_key(&id);
        let def = self.comment_defs.get(&id);
        def.is_some_and(|def| !def.parent_id.is_some_and(known))
    }

    /// The comments that are on text.
    fn comments_on_text(&self) -> HashSet<u32> {
        let ranges = self.comment_ranges.iter().filter(|r| r.on_text());
        ranges.map(|r| r.id).collect()
    }

    /// The text of a copy was put in here: its names become comments. One
    /// whose own text is gone was cut with it and comes along, thread and all;
    /// any other stays where it is, and the pasted text gets one of its own
    /// that says the same. So it is in review mode, where the text that was cut
    /// is still there, struck.
    pub fn with_pasted_comments(mut self) -> Self {
        let mut found: Vec<(u32, [Option<LogicalPos>; 2])> = Vec::new();
        let mut index: HashMap<u32, usize> = HashMap::new();
        let mut named = Vec::new();
        for_each_paragraph_nested(&self.blocks, &mut |path, p| {
            let mut any = false;
            for (at, comment) in names(p) {
                any = true;
                let i = *index.entry(comment.id).or_insert_with(|| {
                    found.push((comment.id, [None, None]));
                    found.len() - 1
                });
                let end = usize::from(comment.kind == CommentAnchorKind::RangeEnd);
                found[i].1[end] = Some(LogicalPos::new(path.clone(), at));
            }
            if any {
                named.push(path);
            }
        });
        for path in &named {
            let _ = mutate_paragraph_in_top(&mut self.blocks, path, |p| {
                if let Some(markup) = p.source_markup.as_deref_mut() {
                    markup.markers.retain(|mk| !is_name(mk));
                }
                if p.source_markup.as_deref().is_some_and(says_nothing) {
                    p.source_markup = None;
                }
            });
        }
        let threads = Threads::of(&self);
        let standing = self.comments_on_text();
        let mut moved = HashSet::new();
        for (id, ends) in found {
            let [Some(start), Some(end)] = ends else {
                continue;
            };
            let place = CommentRange { id, start, end };
            if !place.on_text() {
                continue;
            }
            let thread = threads.from(id);
            if standing.contains(&id) {
                self.copy_thread(&thread, &place);
            } else {
                self.move_thread(&thread, &place);
                moved.extend(thread);
            }
        }
        self.drop_marks_of(&moved);
        self
    }

    /// The comments of `thread` are on the text of `place` from now on.
    fn move_thread(&mut self, thread: &[u32], place: &CommentRange) {
        for &id in thread {
            let moved = CommentRange {
                id,
                ..place.clone()
            };
            match self.comment_ranges.iter_mut().find(|r| r.id == id) {
                Some(range) => *range = moved,
                None => self.comment_ranges.push(moved),
            }
        }
    }

    /// The text of `place` gets comments that say what those of `thread` do.
    fn copy_thread(&mut self, thread: &[u32], place: &CommentRange) {
        let mut copies: HashMap<u32, u32> = HashMap::new();
        for old in thread {
            let Some(def) = self.comment_defs.get(old).cloned() else {
                continue;
            };
            let id = self.next_comment_id();
            copies.insert(*old, id);
            let parent_id = def
                .parent_id
                .and_then(|parent| copies.get(&parent).copied());
            let copy = CommentDef {
                parent_id,
                edited: false,
                ..def
            };
            self.comment_defs.insert(id, copy);
            self.comment_ranges.push(CommentRange {
                id,
                ..place.clone()
            });
        }
    }

    /// The marks the file has of the comments `ids` say where they were.
    fn drop_marks_of(&mut self, ids: &HashSet<u32>) {
        if ids.is_empty() {
            return;
        }
        let asked = |id: u32| ids.contains(&id);
        let theirs = Marks(&asked);
        let marked = self.blocks.iter().enumerate();
        let marked = marked.filter(|(_, block)| theirs.are_in(block));
        let marked: Vec<usize> = marked.map(|(i, _)| i).collect();
        for i in marked {
            if let Some(block) = self.blocks.get_mut(i) {
                theirs.drop_in(block);
            }
        }
    }

    /// The text the comment `id` is on.
    fn words_under(&self, id: u32) -> String {
        let range = self.comment_ranges.iter().find(|r| r.id == id);
        range.map_or_else(String::new, |r| {
            self.text_range(r.start.clone(), r.end.clone())
        })
    }

    /// Text that is moved in review mode stands there twice until that is
    /// decided, and so does its comment. Where a decision takes all the text
    /// of one away, which was there `before`, the other one says the same of
    /// the same words, and one is left: the older of the two, on the text that
    /// is left. Two that were answered differently meanwhile both stay.
    pub(crate) fn without_doubled_comments(mut self, before: &Self) -> Self {
        if before.comment_ranges.len() < 2 {
            return self;
        }
        let there = self.comments_on_text();
        let lost = before.comments_on_text();
        let lost: HashSet<u32> = lost.difference(&there).copied().collect();
        if lost.is_empty() {
            return self;
        }
        let threads = Threads::of(&self);
        let mut same: BTreeMap<Vec<(u64, bool)>, Vec<u32>> = BTreeMap::new();
        for &id in self.comment_defs.keys() {
            if self.begins_a_thread(id) {
                let thread = threads.from(id).into_iter();
                let thread = thread.filter_map(|id| self.comment_defs.get(&id));
                let says = thread.map(|def| (def.fingerprint(), def.resolved));
                same.entry(says.collect()).or_default().push(id);
            }
        }
        let mut twins: BTreeMap<(u32, String), Vec<u32>> = BTreeMap::new();
        for ids in same.into_values().filter(|ids| ids.len() > 1) {
            if ids.iter().any(|id| lost.contains(id)) {
                for id in &ids {
                    let key = (ids[0], before.words_under(*id));
                    twins.entry(key).or_default().push(*id);
                }
            }
        }
        let (mut gone, mut moved) = (Vec::new(), HashSet::new());
        for mut ids in twins.into_values() {
            crate::sort::natural(&mut ids);
            let stands = |id: &&u32| !lost.contains(id);
            let mut older = false;
            for id in &ids {
                if stands(&id) {
                    older = true;
                    continue;
                }
                if older {
                    gone.push(*id);
                    continue;
                }
                older = true;
                let younger = ids.iter().find(stands);
                let place = younger.and_then(|id| {
                    let mut ranges = self.comment_ranges.iter();
                    ranges.find(|r| r.id == *id).cloned()
                });
                if let Some(place) = place {
                    let thread = threads.from(*id);
                    self.move_thread(&thread, &place);
                    moved.extend(thread);
                    gone.push(place.id);
                }
            }
        }
        self.drop_marks_of(&moved);
        match gone.is_empty() {
            true => self,
            false => self.delete_comments(&gone),
        }
    }
}

/// Which comments answer which.
struct Threads(HashMap<u32, Vec<u32>>);

impl Threads {
    fn of(doc: &DocumentTree) -> Self {
        let mut answers: HashMap<u32, Vec<u32>> = HashMap::new();
        for (id, def) in doc.comment_defs.iter() {
            if let Some(parent) = def.parent_id {
                answers.entry(parent).or_default().push(*id);
            }
        }
        for ids in answers.values_mut() {
            crate::sort::natural(ids);
        }
        Self(answers)
    }

    /// The comment `id` and its answers, each behind the one it answers.
    fn from(&self, id: u32) -> Vec<u32> {
        let (mut thread, mut seen) = (vec![id], HashSet::from([id]));
        let mut next = 0;
        while let Some(of) = thread.get(next) {
            let answers = self.0.get(of).into_iter().flatten().copied();
            let answers: Vec<u32> = answers.filter(|id| seen.insert(*id)).collect();
            thread.extend(answers);
            next += 1;
        }
        thread
    }
}

#[cfg(test)]
#[path = "comment_copy_tests.rs"]
mod tests;
