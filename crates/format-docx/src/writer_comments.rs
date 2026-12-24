//! Issues #1180 / #1181 / #386 / #385 / #1141 / #282 — what a save writes of
//! the comments: `word/comments.xml`, `commentsExtended.xml` (who is resolved,
//! who answers whom), `commentsIds.xml`, `commentsExtensible.xml` and
//! `people.xml`.
//!
//! Each is the part the file came with, edited in place. [`plan`] reads it as
//! the reader does (`parts::comments`) and changes what differs from the
//! document: the paragraphs of a comment whose text was changed here, a
//! comment that was added or deleted, the row of one that was resolved,
//! reopened or answered. Every other byte stays, what this editor does not
//! know too, and nothing differs in a file that was only opened. A document
//! that has no such part gets it with its first comment.

use super::links::{self, LinkIds, PartRels};
use super::part_edit::{self, Child, Edit, PartLayout, open_up};
use super::{mint_root, push_escaped_attr, revision_ids, serialize_paragraph};
use crate::error::DocxError;
use crate::opc::archive::{DocxArchive, resolve_hyperlinks};
use crate::opc::well_formed;
use crate::parts::comments::{
    ExtendedRow, SourceComment, SourceParagraph, extended_rows, scan, sides,
};
use crate::parts::document::parse_document_xml_with_events;
use crate::parts::rels::parse_rels_xml;
use crate::parts::styles::StyleTable;
use crate::parts::table::reroot_in_body;
use crate::schema::NS_W;
use crate::schema::anchor_patch::{Op, diff_by};
use crate::schema::comment_anchors::anchors_in;
use crate::schema::drawing_places::{attr, with_attr, without_attr};
use crate::schema::grab_bag::NamespaceScope;
use crate::schema::personal_info::signature;
use crate::style_resolver::StyleResolver;
use engine::char_styles::CharacterStyles;
use engine::text_input::is_break;
use engine::{Block, CommentDef, DocumentTree, PageGeometry, Paragraph, RevisionKind, WordChange};
use std::borrow::Cow;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

const NS_MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const NS_W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
pub(super) const NS_W15: &str = "http://schemas.microsoft.com/office/word/2012/wordml";
const DECLARATION: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// More changed words than this in one paragraph, and it counts as new.
const MOST_CHANGES: usize = 512;

/// A part the package does not have, and how the main part names it.
pub(super) struct NewPart {
    pub name: String,
    pub bytes: Vec<u8>,
    pub rel_type: &'static str,
    pub content_type: &'static str,
}

/// The comments parts a save writes: in the place of the source's, and new.
#[derive(Default)]
pub(super) struct CommentParts {
    pub replaced: HashMap<String, Vec<u8>>,
    pub new: Vec<NewPart>,
}

/// The kinds of new parts: relationship and content type.
const COMMENTS: (&str, &str) = (
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml",
);
const EXTENDED: (&str, &str) = (
    "http://schemas.microsoft.com/office/2011/relationships/commentsExtended",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml",
);
const PEOPLE: (&str, &str) = (
    "http://schemas.microsoft.com/office/2011/relationships/people",
    "application/vnd.openxmlformats-officedocument.wordprocessingml.people+xml",
);

impl CommentParts {
    /// `bytes` as the part `name`, which the package has (`source`) or not.
    fn put(
        &mut self,
        name: &str,
        source: Option<&[u8]>,
        bytes: Vec<u8>,
        kind: (&'static str, &'static str),
    ) {
        match source {
            Some(old) if old == bytes => {}
            Some(_) => {
                self.replaced.insert(name.to_owned(), bytes);
            }
            None => self.new.push(NewPart {
                name: name.to_owned(),
                bytes,
                rel_type: kind.0,
                content_type: kind.1,
            }),
        }
    }
}

/// The part of a header, a footer or the notes: what the file has, and what
/// this save writes in its place.
pub(super) type StoryPart<'a> = (Option<&'a [u8]>, Option<&'a [u8]>);

