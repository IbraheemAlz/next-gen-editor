//! Issue #968 — an object of a document as bytes of its own: what a copy puts
//! beside the text HTML has for a shape, a group, a chart, a text box or a
//! form field.
//!
//! The bytes are a small `.docx` package. Its main part is one paragraph with
//! the object, its other parts are the pictures and charts the object shows.
//! Whatever else an object names (the data of a SmartArt graphic, an embedded
//! workbook) stays behind; a note in its place says which part it was, so that
//! a paste into the same document finds it there. A picture that is an `<img>`
//! of the copy stays behind too (issue #1089): the `<img>` has it.
//!
//! The address of a picture that is only linked is on a disk or a server of
//! whoever wrote the document: it is in the copy that never leaves the page
//! and in no other, and a paste takes one the document has already (issue
//! #1236).

mod filter;
#[cfg(test)]
mod guide_tests;
mod paste;
#[cfg(test)]
mod picture_tests;
mod section;
mod styles;
#[cfg(test)]
mod styles_tests;
#[cfg(test)]
mod tests;

pub use paste::ObjectPaster;

use crate::chart_edit::saved_file;
use crate::media_plan::{
    CHART_CONTENT_TYPE, CHART_REL_TYPE, IMAGE_REL_TYPE, StoryPart, media_extension_and_type,
};
use crate::opc::brought::{Brought, Row, Source};
use crate::opc::zipped;
use crate::parts::glossary::{GLOSSARY_PART, placeholder_text};
use crate::schema::family::NsFamily;
use crate::schema::ruby;
use crate::writer::{self, push_escaped_attr};
use engine::content_control::ContentControl;
use engine::html_control::CopiedControl;
use engine::html_object::ObjectWriter;
use engine::media::MAX_CLIPBOARD_MEDIA_BYTES;
use engine::{DocumentTree, Field, InlineKind, InlineObject, NoteKind, SectionProps};
use filter::{Markup, Place, filtered};
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

/// What ends a content control.
const CONTROL_END: &str = "</w:sdtContent></w:sdt>";
const MAIN: &str = "word/document.xml";
const MAIN_RELS: &str = "word/_rels/document.xml.rels";
/// Which lists the text in the object is in: a line for each, its number and
/// the mark of its definition.
const LISTS: &str = "nge/lists.txt";

/// What stands for a part that does not travel: enough to know it by.
fn note_of(part: &[u8]) -> Vec<u8> {
    let mut note = b"nge:sha256:".to_vec();
    note.extend(engine::package::sha256(part));
    note
}

/// What stands for the picture the `<img>` around the markup shows.
fn shown_picture(bytes: &[u8]) -> Vec<u8> {
    let mark = engine::media::media_fingerprint(bytes);
    format!("nge:shown:{mark:016x}").into_bytes()
}

fn is_picture(rel_type: &str) -> bool {
    rel_type.ends_with("/image")
}

fn is_chart(rel_type: &str) -> bool {
    rel_type.ends_with("/relationships/chart")
}

/// A package around `main` with what it names.
fn package(main: Vec<u8>, brought: &Brought, beside: Vec<(String, Vec<u8>)>) -> Option<Vec<u8>> {
    let mut entries = writer::empty_package();
    entries.push((MAIN.into(), main));
    brought.put_into(&mut entries, MAIN_RELS).ok()?;
    entries.extend(beside);
    zipped(&entries).ok()
}

/// Writes objects of one story part of a document for the clipboard.
pub struct ObjectCopier<'a> {
    doc: &'a DocumentTree,
    source: Source<'a>,
    /// The start tag their markup stands under.
    root: String,
    /// The copy stays in the page: it may say what nobody else must know.
    hidden: bool,
    /// An address stayed behind.
    withheld: Rc<Cell<bool>>,
    shape_types: OnceCell<HashMap<&'a str, &'a str>>,
}

impl<'a> ObjectCopier<'a> {
    pub fn new(doc: &'a DocumentTree, from: &StoryPart) -> Self {
        ObjectCopier {
            doc,
            source: Source::new(doc.source_package.as_deref(), from),
            root: root_tag(doc),
            hidden: false,
            withheld: Rc::default(),
            shape_types: OnceCell::new(),
        }
    }

    /// For a paste of our own, which hides hidden text again.
    pub fn with_hidden_text(mut self) -> Self {
        self.hidden = true;
        self
    }

