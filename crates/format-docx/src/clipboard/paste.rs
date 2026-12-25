//! Issue #968 — an object from the clipboard, put into a document.
//!
//! The markup is written anew for the document it goes to ([`filtered`]): its
//! relationships become the names of parts, which a save turns into
//! relationships of the part the object then stands in (`media_plan`). A
//! picture is taken over when it is one; so is a chart, as a part of its own.
//! One that is only linked is named by a row the document has for the very
//! same address, or not at all (issue #1236): a page never brings an address
//! for Word to open.
//! Any other part has to be in the document already, and no other object may
//! use it: then the object was cut there, and is only moved. What comes out
//! goes through the ordinary reader, so a pasted shape is read like one of a
//! file.

use super::filter::{Markup, Place, filtered};
use super::{
    CONTROL_END, LISTS, MAIN, is_chart, is_picture, note_of, package, shown_picture, styles,
};
use crate::chart_edit::{rels_to_workbook, rows_of};
use crate::media_plan::{
    CHART_CONTENT_TYPE, CHART_REL_TYPE, IMAGE_REL_TYPE, Package, StoryPart, is_linked_picture,
    media_extension_and_type,
};
use crate::opc::archive::read_docx_with_limits;
use crate::opc::brought::{Brought, Row, Source, parts_shown};
use crate::opc::limits::{PackageLimits, check_xml_part, is_walked_xml_part, read_package_entries};
use crate::opc::relationships::Relationship;
use crate::schema::family::NsFamily;
use crate::schema::ruby;
use crate::writer::doc_family;
use engine::html_object::{ObjectReader, PastedObject, travels_whole};
use engine::media::{MAX_CLIPBOARD_MEDIA_BYTES, sniff_image_type};
use engine::{
    Block, DocumentTree, FieldSource, ImageBlob, InlineKind, InlineObject, Paragraph, SectionProps,
};
use std::cell::{Cell, OnceCell};
use std::collections::{BTreeMap, HashMap, HashSet};

const THEME_REL_TYPE: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme";

/// What an object from the clipboard may be. The package read in the end has
/// parts of the target beside it: a diagram's, the theme.
const LIMITS: PackageLimits = PackageLimits {
    max_part_bytes: MAX_CLIPBOARD_MEDIA_BYTES as u64,
    max_total_bytes: 2 * MAX_CLIPBOARD_MEDIA_BYTES as u64,
    max_entries: 256,
    max_xml_depth: 160,
    max_xml_elements: 200_000,
};

/// What all objects of one paste may be together, unpacked: a copy of ours
/// holds [`MAX_CLIPBOARD_MEDIA_BYTES`] of them packed, a page may hold any
/// number that are small only while they are packed.
const ROOM: u64 = 4 * MAX_CLIPBOARD_MEDIA_BYTES as u64;

/// Reads objects from the clipboard for one paste into a document.
pub struct ObjectPaster<'a> {
    target: &'a DocumentTree,
    source: Source<'a>,
    family: NsFamily,
    shown: OnceCell<HashSet<String>>,
    /// What is left of [`ROOM`].
    room: Cell<u64>,
    in_line: bool,
    /// The styles that came along with the text (issue #1301).
    styles: OnceCell<HashSet<String>>,
}

impl<'a> ObjectPaster<'a> {
    pub fn new(target: &'a DocumentTree) -> Self {
        ObjectPaster {
            target,
            source: Source::new(target.source_package.as_deref(), &StoryPart::Body),
            family: doc_family(target),
            shown: OnceCell::new(),
            room: Cell::new(ROOM),
            in_line: false,
            styles: OnceCell::new(),
        }
    }

    /// With every object in the line, also one that floats where it comes
    /// from.
    pub fn in_line(mut self, in_line: bool) -> Self {
        self.in_line = in_line;
        self
    }

    /// With room for `bytes` unpacked bytes.
    #[cfg(test)]
    pub(super) fn with_room(mut self, bytes: u64) -> Self {
        self.room = Cell::new(bytes);
        self
    }