/// Issues #1286 / #1431 — `doc` without the comments that went with the text
/// they were on, a deleted note's or text box's: a text of the opened file had
/// them ([`engine::CommentDef::placed`]), none of the document has them now,
/// and nothing this save writes in `stories` is marked with them. The answers
/// to them go along. Asked at the save, so that Undo brings all of it back; a
/// comment the file itself marks nowhere stays.
pub(super) fn with_their_text<'d>(
    doc: &'d DocumentTree,
    stories: &[StoryPart<'_>],
) -> Cow<'d, DocumentTree> {
    let marked = |xml: Option<&[u8]>| -> HashSet<u32> {
        let anchors = xml.map(anchors_in).unwrap_or_default();
        anchors.into_iter().map(|a| a.id).collect()
    };
    let mut nowhere: HashSet<u32> = doc.comment_defs.keys().copied().collect();
    for range in doc.comment_ranges.iter() {
        nowhere.remove(&range.id);
    }
    if nowhere.is_empty() {
        return Cow::Borrowed(doc);
    }
    for comment in doc.story_comments() {
        nowhere.remove(&comment.id);
    }
    for (source, written) in stories {
        for id in marked(written.or(*source)) {
            nowhere.remove(&id);
        }
    }
    let placed = |id: &u32| doc.comment_defs[id].placed;
    let mut gone: Vec<u32> = nowhere.iter().copied().filter(placed).collect();
    let mut asked = 0;
    while let Some(&parent) = gone.get(asked) {
        asked += 1;
        let answers = |id: &&u32| doc.comment_defs[*id].parent_id == Some(parent);
        let answers = nowhere.iter().filter(answers).copied();
        let new: Vec<u32> = answers.filter(|id| !gone.contains(id)).collect();
        gone.extend(new);
    }
    if gone.is_empty() {
        return Cow::Borrowed(doc);
    }
    let mut left = doc.clone();
    left.comment_defs.retain(|id, _| !gone.contains(id));
    left.deleted_comments.extend(gone);
    Cow::Owned(left)
}

/// The comments parts of `doc`, saved over the package of `archive`. A link
/// in a comment that is written anew gets its row in `rels`.
pub(super) fn plan(
    archive: &DocxArchive,
    doc: &DocumentTree,
    rels: &mut PartRels,
) -> Result<CommentParts, DocxError> {
    let names = &archive.part_names;
    let entries = &archive.other_entries;
    let part = |name: &str| {
        let found = entries.iter().find(|(n, _)| n == name);
        found.map(|(_, bytes)| bytes.as_slice())
    };
    let mut out = CommentParts::default();
    let source = part(&names.comments);
    if source.is_none() && doc.comment_defs.is_empty() {
        return Ok(out);
    }
    let base = match source {
        Some(bytes) => Cow::Borrowed(bytes),
        None => Cow::Owned(mint_root(empty_comments())),
    };
    /* A part under another root is no comments part: it stays. */
    let (Some(layout), Ok(found)) = (part_edit::scan(&base, b"w:comments"), scan(&base)) else {
        return Ok(out);
    };
    let extended = part(&names.comments_extended);
    let rows = extended
        .and_then(|x| extended_rows(x).ok())
        .unwrap_or_default();
    let mut file = Comments::new(doc, &base, &found, &rows, extended.is_some());
    if file.is_current() {
        return Ok(out);
    }
    for part in [Some(&*base), extended].into_iter().flatten() {
        file.mint.keep_clear_of(part);
    }

    let bytes = file.comments_part(&layout, &names.comments, entries, rels)?;
    out.put(&names.comments, source, bytes, COMMENTS);
    if let Some(bytes) = file.extended_part(extended) {
        out.put(&names.comments_extended, extended, bytes, EXTENDED);
    }
    let gone = file.gone_paragraphs();
    if !gone.is_empty() {
        let id = |tag: &str| attr(tag, "w16cid:paraId").is_some_and(|id| gone.contains(id));
        let ids = part(&names.comments_ids);
        if let Some((bytes, rows)) =
            ids.and_then(|x| without_rows(x, b"w16cid:commentsIds", b"w16cid:commentId", &id))
        {
            out.replaced.insert(names.comments_ids.clone(), bytes);
            let durable: HashSet<&str> = (rows.iter())
                .filter_map(|row| attr(row, "w16cid:durableId"))
                .collect();
            let id =
                |tag: &str| attr(tag, "w16cex:durableId").is_some_and(|id| durable.contains(id));
            let more = part(&names.comments_extensible);
            let (root, row) = (b"w16cex:commentsExtensible", b"w16cex:commentExtensible");
            if let Some((bytes, _)) = more.and_then(|x| without_rows(x, root, row, &id)) {
                out.replaced
                    .insert(names.comments_extensible.clone(), bytes);
            }
        }
    }
    let people = part(&names.people);
    if let Some(bytes) = file.people_part(people) {
        out.put(&names.people, people, bytes, PEOPLE);
    }
    Ok(out)
}

/// `word/comments.xml` with nothing in it. Its paragraphs carry `w14` ids,
/// which a reader that does not know them must be allowed to pass over.
fn empty_comments() -> Vec<u8> {
    format!(
        "{DECLARATION}<w:comments xmlns:w=\"{NS_W}\" xmlns:mc=\"{NS_MC}\" xmlns:w14=\"{NS_W14}\" mc:Ignorable=\"w14\"></w:comments>"
    )
    .into_bytes()
}

/// Paragraph ids no paragraph and no row has: eight hex digits, above zero
/// and below 0x80000000 ([MS-DOCX] 2.6.2.3).
#[derive(Default)]
struct Mint {
    taken: HashSet<String>,
    last: u32,
}