    /// Whether the address of a linked picture stayed behind, which a copy
    /// [`Self::with_hidden_text`] has.
    pub fn withheld_an_address(&self) -> bool {
        self.withheld.get()
    }

    /// For the objects in another `part` of the same document.
    fn in_part(&self, part: &StoryPart) -> ObjectCopier<'a> {
        ObjectCopier {
            hidden: self.hidden,
            withheld: Rc::clone(&self.withheld),
            ..ObjectCopier::new(self.doc, part)
        }
    }

    /// The main part around `runs` that leaves, and what goes with it but the
    /// picture `shown`.
    fn leaving(
        &self,
        what: Markup,
        runs: &str,
        links: Vec<(String, String)>,
        shown: Option<&str>,
    ) -> Option<(Vec<u8>, Leaving<'_, 'a>)> {
        let markup = [
            &self.root,
            "<w:body><w:p>",
            runs,
            "</w:p></w:body></w:document>",
        ]
        .concat();
        let mut place = Leaving {
            copier: self,
            links,
            shown: shown.map(str::to_owned),
            out: Brought::default(),
            lists: BTreeSet::new(),
        };
        let main = filtered(markup.as_bytes(), what, &mut place)?;
        Some((main, place))
    }

    /// `object` with the pictures in its text named by their parts where their
    /// ids are of another one: they were moved here.
    fn with_named_pictures(&self, object: &InlineObject) -> InlineObject {
        let mut object = object.clone();
        for story in object.stories_mut() {
            engine::for_each_image_mut(&mut story.body, &mut |kind| {
                if let InlineKind::Image {
                    rel_id,
                    media_key: Some(part),
                    ..
                } = kind
                    && !rel_id.is_empty()
                    && self.source.row(rel_id).and_then(|(_, entry)| entry) != Some(part)
                {
                    *rel_id = format!("/{part}");
                }
            });
        }
        object
    }

    /// `runs` with the shape types they use: a file defines a type where it
    /// uses it first, and that may be an object in front of this one.
    fn with_shape_types(&self, runs: String) -> String {
        let start = ["<w:pict", "<w:object"]
            .iter()
            .filter_map(|tag| runs.find(tag))
            .min()
            .and_then(|at| Some(at + runs[at..].find('>')? + 1));
        let Some(start) = start.filter(|at| !runs[..*at].ends_with("/>")) else {
            return runs;
        };
        let mut out = runs[..start].to_string();
        let types = self.shape_types.get_or_init(|| {
            let doc = self.doc;
            let bands = doc.headers.values().chain(doc.footers.values()).flatten();
            shape_types(doc.blocks.iter().chain(bands))
        });
        let mut added = BTreeSet::new();
        for used in runs.split(" type=\"#").skip(1) {
            let Some((id, _)) = used.split_once('"') else {
                continue;
            };
            /* Looked for once, however many shapes are of the type. */
            if let Some(definition) = types.get(id)
                && added.insert(id)
                && !runs.contains(&format!("<v:shapetype id=\"{id}\""))
            {
                out.push_str(definition);
            }
        }
        out.push_str(&runs[start..]);
        out
    }

    /// The part the relationship id or the part name `id` leads to: its name,
    /// the type of its relationship, its bytes and their type.
    fn part_behind(&self, id: &str) -> Option<PartBehind<'_>> {
        let by_name = id.strip_prefix('/');
        let key = by_name.unwrap_or(id);
        if let Some(blob) = self.doc.media.get(key) {
            let (extension, content_type) = media_extension_and_type(&blob.content_type);
            let entry = if key.contains('/') {
                key.to_string()
            } else {
                format!("word/media/{key}.{extension}")
            };
            let chart = blob.content_type == CHART_CONTENT_TYPE;
            return Some(PartBehind {
                entry,
                rel_type: if chart {
                    CHART_REL_TYPE
                } else {
                    IMAGE_REL_TYPE
                },
                bytes: &blob.data,
                content_type: Some(if chart {
                    CHART_CONTENT_TYPE
                } else {
                    content_type
                }),
            });
        }
        let (rel_type, entry) = match by_name {
            None => {
                let (row, entry) = self.source.row(id)?;
                (row.rel_type.as_str(), entry?)
            }
            Some(name) => (self.source.type_leading_to(name)?, name),
        };
        /* A chart whose numbers were changed is another one than the
        package's (issue #1396). */
        let edited = saved_file(self.doc, entry);
        Some(PartBehind {
            entry: entry.to_string(),
            rel_type,
            bytes: edited.or_else(|| self.source.package.part(entry))?,
            content_type: self.source.content_type(entry),
        })
    }
}