    /// The parts of the package `bytes`, while there is room for them and each
    /// is one the reader of a file takes (issue #1393): the main part and its
    /// relationships are read here before that reader sees anything of them.
    pub(super) fn unpacked(&self, bytes: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
        let room = self.room.get();
        let limits = PackageLimits {
            max_total_bytes: LIMITS.max_total_bytes.min(room),
            ..LIMITS
        };
        let entries = read_package_entries(bytes, &limits).ok();
        let used = match &entries {
            Some(entries) => entries.iter().map(|(_, data)| data.len() as u64).sum(),
            /* It may have been unpacked as far as it went. */
            None => limits.max_total_bytes,
        };
        self.room.set(room.saturating_sub(used));
        entries.filter(|entries| {
            entries.iter().all(|(name, data)| {
                !is_walked_xml_part(name) || check_xml_part(name, data, &LIMITS).is_ok()
            })
        })
    }

    /// The document in the package `there`, read for this one, and its parts
    /// that are new here. `shown`: the picture that stayed behind, and what it
    /// is called here.
    fn arrived(
        &self,
        there: &Package<'_>,
        taken: &dyn Fn(&str) -> bool,
        shown: Option<(&str, &ImageBlob)>,
    ) -> Option<(DocumentTree, Vec<(String, ImageBlob)>)> {
        let lists = there.part(LISTS).unwrap_or_default();
        let mut place = Arriving {
            paster: self,
            rows: there.rows_of(MAIN),
            lists: listed(&String::from_utf8_lossy(lists)),
            taken,
            shown,
            names: BTreeMap::new(),
            out: Brought::default(),
            new: Vec::new(),
            there,
        };
        let main = filtered(there.part(MAIN)?, Markup::Object, &mut place)?;
        let (out, parts) = (place.out, place.new);
        Some((self.read(main, out)?, parts))
    }

    /// The document `main` with the parts `out`, in the colours of the target.
    pub(super) fn read(&self, main: Vec<u8>, mut out: Brought) -> Option<DocumentTree> {
        let theme = &self.source.names.theme;
        if let Some(bytes) = self.source.package.part(theme) {
            out.add(theme, bytes.to_vec(), self.source.content_type(theme));
            out.rows.push(Row {
                id: "nge_theme".into(),
                rel_type: THEME_REL_TYPE.into(),
                entry: Some(theme.clone()),
                address: String::new(),
            });
        }
        let bytes = package(main, &out, Vec::new())?;
        let page = self.target.settings.default_page_size;
        let read = read_docx_with_limits(&bytes, page, true, &LIMITS).ok()?;
        Some(read.document)
    }

    /// The part `entry` of the target.
    fn part(&self, entry: &str) -> Option<&[u8]> {
        match self.target.media.get(entry) {
            Some(blob) => Some(&blob.data),
            None => self.source.package.part(entry),
        }
    }

    /// Whether an object of the target shows the part `entry`.
    fn shows(&self, entry: &str) -> bool {
        let shown = self.shown.get_or_init(|| parts_shown(self.target));
        shown.contains(entry)
    }
}