impl Mint {
    /// Never answer an id `xml` spells: every `…paraId` and `…textId` in it.
    fn keep_clear_of(&mut self, xml: &[u8]) {
        let xml = String::from_utf8_lossy(xml);
        for (start, quote) in [("Id=\"", '"'), ("Id='", '\'')] {
            let ids = xml.split(start).skip(1);
            let ids = ids.filter_map(|rest| rest.split(quote).next());
            self.taken.extend(ids.map(str::to_ascii_uppercase));
        }
    }

    fn id(&mut self) -> String {
        loop {
            self.last += 1;
            let id = format!("{:08X}", self.last);
            if self.taken.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// How a paragraph of a comment is written.
enum Written<'a> {
    /// The source's, at this position in the comment.
    Kept(usize),
    /// Written here, and what it says; in the place of the source's at the
    /// position, or behind the one before it.
    New(Option<usize>, Box<Paragraph>, &'a str),
}

/// The comments of a document, compared with those its file has.
struct Comments<'a> {
    doc: &'a DocumentTree,
    /// The part the file has, or an empty one.
    base: &'a [u8],
    found: &'a [SourceComment],
    rows: &'a [ExtendedRow],
    /// The file has a `commentsExtended.xml`.
    has_rows: bool,
    /// Where a comment is in `found`; of two with one id the later one, as in
    /// the reader.
    place: HashMap<u32, usize>,
    /// Its row in `rows`.
    row: HashMap<u32, usize>,
    /// The comments of the document the file has not, in the order of their
    /// ids.
    added: Vec<u32>,
    /// Those that are resolved, or answer another one, otherwise than the
    /// file says, and the added ones where each comment has a row.
    said: BTreeSet<u32>,
    /// The paragraph that stands for a comment in the other parts.
    named: HashMap<u32, String>,
    mint: Mint,
}

impl<'a> Comments<'a> {
    fn new(
        doc: &'a DocumentTree,
        base: &'a [u8],
        found: &'a [SourceComment],
        rows: &'a [ExtendedRow],
        has_rows: bool,
    ) -> Self {
        let numbered = || {
            found
                .iter()
                .enumerate()
                .filter_map(|(i, c)| Some((c.id?, i)))
        };
        let place: HashMap<u32, usize> = numbered().collect();
        let sides = sides(found, rows);
        let mut added: Vec<u32> = (doc.comment_defs.keys().copied())
            .filter(|id| !place.contains_key(id))
            .collect();
        engine::sort::natural(&mut added);
        let mut said = BTreeSet::new();
        for (id, def) in doc.comment_defs.iter() {
            let was = sides.get(id).map(|s| (s.resolved, s.parent));
            let now = (def.resolved, parent_in(doc, def));
            let has_a_row_elsewhere = has_rows && !place.contains_key(id);
            if now != was.unwrap_or_default() || has_a_row_elsewhere {
                said.insert(*id);
            }
        }
        Self {
            doc,
            base,
            found,
            rows,
            has_rows,
            place,
            row: sides.iter().map(|(id, s)| (*id, s.row)).collect(),
            added,
            said,
            named: HashMap::new(),
            mint: Mint::default(),
        }
    }

    /// The comments of the file that were deleted here.
    fn gone(&self) -> impl Iterator<Item = (usize, &'a SourceComment)> {
        let doc = self.doc;
        let gone =
            move |id: &u32| doc.deleted_comments.contains(id) && !doc.comment_defs.contains_key(id);
        let found = self.found.iter().enumerate();
        found.filter(move |(_, c)| c.id.as_ref().is_some_and(gone))
    }

    fn gone_paragraphs(&self) -> HashSet<&'a str> {
        self.gone().flat_map(|(_, c)| c.para_ids()).collect()
    }

    /// The comments whose text was changed here and is another one than the
    /// file's, with their lines.
    fn reworded(&self) -> Vec<(usize, Vec<String>)> {
        let mut out: Vec<(usize, Vec<String>)> = Vec::new();
        for (id, def) in self.doc.comment_defs.iter().filter(|(_, d)| d.edited) {
            let Some(&at) = self.place.get(id) else {
                continue;
            };
            let lines = def.lines();
            if !(self.found[at].paragraphs.iter().map(|p| &p.text)).eq(lines.iter()) {
                out.push((at, lines));
            }
        }
        out
    }

    /// The file says all of it already.
    fn is_current(&self) -> bool {
        self.added.is_empty()
            && self.said.is_empty()
            && self.gone().next().is_none()
            && self.reworded().is_empty()
    }

    /// Whether the comment is named by a row this save writes: its own, or
    /// that of an answer.
    fn needs_name(&self, id: u32) -> bool {
        let answers = |to: &u32| {
            self.doc
                .comment_defs
                .get(to)
                .and_then(|d| parent_in(self.doc, d))
        };
        self.said.contains(&id) || self.said.iter().any(|to| answers(to) == Some(id))
    }

    /// `word/comments.xml`: the changed paragraphs of the comments edited
    /// here, the deleted ones gone, the new ones behind the last.
    fn comments_part(
        &mut self,
        layout: &PartLayout,
        name: &str,
        entries: &[(String, Vec<u8>)],
        rels: &mut PartRels,
    ) -> Result<Vec<u8>, DocxError> {
        let targets = entries
            .iter()
            .find(|(n, _)| *n == super::hf_part_rels_name(name))
            .and_then(|(_, bytes)| parse_rels_xml(bytes).ok())
            .unwrap_or_default();
        /* Every link of the part gets its row in one go. */
        let reworded = self.reworded();
        let mut written: Vec<(usize, Vec<Written<'_>>)> = Vec::new();
        for (at, lines) in &reworded {
            let comment = &self.found[*at];
            written.push((
                *at,
                self.paragraphs(comment, lines, &layout.scope, &targets),
            ));
        }
        let blocks: Vec<Block> = (written.iter().flat_map(|(_, all)| all))
            .filter_map(|w| match w {
                Written::Kept(_) => None,
                Written::New(_, p, _) => Some(Block::Paragraph((**p).clone())),
            })
            .collect();
        let ids = rels.link_ids(name, &links::regenerated_links(&blocks, None), entries)?;

        /* A comment a row names must have a paragraph with an id. */
        let changed: HashSet<usize> = written.iter().map(|(at, _)| *at).collect();
        for (at, comment) in self.found.iter().enumerate() {
            if let Some(id) = comment.id
                && self.place.get(&id) == Some(&at)
                && !changed.contains(&at)
                && self.needs_name(id)
                && comment.para_ids().next_back().is_none()
            {
                let kept = (0..comment.paragraphs.len()).map(Written::Kept);
                written.push((at, kept.collect()));
            }
        }

        let mut edits: Vec<Edit> = Vec::new();
        for (at, _) in self.gone() {
            edits
                .extend(child_at(layout, &self.found[at]).map(|c| Edit::replace(c, String::new())));
        }
        for (at, paragraphs) in &written {
            let comment = &self.found[*at];
            if let Some(child) = child_at(layout, comment) {
                edits.push(Edit::replace(
                    child,
                    self.comment_xml(comment, paragraphs, &ids),
                ));
            }
        }
        let mut new = String::new();
        for id in self.added.clone() {
            new.push_str(&self.new_comment_xml(id));
        }
        if !new.is_empty() {
            edits.push(layout.insert_before(None, new));
        }
        for (id, at) in &self.place {
            if !self.named.contains_key(id) {
                let own = self.row.get(id).map(|&row| self.rows[row].para_id.as_str());
                let last = own.or_else(|| self.found[*at].para_ids().next_back());
                self.named.extend(last.map(|name| (*id, name.to_owned())));
            }
        }
        let bytes = layout.apply(self.base, edits);
        let bytes = bytes.unwrap_or_else(|| self.base.to_vec());
        Ok(if self.mint.last > 0 {
            knowing_w14(bytes)
        } else {
            bytes
        })
    }

    /// The paragraphs of `comment` once it says `lines`: those that say the
    /// same at its beginning and at its end stay, the others are matched one
    /// by one.
    fn paragraphs<'l>(
        &self,
        comment: &SourceComment,
        lines: &'l [String],
        scope: &NamespaceScope,
        targets: &HashMap<String, String>,
    ) -> Vec<Written<'l>> {
        let styles = &self.doc.char_styles;
        let old = &comment.paragraphs;
        let same = |(p, line): &(&SourceParagraph, &String)| p.text == **line;
        let head = old.iter().zip(lines).take_while(same).count();
        let most = old.len().min(lines.len()) - head;
        let tail = (old.iter().rev().zip(lines.iter().rev()))
            .take(most)
            .take_while(same)
            .count();
        let model = |i: usize| read(&self.base[old[i].start..old[i].end], scope, targets);
        let mut out: Vec<Written<'l>> = (0..head).map(Written::Kept).collect();
        let (old_end, new_end) = (old.len() - tail, lines.len() - tail);
        for (i, p) in old.iter().enumerate().take(old_end).skip(head) {
            /* What has no line any more goes, but for a paragraph that shows
            something else: that one loses its words. */
            let line = match lines.get(i) {
                Some(line) if i < new_end => line.as_str(),
                _ if p.stays => "",
                _ => continue,
            };
            let new = model(i).and_then(|m| reword(m, &p.text, line, styles));
            let new = new.unwrap_or_else(|| Paragraph::typed(line));
            out.push(Written::New(Some(i), Box::new(new), line));
        }
        /* The lines that are left are new paragraphs, each made as Enter in
        its neighbour makes one. */
        let mut before = out.iter().rev().find_map(|w| match w {
            Written::Kept(i) => model(*i),
            Written::New(_, p, _) => Some((**p).clone()),
        });
        if before.is_none() && old_end < old.len() {
            before = model(old_end);
        }
        for line in lines.iter().take(new_end).skip(old_end.max(head)) {
            let new = before.as_ref().and_then(|p| p.followed_by(line, styles));
            let new = new.unwrap_or_else(|| Paragraph::typed(line));
            before = Some(new.clone());
            out.push(Written::New(None, Box::new(new), line));
        }
        out.extend((old_end..old.len()).map(Written::Kept));
        out
    }