impl ObjectWriter for ObjectCopier<'_> {
    fn object(&self, object: &InlineObject) -> Option<Vec<u8>> {
        /* Issue #225 — an address of a file stays here, and a picture that is
        only linked is nothing else. */
        if object.external_picture().is_some() && !self.hidden {
            self.withheld.set(true);
            return None;
        }
        let shown = match &object.kind {
            InlineKind::Image { rel_id, .. } if !rel_id.is_empty() => Some(rel_id.as_str()),
            _ => None,
        };
        let (runs, links) = writer::object_runs(self.doc, &self.with_named_pictures(object))?;
        let runs = self.with_shape_types(runs);
        let (main, place) = self.leaving(Markup::Object, &runs, links, shown)?;
        if place.out.size() + main.len() > MAX_CLIPBOARD_MEDIA_BYTES {
            return None;
        }
        let beside = place.lists().map(|lists| (LISTS.to_string(), lists));
        package(main, &place.out, beside.into_iter().collect())
    }

    /// The field around a character that stands for its text.
    fn form(&self, field: &Field) -> Option<Vec<u8>> {
        let open = writer::field_opening(field)?;
        let close = std::str::from_utf8(&field.source.as_deref()?.close).ok()?;
        let runs = [&open, "<w:r><w:t>x</w:t></w:r>", close].concat();
        Some(self.leaving(Markup::Object, &runs, Vec::new(), None)?.0)
    }

    fn control(&self, open: &[u8]) -> Option<CopiedControl> {
        let runs = [std::str::from_utf8(open).ok()?, CONTROL_END].concat();
        let (markup, _) = self.leaving(Markup::Control, &runs, Vec::new(), None)?;
        let prompt = ContentControl::parse(open)?.placeholder_part;
        let prompt = prompt.and_then(|name| {
            let package = self.doc.source_package.as_deref()?;
            placeholder_text(package.entry(GLOSSARY_PART)?, &name)
        });
        Some(CopiedControl { markup, prompt })
    }

    fn guide(&self, open: &[u8]) -> Option<Vec<u8>> {
        let runs = [open, ruby::CLOSE].concat();
        let (markup, _) = self.leaving(
            Markup::Guide,
            std::str::from_utf8(&runs).ok()?,
            Vec::new(),
            None,
        )?;
        Some(markup)
    }

    fn section(&self, section: &SectionProps) -> Option<Vec<u8>> {
        section::leaving(section)
    }

    fn styles(&self, ids: &BTreeSet<&str>) -> Option<Vec<u8>> {
        styles::copied(self.doc, &self.source, ids)
    }

    fn in_notes(&self, kind: NoteKind) -> Box<dyn ObjectWriter + '_> {
        Box::new(self.in_part(&match kind {
            NoteKind::Footnote => StoryPart::Footnotes,
            NoteKind::Endnote => StoryPart::Endnotes,
        }))
    }

    fn in_band(&self, header: bool, rid: &str) -> Option<Box<dyn ObjectWriter + '_>> {
        let part = match header {
            true => StoryPart::Header(rid.to_owned()),
            false => StoryPart::Footer(rid.to_owned()),
        };
        Some(Box::new(self.in_part(&part)))
    }
}

struct PartBehind<'a> {
    entry: String,
    rel_type: &'a str,
    bytes: &'a [u8],
    content_type: Option<&'a str>,
}

/// The start tag of a main part that binds what the markup of `doc` uses: as
/// its own root does, and the well-known prefixes that one leaves out.
fn root_tag(doc: &DocumentTree) -> String {
    let mut root = String::from("<w:document");
    let own = &doc.document_root_attrs;
    for (name, value) in own.iter().filter(|(name, _)| name.starts_with("xmlns:")) {
        root.push_str(&format!(" {name}=\""));
        push_escaped_attr(value, &mut root);
        root.push('"');
    }
    for prefix in filter::PREFIXES {
        let name = format!("xmlns:{prefix}");
        if !own.iter().any(|(n, _)| *n == name) {
            root.push_str(&format!(" {name}=\"{}\"", filter::uri_of(prefix)));
        }
    }
    root.push('>');
    root
}