impl ObjectReader for ObjectPaster<'_> {
    fn object(&self, bytes: &[u8], taken: &dyn Fn(&str) -> bool) -> Option<PastedObject> {
        let entries = self.unpacked(bytes)?;
        let (read, parts) = self.arrived(&Package::of_entries(&entries), taken, None)?;
        let p = only_paragraph(&read)?;
        let [object] = p.inline_objects.as_slice() else {
            return None;
        };
        if !travels_whole(&object.kind) || p.text != "\u{FFFC}" {
            return None;
        }
        let charts = read.charts.iter().flat_map(|table| table.iter());
        Some(PastedObject {
            object: object.clone(),
            parts,
            charts: charts.map(|(n, s)| (n.clone(), s.clone())).collect(),
        })
    }

    fn picture(&self, bytes: &[u8], key: &str, blob: &ImageBlob) -> Option<InlineObject> {
        let entries = self.unpacked(bytes)?;
        let there = Package::of_entries(&entries);
        let (read, parts) = self.arrived(&there, &|_| false, Some((key, blob)))?;
        let p = only_paragraph(&read)?;
        let [object] = p.inline_objects.as_slice() else {
            return None;
        };
        let mut object = object.clone();
        let InlineKind::Image {
            rel_id, media_key, ..
        } = &mut object.kind
        else {
            return None;
        };
        if *rel_id != named(key) || p.text != "\u{FFFC}" || !parts.is_empty() {
            return None;
        }
        *media_key = Some(key.to_string());
        Some(object)
    }

    fn form(&self, bytes: &[u8]) -> Option<FieldSource> {
        let main = [(MAIN.to_string(), bytes.to_vec())];
        let (read, _) = self.arrived(&Package::of_entries(&main), &|_| false, None)?;
        let [field] = only_paragraph(&read)?.fields.as_slice() else {
            return None;
        };
        let source = field.source.as_deref().filter(|_| field.is_local())?;
        (field.keyword() == "FORMTEXT").then(|| source.clone())
    }

    fn section(&self, bytes: &[u8]) -> Option<SectionProps> {
        super::section::arriving(bytes)
    }

    fn control(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        self.empty_wrapper(
            bytes,
            Markup::Control,
            ["<w:sdt", "<w:sdtContent>", CONTROL_END],
        )
    }

    fn guide(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        let end = std::str::from_utf8(ruby::CLOSE).ok()?;
        self.empty_wrapper(bytes, Markup::Guide, ["<w:r", "<w:rubyBase>", end])
    }

    fn styles(&self, bytes: &[u8]) -> Option<DocumentTree> {
        let doc = styles::pasted(self, bytes, self.family)?;
        let ids = doc.styles.keys().chain(doc.char_styles.keys());
        let ids = ids.chain(doc.table_styles.keys()).cloned();
        let _ = self.styles.set(ids.collect());
        Some(doc)
    }
}

impl ObjectPaster<'_> {
    /// The markup in front of the text of the wrapper in `bytes`: it begins
    /// with the first of three tags, its text with the second, and the third
    /// ends it.
    fn empty_wrapper(
        &self,
        bytes: &[u8],
        markup: Markup,
        [begin, text, end]: [&str; 3],
    ) -> Option<Vec<u8>> {
        let mut place = Arriving {
            paster: self,
            rows: Vec::new(),
            lists: HashMap::new(),
            taken: &|_| true,
            shown: None,
            names: BTreeMap::new(),
            out: Brought::default(),
            new: Vec::new(),
            there: &Package::of_entries(&[]),
        };
        let main = filtered(bytes, markup, &mut place)?;
        let main = std::str::from_utf8(&main).ok()?;
        /* One of them, and nothing in it. */
        let wrapper = &main[main.find(begin)?..];
        let (open, rest) = wrapper.split_at(wrapper.find(text)? + text.len());
        let nothing_else = rest.strip_prefix(end)? == "</w:p></w:body></w:document>";
        nothing_else.then(|| open.as_bytes().to_vec())
    }
}

/// What stands for a relationship id where a part is meant by its name.
fn named(part: &str) -> String {
    format!("/{part}")
}

/// The paragraph that is all of `doc`.
fn only_paragraph(doc: &DocumentTree) -> Option<&Paragraph> {
    let mut blocks = doc.blocks.iter();
    match (blocks.next(), blocks.next()) {
        (Some(Block::Paragraph(p)), None) => Some(p),
        _ => None,
    }
}

/// The lines of the list part: a number and a mark each.
fn listed(lists: &str) -> HashMap<String, u32> {
    let line = |l: &str| {
        let (id, mark) = l.split_once(' ')?;
        Some((id.to_string(), u32::from_str_radix(mark, 16).ok()?))
    };
    lists.lines().filter_map(line).collect()
}

/// A document as the place an object goes to.
struct Arriving<'p, 'a> {
    paster: &'p ObjectPaster<'a>,
    there: &'p Package<'p>,
    rows: Vec<(Relationship, Option<String>)>,
    lists: HashMap<String, u32>,
    taken: &'p dyn Fn(&str) -> bool,
    shown: Option<(&'p str, &'p ImageBlob)>,
    /// What a relationship of the payload has become.
    names: BTreeMap<String, String>,
    /// The parts of the object, for the reader.
    out: Brought,
    /// The ones that are new in the document.
    new: Vec<(String, ImageBlob)>,
}