    /// `comment` of the source with `paragraphs` in it, its own element, its
    /// author and its date kept; the name the other parts know it by goes on
    /// its last paragraph.
    fn comment_xml(
        &mut self,
        comment: &SourceComment,
        paragraphs: &[Written<'_>],
        ids: &LinkIds,
    ) -> String {
        let source = |from: usize, to: usize| String::from_utf8_lossy(&self.base[from..to]);
        let old = &comment.paragraphs;
        let last = old.last().and_then(|p| p.para_id.as_deref());
        let row = comment.id.and_then(|id| self.row.get(&id));
        let name = row.map(|&row| self.rows[row].para_id.as_str());
        let name = name.or(last).map(str::to_owned);

        let mut all: Vec<(Option<usize>, String)> = (paragraphs.iter())
            .map(|w| match w {
                Written::Kept(i) => (Some(*i), source(old[*i].start, old[*i].end).into_owned()),
                Written::New(from, p, line) => {
                    let xml = paragraph_xml(p, ids);
                    let xml = if says(&xml, line) {
                        xml
                    } else {
                        typed_xml(line)
                    };
                    (*from, xml)
                }
            })
            .collect();
        if all.is_empty() {
            all.push((None, typed_xml("")));
        }
        let id_of = |xml: &str| attr(&xml[..start_tag_end(xml)], "w14:paraId").map(str::to_owned);
        /* The name: on the paragraph that has it, or else on the last one,
        and always on the last one where the source has it there. */
        let ends = all.len() - 1;
        let holder = all
            .iter()
            .position(|(_, xml)| name.is_some() && id_of(xml) == name);
        match (&name, holder) {
            (Some(name), Some(at)) if at != ends && last == Some(name.as_str()) => {
                self.name_paragraph(&mut all[at].1, None);
                self.name_paragraph(&mut all[ends].1, Some(name));
            }
            (Some(name), None) => self.name_paragraph(&mut all[ends].1, Some(name)),
            _ => {}
        }
        let needed = comment.id.is_some_and(|id| self.needs_name(id));
        for (at, (from, xml)) in all.iter_mut().enumerate() {
            if id_of(xml).is_none() && (from.is_none() || needed && at == ends) {
                self.name_paragraph(xml, None);
            }
        }
        if let Some(id) = comment.id {
            let name = name.or_else(|| id_of(&all[ends].1));
            self.named.extend(name.map(|name| (id, name)));
        }

        /* What stands between the paragraphs stays where it was. */
        let element = source(comment.start, comment.end).into_owned();
        let Some(first) = old.first() else {
            let inside: String = all.into_iter().map(|(_, xml)| xml).collect();
            let tag = &element[..start_tag_end(&element)];
            return match tag.ends_with("/>") {
                true => open_up(tag, &inside),
                false => format!("{tag}{inside}{}", &element[tag.len()..]),
            };
        };
        let mut out = source(comment.start, first.start).into_owned();
        let mut at = 0;
        for (from, xml) in all {
            if let Some(i) = from {
                for passed in at..i {
                    out.push_str(&source(old[passed].end, old[passed + 1].start));
                }
                at = i;
            }
            out.push_str(&xml);
        }
        for passed in at..old.len() - 1 {
            out.push_str(&source(old[passed].end, old[passed + 1].start));
        }
        out.push_str(&source(old[old.len() - 1].end, comment.end));
        out
    }

    /// Give the paragraph `xml` the id `name`, or one of its own.
    fn name_paragraph(&mut self, xml: &mut String, name: Option<&str>) {
        let end = start_tag_end(xml);
        let own = name.map_or_else(|| self.mint.id(), str::to_owned);
        let mut tag = with_attr(&xml[..end], "w14:paraId", &own);
        if attr(&tag, "w14:textId").is_none() {
            tag = with_attr(&tag, "w14:textId", &self.mint.id());
        }
        xml.replace_range(..end, &tag);
    }

    /// The element of a comment made here: its date only where it has one
    /// (issue #1211: an empty one is no date).
    fn new_comment_xml(&mut self, id: u32) -> String {
        let def = &self.doc.comment_defs[&id];
        let (author, date) = signature(&def.author, &def.date);
        let mut xml = format!("<w:comment w:id=\"{id}\" w:author=\"");
        push_escaped_attr(author, &mut xml);
        if !date.is_empty() {
            xml.push_str("\" w:date=\"");
            push_escaped_attr(date, &mut xml);
        }
        xml.push_str("\">");
        for line in def.lines() {
            let mut p = typed_xml(&line);
            let name = self.mint.id();
            self.name_paragraph(&mut p, Some(&name));
            xml.push_str(&p);
            self.named.insert(id, name);
        }
        xml.push_str("</w:comment>");
        xml
    }

    /// `word/commentsExtended.xml`: the rows of the comments that say
    /// something else now, new ones behind the last. `None` when the file
    /// needs none.
    fn extended_part(&self, source: Option<&[u8]>) -> Option<Vec<u8>> {
        let gone = self.gone_paragraphs();
        if self.said.is_empty() && (source.is_none() || gone.is_empty()) {
            return None;
        }
        let new =
            || format!("{DECLARATION}<w15:commentsEx xmlns:w15=\"{NS_W15}\"></w15:commentsEx>");
        let base = source.map_or_else(|| Cow::Owned(new().into_bytes()), Cow::Borrowed);
        let layout = part_edit::scan(&base, b"w15:commentsEx")?;
        let state = |id: u32| {
            let def = self.doc.comment_defs.get(&id)?;
            let parent = parent_in(self.doc, def).and_then(|p| self.named.get(&p));
            Some((def.resolved, parent))
        };
        let mut edits: Vec<Edit> = (layout.children.iter())
            .filter(|c| c.qname == b"w15:commentEx")
            .filter(|c| {
                let row = std::str::from_utf8(&base[c.start..c.end]).unwrap_or_default();
                attr(row, "w15:paraId").is_some_and(|id| gone.contains(id))
            })
            .map(|c| Edit::replace(c, String::new()))
            .collect();
        /* A comment that is answered, and in a new part every one, has a row
        too, as in Word. */
        let mut wanted = self.said.clone();
        wanted.extend(self.said.iter().filter_map(|id| {
            let def = self.doc.comment_defs.get(id)?;
            parent_in(self.doc, def)
        }));
        if !self.has_rows {
            wanted.extend(self.named.keys());
        }
        let mut new_rows = String::new();
        for id in wanted {
            let (Some((resolved, parent)), Some(name)) = (state(id), self.named.get(&id)) else {
                continue;
            };
            let done = if resolved { "1" } else { "0" };
            match self.row.get(&id).map(|&row| &self.rows[row]) {
                Some(row) if self.said.contains(&id) => {
                    let tag = std::str::from_utf8(&base[row.start..row.end]).ok()?;
                    let mut new = tag.to_owned();
                    if row.done != resolved {
                        new = with_attr(&new, "w15:done", done);
                    }
                    if row.parent.as_ref() != parent {
                        new = match parent {
                            Some(parent) => with_attr(&new, "w15:paraIdParent", parent),
                            None => without_attr(&new, "w15:paraIdParent"),
                        };
                    }
                    edits.push(Edit::at(row.start, row.end, new));
                }
                Some(_) => {}
                None => {
                    let parent = parent.map(|p| format!(" w15:paraIdParent=\"{p}\""));
                    let parent = parent.unwrap_or_default();
                    new_rows.push_str(&format!(
                        "<w15:commentEx w15:paraId=\"{name}\"{parent} w15:done=\"{done}\"/>"
                    ));
                }
            }
        }
        if !new_rows.is_empty() {
            edits.push(layout.insert_before(None, new_rows));
        }
        layout.apply(&base, edits)
    }

    /// `word/people.xml`: who wrote a comment here and is not in it. Only the
    /// name: what Word keeps with it (an account, a mail address) is not
    /// known here and is nobody's business. A document that keeps no names gets
    /// none here either.
    fn people_part(&self, source: Option<&[u8]>) -> Option<Vec<u8>> {
        let authors: BTreeSet<&str> = (self.added.iter())
            .map(|id| self.doc.comment_defs[id].author.as_str())
            .filter(|author| !author.is_empty() && signature(author, "").0 == *author)
            .collect();
        let new = || {
            let mc = format!("xmlns:mc=\"{NS_MC}\" xmlns:w15=\"{NS_W15}\" mc:Ignorable=\"w15\"");
            format!("{DECLARATION}<w15:people {mc}></w15:people>")
        };
        let base = source.map_or_else(|| Cow::Owned(new().into_bytes()), Cow::Borrowed);
        let layout = part_edit::scan(&base, b"w15:people")?;
        let known: HashSet<String> = (layout.children.iter())
            .filter_map(|c| {
                let tag = std::str::from_utf8(&base[c.start..c.end]).ok()?;
                let name = attr(tag, "w15:author")?;
                Some(quick_xml::escape::unescape(name).ok()?.into_owned())
            })
            .collect();
        let mut rows = String::new();
        for author in authors.into_iter().filter(|a| !known.contains(*a)) {
            rows.push_str("<w15:person w15:author=\"");
            push_escaped_attr(author, &mut rows);
            rows.push_str("\"/>");
        }
        if rows.is_empty() {
            return None;
        }
        let bytes = layout.apply(&base, vec![layout.insert_before(None, rows)])?;
        /* A damaged part is not worth a document that cannot be saved. */
        well_formed::verify_part("people.xml", &bytes).ok()?;
        Some(bytes)
    }
}

/// The comment `def` answers, where the document has it.
fn parent_in(doc: &DocumentTree, def: &CommentDef) -> Option<u32> {
    def.parent_id.filter(|id| doc.comment_defs.contains_key(id))
}

fn child_at<'l>(layout: &'l PartLayout, comment: &SourceComment) -> Option<&'l Child> {
    layout.children.iter().find(|c| c.start == comment.start)
}