/// The `<v:shapetype>`s the objects of `blocks` define, by id.
fn shape_types<'a>(
    blocks: impl IntoIterator<Item = &'a engine::Block>,
) -> HashMap<&'a str, &'a str> {
    const START: &str = "<v:shapetype id=\"";
    const END: &str = "</v:shapetype>";
    let mut types = HashMap::new();
    let mut take = |xml: &'a str| {
        for (at, _) in xml.match_indices(START) {
            let from = &xml[at..];
            if let Some((id, _)) = from[START.len()..].split_once('"')
                && let Some(end) = from.find(END)
            {
                types.entry(id).or_insert(&from[..end + END.len()]);
            }
        }
    };
    let mut open: Vec<&'a engine::Block> = blocks.into_iter().collect();
    open.reverse();
    while let Some(block) = open.pop() {
        match block {
            engine::Block::Paragraph(p) => {
                for io in &p.inline_objects {
                    let own = match &io.kind {
                        InlineKind::TextBox { story, .. } => story.source_xml.as_deref(),
                        _ => None,
                    };
                    let bytes = io.source_xml.as_deref().unwrap_or_default();
                    take(own.unwrap_or_else(|| std::str::from_utf8(bytes).unwrap_or_default()));
                }
            }
            engine::Block::Table(t) => {
                let cells = t.rows.iter().flat_map(|r| &r.cells);
                let inside = open.len();
                open.extend(cells.flat_map(|c| &c.blocks));
                open[inside..].reverse();
            }
        }
    }
    types
}

/// The clipboard as the place an object goes to.
struct Leaving<'c, 'a> {
    copier: &'c ObjectCopier<'a>,
    links: Vec<(String, String)>,
    /// The id of the picture that is the object.
    shown: Option<String>,
    out: Brought,
    lists: BTreeSet<u32>,
}

impl Leaving<'_, '_> {
    fn lists(&self) -> Option<Vec<u8>> {
        let mut out = String::new();
        for id in &self.lists {
            if let Some(mark) = engine::list_mark(&self.copier.doc.numbering, *id) {
                out.push_str(&format!("{id} {mark:08x}\n"));
            }
        }
        (!out.is_empty()).then(|| out.into_bytes())
    }
}

impl Place for Leaving<'_, '_> {
    fn relationship(&mut self, id: &str) -> Option<String> {
        if let Some(row) = self.copier.source.linked_picture(id) {
            if !self.copier.hidden {
                self.copier.withheld.set(true);
                return None;
            }
            if !self.out.has_id(id) {
                self.out.rows.push(Row {
                    id: id.to_string(),
                    rel_type: row.rel_type.clone(),
                    entry: None,
                    address: row.target.clone(),
                });
            }
            return Some(id.to_string());
        }
        let mut open = vec![id.to_string()];
        while let Some(next) = open.pop() {
            if self.out.has_id(&next) {
                continue;
            }
            let part = match self.copier.part_behind(&next) {
                Some(part) => part,
                None if next == id => return None,
                None => continue,
            };
            open.extend(Source::leads_on(part.rel_type, part.bytes));
            if self.shown.as_ref() == Some(&next) {
                self.out.add(&part.entry, shown_picture(part.bytes), None);
            } else if is_picture(part.rel_type) || is_chart(part.rel_type) {
                let bytes = part.bytes.to_vec();
                self.out.add(&part.entry, bytes, part.content_type);
            } else {
                self.out.add(&part.entry, note_of(part.bytes), None);
            }
            self.out.rows.push(Row {
                id: next,
                rel_type: part.rel_type.to_string(),
                entry: Some(part.entry),
                address: String::new(),
            });
        }
        Some(id.to_string())
    }

    fn address(&self, id: &str) -> Option<String> {
        if let Some((_, address)) = self.links.iter().find(|(link, _)| link == id) {
            return Some(address.clone());
        }
        let (row, entry) = self.copier.source.row(id)?;
        entry.is_none().then(|| row.target.clone())
    }

    fn has_style(&self, _: &str) -> bool {
        true
    }

    fn has_list(&mut self, num_id: &str) -> bool {
        let id = num_id.parse::<u32>().ok();
        self.lists.extend(id);
        id.is_some()
    }

    fn takes_hidden(&self) -> bool {
        self.copier.hidden
    }

    fn family(&self) -> NsFamily {
        NsFamily::Transitional
    }
}