impl Arriving<'_, '_> {
    /// Put a part the document has into `out`, with all it leads to.
    fn add_own(&mut self, entry: &str) {
        match self.paster.target.media.get(entry) {
            Some(blob) => {
                let content_type = Some(blob.content_type.as_str());
                self.out.add(entry, blob.data.to_vec(), content_type);
            }
            None => self.paster.source.add_with_all(entry, &mut self.out),
        }
    }

    fn add_new(&mut self, entry: &str, content_type: &str, data: Vec<u8>) {
        self.out.add(entry, data.clone(), Some(content_type));
        let blob = ImageBlob {
            content_type: content_type.to_string(),
            data: data.into(),
        };
        self.new.push((entry.to_string(), blob));
    }

    fn picture(&mut self, entry: &str, bytes: &[u8]) -> Option<String> {
        if self.paster.part(entry) == Some(bytes) {
            self.add_own(entry);
            return Some(entry.to_string());
        }
        let (extension, content_type) = media_extension_and_type(sniff_image_type(bytes)?);
        /* The same picture once, however many objects show it. */
        let mark: String = engine::package::sha256(bytes)[..12]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let name = format!("word/media/nge_{mark}.{extension}");
        self.add_new(&name, content_type, bytes.to_vec());
        Some(name)
    }

    fn chart(&mut self, entry: &str, bytes: &[u8]) -> Option<String> {
        let own = self.paster.part(entry) == Some(bytes);
        if own && !self.paster.shows(entry) {
            self.out
                .add(entry, bytes.to_vec(), Some(CHART_CONTENT_TYPE));
            return Some(entry.to_string());
        }
        let mut data = ChartData {
            /* As the document has them: an edit may have led the chart to
            another workbook, and a new one is in no package (issue #1396). */
            rows: match own {
                true => rows_of(self.paster.target, entry),
                false => Vec::new(),
            },
            workbook: None,
        };
        let clean = filtered(bytes, Markup::Chart, &mut data)?;
        let name = (1..)
            .map(|n| format!("word/charts/nge_chart_{n}.xml"))
            .find(|name| !(self.taken)(name) && self.paster.part(name).is_none())?;
        self.add_new(&name, CHART_CONTENT_TYPE, clean);
        if let Some((id, workbook)) = data.workbook {
            let rels = rels_to_workbook(&name, &id, &workbook, self.paster.family)?;
            self.new.push(rels);
        }
        Some(name)
    }

    /// Any other part: it is moved with its object, never copied.
    fn moved(&mut self, entry: &str, note: &[u8]) -> Option<String> {
        let bytes = self.paster.source.package.part(entry)?;
        if note_of(bytes) != note || self.paster.shows(entry) {
            return None;
        }
        self.add_own(entry);
        Some(entry.to_string())
    }

    fn row(&self, id: &str) -> Option<(String, String)> {
        let (row, entry) = self.rows.iter().find(|(r, _)| r.id == id)?;
        Some((row.rel_type.clone(), entry.clone()?))
    }

    /// The name of the row that links to the picture `id` links to.
    fn linked_picture(&mut self, id: &str) -> Option<String> {
        let (row, _) = self.rows.iter().find(|(r, _)| r.id == id)?;
        if !is_linked_picture(row) {
            return None;
        }
        let name = named(self.paster.source.link_to(&row.target)?);
        self.names.insert(id.to_string(), name.clone());
        if !self.out.has_id(&name) {
            self.out.rows.push(Row {
                id: name.clone(),
                rel_type: IMAGE_REL_TYPE.to_string(),
                entry: None,
                address: row.target.clone(),
            });
        }
        Some(name)
    }
}