/// `xml`, a part with the root `root`, without its elements `row` whose bytes
/// `goes` picks, and those. `None` when there are none.
fn without_rows(
    xml: &[u8],
    root: &[u8],
    row: &[u8],
    goes: &dyn Fn(&str) -> bool,
) -> Option<(Vec<u8>, Vec<String>)> {
    let layout = part_edit::scan(xml, root)?;
    let mut rows = Vec::new();
    let mut edits = Vec::new();
    for child in layout.children.iter().filter(|c| c.qname == row) {
        let text = std::str::from_utf8(&xml[child.start..child.end]).ok()?;
        if goes(text) {
            rows.push(text.to_owned());
            edits.push(Edit::replace(child, String::new()));
        }
    }
    if edits.is_empty() {
        return None;
    }
    Some((layout.apply(xml, edits)?, rows))
}

/// `xml`, a comments part with ids made here, whose root says what they are
/// and that a reader may pass over them.
fn knowing_w14(xml: Vec<u8>) -> Vec<u8> {
    let patched = || -> Option<Vec<u8>> {
        let layout = part_edit::scan(&xml, b"w:comments")?;
        let (start, end) = layout.root;
        let old = std::str::from_utf8(&xml[start..end]).ok()?;
        let mut tag = old.to_owned();
        if layout.scope.uri("w14").is_none() {
            tag = with_attr(&tag, "xmlns:w14", NS_W14);
        }
        if layout.scope.uri("mc").is_none() {
            tag = with_attr(&tag, "xmlns:mc", NS_MC);
        }
        let ignorable = attr(&tag, "mc:Ignorable").unwrap_or_default().trim();
        if !ignorable.split_ascii_whitespace().any(|p| p == "w14") {
            let all = format!("{ignorable} w14");
            tag = with_attr(&tag, "mc:Ignorable", all.trim_start());
        }
        (tag != old).then(|| [&xml[..start], tag.as_bytes(), &xml[end..]].concat())
    };
    patched().unwrap_or(xml)
}

/// Where the start tag `xml` begins with ends.
fn start_tag_end(xml: &str) -> usize {
    let mut quote = None;
    for (i, b) in xml.bytes().enumerate() {
        match quote {
            None if b == b'>' => return i + 1,
            None if matches!(b, b'"' | b'\'') => quote = Some(b),
            Some(q) if b == q => quote = None,
            _ => {}
        }
    }
    xml.len()
}

fn paragraph_xml(p: &Paragraph, ids: &LinkIds) -> String {
    let mut xml = String::new();
    serialize_paragraph(p, &mut xml, ids);
    xml
}

/// A paragraph that says `line`, as typing it into an empty one makes it
/// (issue #852).
fn typed_xml(line: &str) -> String {
    paragraph_xml(&Paragraph::typed(line), &LinkIds::new())
}

/// Whether `xml`, a paragraph written here, reads as `line`.
fn says(xml: &str, line: &str) -> bool {
    let xml = revision_ids::detokenize(xml);
    let xml = format!("<w:comments><w:comment w:id=\"0\">{xml}</w:comment></w:comments>");
    let Ok(read) = scan(xml.as_bytes()) else {
        return false;
    };
    let mut paragraphs = read.iter().flat_map(|c| &c.paragraphs);
    paragraphs.next().is_some_and(|p| p.text == line) && paragraphs.next().is_none()
}