impl Place for Arriving<'_, '_> {
    fn relationship(&mut self, id: &str) -> Option<String> {
        if let Some(name) = self.names.get(id) {
            return Some(name.clone());
        }
        if let Some(name) = self.linked_picture(id) {
            return Some(name);
        }
        let (rel_type, entry) = self.row(id)?;
        let bytes = self.there.part(&entry)?;
        if let Some((key, blob)) = self.shown
            && is_picture(&rel_type)
            && bytes == shown_picture(&blob.data)
        {
            /* The reader wants a part of the right kind, not what is in it. */
            let (extension, content_type) = media_extension_and_type(&blob.content_type);
            let entry = format!("word/media/shown.{extension}");
            self.out.add(&entry, bytes.to_vec(), Some(content_type));
            self.names.insert(id.to_string(), named(key));
            self.out.rows.push(Row {
                id: named(key),
                rel_type: IMAGE_REL_TYPE.to_string(),
                entry: Some(entry),
                address: String::new(),
            });
            return Some(named(key));
        }
        let (name, rel_type) = if is_picture(&rel_type) {
            (self.picture(&entry, bytes)?, IMAGE_REL_TYPE.to_string())
        } else if is_chart(&rel_type) {
            (self.chart(&entry, bytes)?, CHART_REL_TYPE.to_string())
        } else {
            (self.moved(&entry, bytes)?, rel_type)
        };
        /* The drawing of a diagram is named in the data, by an id. */
        let data = self.paster.source.package.part(&name).unwrap_or_default();
        if let Some(drawing) = Source::leads_on(&rel_type, data)
            && let Some((rel_type, entry)) = self.row(&drawing)
        {
            let note = self.there.part(&entry)?;
            let entry = self.moved(&entry, note)?;
            self.out.rows.push(Row {
                id: drawing,
                rel_type,
                entry: Some(entry),
                address: String::new(),
            });
        }
        let id_here = named(&name);
        self.names.insert(id.to_string(), id_here.clone());
        if !self.out.has_id(&id_here) {
            self.out.rows.push(Row {
                id: id_here.clone(),
                rel_type,
                entry: Some(name),
                address: String::new(),
            });
        }
        Some(id_here)
    }

    /// Our copies write a link as a field.
    fn address(&self, _: &str) -> Option<String> {
        None
    }

    /// One that came along, and one every document has, gets its place here
    /// once the object is read (`engine::html_styles`).
    fn has_style(&self, id: &str) -> bool {
        let doc = self.paster.target;
        let came = self.paster.styles.get();
        doc.styles.contains_key(id)
            || doc.char_styles.contains_key(id)
            || doc.table_styles.contains_key(id)
            || came.is_some_and(|styles| styles.contains(id))
            || engine::is_style_of_word(id)
    }

    fn has_list(&mut self, num_id: &str) -> bool {
        let numbering = &self.paster.target.numbering;
        let here = num_id
            .parse()
            .ok()
            .and_then(|id| engine::list_mark(numbering, id));
        here.is_some() && here.as_ref() == self.lists.get(num_id)
    }

    fn takes_hidden(&self) -> bool {
        true
    }

    fn in_line(&self) -> bool {
        self.paster.in_line
    }

    fn family(&self) -> NsFamily {
        self.paster.family
    }
}

/// The parts of a copied chart: of what it names, only its workbook, and that
/// only in the document the workbook is in.
struct ChartData {
    rows: Vec<(Relationship, Option<String>)>,
    workbook: Option<(String, String)>,
}

impl Place for ChartData {
    fn relationship(&mut self, id: &str) -> Option<String> {
        let (row, entry) = self.rows.iter().find(|(r, _)| r.id == id)?;
        if !row.rel_type.ends_with("/package") {
            return None;
        }
        self.workbook = Some((id.to_string(), entry.clone()?));
        Some(id.to_string())
    }

    fn address(&self, _: &str) -> Option<String> {
        None
    }

    fn has_style(&self, _: &str) -> bool {
        true
    }

    fn has_list(&mut self, _: &str) -> bool {
        false
    }

    fn takes_hidden(&self) -> bool {
        true
    }

    fn family(&self) -> NsFamily {
        NsFamily::Transitional
    }
}