/// The paragraph `xml` of a comments part as the model has one, its links by
/// the rows `targets` of the part.
fn read(
    xml: &[u8],
    scope: &NamespaceScope,
    targets: &HashMap<String, String>,
) -> Option<Paragraph> {
    let body = reroot_in_body(xml, scope);
    let styles = StyleTable::default();
    let resolver = StyleResolver::new(&styles);
    let page = PageGeometry::default();
    let (doc, _) = parse_document_xml_with_events(&body, &resolver, &mut Vec::new(), page).ok()?;
    let mut blocks: Vec<Block> = doc.blocks.iter().cloned().collect();
    resolve_hyperlinks(&mut blocks, targets);
    match (blocks.pop()?, blocks.is_empty()) {
        (Block::Paragraph(p), true) => Some(p),
        _ => None,
    }
}

/// `p`, a paragraph whose card says `old`, saying `new`: the words that
/// differ are changed where they stand. `None` when `old` is not what it
/// says.
fn reword(p: Paragraph, old: &str, new: &str, styles: &CharacterStyles) -> Option<Paragraph> {
    let (shown, hidden) = places(&p, old)?;
    let (changes, all_new) = word_changes(old, new);
    let changes: Vec<WordChange<'_>> = (changes.into_iter())
        .map(|(at, text)| {
            let start = match at.start.checked_sub(1) {
                /* New words stand behind the character before them. */
                Some(before) if at.is_empty() => shown[before].1,
                _ => shown.get(at.start).map_or(p.text.len() as u32, |c| c.0),
            };
            let end = match at.is_empty() {
                true => start,
                false => shown[at.end - 1].1,
            };
            WordChange { start, end, text }
        })
        .collect();
    p.reworded(&changes, &hidden, all_new, styles)
}

/// Byte ranges of the text of a paragraph.
type Pieces = Vec<(u32, u32)>;

/// Where each character of `shown`, what the card says, stands in the text of
/// `p`, and what of that text the card does not say.
fn places(p: &Paragraph, shown: &str) -> Option<(Pieces, Pieces)> {
    let gone = |at: u32| {
        let mut deleted = (p.revisions.iter())
            .filter(|r| matches!(r.kind, RevisionKind::Delete | RevisionKind::MoveFrom));
        deleted.any(|r| r.start <= at && at < r.end)
    };
    let white = |c: char| c.is_whitespace() || is_break(c);
    let mut text = (p.text.char_indices()).map(|(i, c)| (i as u32, (i + c.len_utf8()) as u32, c));
    let (mut at, mut hidden) = (Pieces::new(), Pieces::new());
    for c in shown.chars() {
        loop {
            let (start, end, t) = text.next()?;
            if !gone(start) && (t == c || white(t) && white(c)) {
                at.push((start, end));
                break;
            }
            hidden.push((start, end));
        }
    }
    hidden.extend(text.map(|(start, end, _)| (start, end)));
    Some((at, hidden))
}

/// The words of `new` that `old` has not, each with the characters of `old`
/// it stands for, and whether no word of `old` stays.
fn word_changes<'n>(old: &str, new: &'n str) -> (Vec<(Range<usize>, &'n str)>, bool) {
    let (a, b) = (words(old), words(new));
    let all = || vec![Op::Delete(a.len()), Op::Insert(b.len())];
    let same = |i: usize, j: usize| a[i].text == b[j].text;
    let ops = diff_by(a.len(), b.len(), same, MOST_CHANGES).unwrap_or_else(all);
    let chars = |i: usize| match i.checked_sub(1) {
        Some(before) => a[before].chars.end,
        None => 0,
    };
    let bytes = |j: usize| match j.checked_sub(1) {
        Some(before) => b[before].at + b[before].text.len(),
        None => 0,
    };
    let mut changes = Vec::new();
    let (mut i, mut j, mut stays) = (0, 0, false);
    let (mut from, mut from_new) = (0, 0);
    let mut change = |from: usize, to: usize, from_new: usize, to_new: usize| {
        if from < to || from_new < to_new {
            changes.push((chars(from)..chars(to), &new[bytes(from_new)..bytes(to_new)]));
        }
    };
    for op in ops {
        match op {
            Op::Delete(n) => i += n,
            Op::Insert(n) => j += n,
            Op::Equal(n) => {
                change(from, i, from_new, j);
                stays |= a[i..i + n].iter().any(|w| w.is_word);
                (i, j) = (i + n, j + n);
                (from, from_new) = (i, j);
            }
        }
    }
    change(from, i, from_new, j);
    (changes, !stays)
}

struct Word<'t> {
    text: &'t str,
    /// Its first byte in the text, and its characters.
    at: usize,
    chars: Range<usize>,
    is_word: bool,
}

/// `text` cut into words and the single characters between them.
fn words(text: &str) -> Vec<Word<'_>> {
    let letter = |c: char| c.is_alphanumeric() || c == '_' || ('\u{300}'..='\u{36F}').contains(&c);
    let mut out: Vec<Word<'_>> = Vec::new();
    for (n, (i, c)) in text.char_indices().enumerate() {
        let end = i + c.len_utf8();
        match out.last_mut() {
            Some(word) if word.is_word && letter(c) => {
                word.text = &text[word.at..end];
                word.chars.end = n + 1;
            }
            _ => out.push(Word {
                text: &text[i..end],
                at: i,
                chars: n..n + 1,
                is_word: letter(c),
            }),
        }
    }
    out
}
