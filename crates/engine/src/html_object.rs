//! Issue #968 — the objects HTML has no element for: shapes, groups, charts,
//! text boxes and form fields. A copy writes the text they show, which is all
//! another program can take, inside a `<span>` that carries the object itself
//! ([`OBJECT`]) in base64; a text form field is a field, and its element
//! carries what is set for it ([`FORM`]). What is in either only the file
//! format knows: whoever copies or pastes hands in what writes or reads it.
//!
//! Issue #1089 — a picture is an `<img>`, which has no word for its place, its
//! border, its effects. The element carries the picture's own markup too,
//! without the picture: that is what the `<img>` shows.

use crate::chart::ChartSpec;
use crate::html::{HtmlTarget, PictureSkip, escape_text_into, push_attr};
use crate::html_control::CopiedControl;
use crate::html_tags::attr;
use crate::html_text::push_text;
use crate::{Block, DocumentTree, Field, FieldSource, ImageBlob};
use crate::{InlineKind, InlineObject, NoteKind, Paragraph, SectionProps};
use std::cell::{Cell, OnceCell};
use std::collections::BTreeSet;
use std::sync::Arc;

/// The object an element stands for; empty for one that cannot travel.
pub(crate) const OBJECT: &str = "data-nge-object";

/// Why the element holds no object; the reader knows [`LINKED`].
const LEFT_OUT: &str = "data-nge-media";

/// Issue #225 — a picture that is only linked goes to no other document: the
/// address would be one that whoever wrote the pasted page chose, for Word to
/// fetch. In its own document it is moved and copied (issue #1236).
const LINKED: &str = "linked";

/// What is set for the text form field whose text an element holds.
const FORM: &str = "data-nge-form";

/// The most objects and form fields of one copy that travel: more of them are
/// a document, which is sent as a file. A paste reads no more either: a few
/// bytes of a page can stand for a large one.
const MAX_OBJECTS: usize = 500;

/// The most bytes the settings of a form field are.
const MAX_FORM: usize = 64 << 10;

/// The most bytes the markup of a picture is, which holds no picture.
const MAX_MARKUP: usize = 64 << 10;

/// Writes for the clipboard what HTML has no element for; `None` for what
/// cannot travel.
pub trait ObjectWriter {
    /// Of a picture with an `<img>` of its own: its markup alone.
    fn object(&self, object: &InlineObject) -> Option<Vec<u8>>;

    /// What `field`, a text form field, was read from, its code as it is now.
    fn form(&self, field: &Field) -> Option<Vec<u8>>;

    /// The content control that begins with the markup `open`, without what
    /// is in it ([`crate::html_control`]).
    fn control(&self, _open: &[u8]) -> Option<CopiedControl> {
        None
    }

    /// The phonetic guide that begins with the markup `open`, without its word
    /// ([`crate::html_ruby`]).
    fn guide(&self, _open: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// What a file says of `section`, but for its headers and footers and for
    /// how it begins ([`crate::section_copy`]).
    fn section(&self, _section: &SectionProps) -> Option<Vec<u8>> {
        None
    }

    /// The definitions of the styles `ids`, as a save writes them, with their
    /// lists ([`crate::html_styles`]).
    fn styles(&self, _ids: &BTreeSet<&str>) -> Option<Vec<u8>> {
        None
    }

    /// Writes what stands in the notes of `kind`, a part of their own.
    fn in_notes(&self, kind: NoteKind) -> Box<dyn ObjectWriter + '_>;

    /// Writes what stands in the header (or footer) `rid`, a part of its own.
    fn in_band(&self, _header: bool, _rid: &str) -> Option<Box<dyn ObjectWriter + '_>> {
        None
    }
}

/// Reads what an [`ObjectWriter`] wrote. Its input is as untrusted as all
/// markup that is pasted.
pub trait ObjectReader {
    /// The names of the parts the object brings are new: `taken` says which
    /// are not.
    fn object(&self, bytes: &[u8], taken: &dyn Fn(&str) -> bool) -> Option<PastedObject>;

    /// The markup of a picture that shows `blob`, which is `key` in the
    /// document it goes to ([`DocumentTree::media`]). `None` too when it is
    /// the markup of another picture.
    fn picture(&self, bytes: &[u8], key: &str, blob: &ImageBlob) -> Option<InlineObject>;

    fn form(&self, bytes: &[u8]) -> Option<FieldSource>;

    /// The markup the content control in `bytes` begins with.
    fn control(&self, _bytes: &[u8]) -> Option<Vec<u8>> {
        None
    }

    /// The markup the phonetic guide in `bytes` begins with.
    fn guide(&self, _bytes: &[u8]) -> Option<Vec<u8>> {
        None
    }

    fn section(&self, _bytes: &[u8]) -> Option<SectionProps> {
        None
    }

    /// A document with the styles in `bytes` and their lists. An object read
    /// from then on may be in one of them.
    fn styles(&self, _bytes: &[u8]) -> Option<DocumentTree> {
        None
    }
}

/// An object to put into a document, and what it needs there.
#[derive(Debug, Clone)]
pub struct PastedObject {
    pub object: InlineObject,
    /// Its pictures and charts, by the names it uses for them
    /// ([`DocumentTree::media`]).
    pub parts: Vec<(String, ImageBlob)>,
    /// What its charts say, by the same names ([`DocumentTree::charts`]).
    pub charts: Vec<(String, Arc<ChartSpec>)>,
}

/// What the writer of a copy knows of its objects.
pub(crate) struct Objects<'a> {
    pub(crate) write: Option<&'a dyn ObjectWriter>,
    written: Cell<usize>,
    /// How many pictures took their markup along.
    pictures: Cell<usize>,
    /// How many phonetic guides did.
    pub(crate) guides: Cell<usize>,
    /// Which parts of its file a control may name, asked once.
    pub(crate) parts: OnceCell<Option<String>>,
}

impl<'a> Objects<'a> {
    pub(crate) fn new(write: Option<&'a dyn ObjectWriter>) -> Self {
        Objects {
            write,
            written: Cell::new(0),
            pictures: Cell::new(0),
            guides: Cell::new(0),
            parts: OnceCell::new(),
        }
    }

    /// From here on `write` writes them.
    pub(crate) fn written_by(&mut self, write: Option<&'a dyn ObjectWriter>) {
        self.write = write;
    }

    /// Whether one more may travel.
    pub(crate) fn one_more(&self) -> bool {
        let written = self.written.get();
        self.written.set(written + 1);
        written < MAX_OBJECTS
    }

    /// Open the element around `object`, with the object in it as long as it
    /// fits into `budget` bytes. `false`: this markup carries no objects.
    pub(crate) fn open(
        &mut self,
        object: &InlineObject,
        budget: &mut usize,
        out: &mut String,
    ) -> bool {
        let Some(write) = self.write else {
            return false;
        };
        let bytes = self
            .one_more()
            .then(|| write.object(object))
            .flatten()
            .filter(|bytes| bytes.len() <= *budget);
        let value = bytes.map(|bytes| {
            *budget -= bytes.len();
            crate::base64::encode(&bytes)
        });
        out.push_str("<span");
        push_attr(out, OBJECT, value.as_deref().unwrap_or(""));
        if object.external_picture().is_some() {
            push_attr(out, LEFT_OUT, LINKED);
        }
        out.push('>');
        true
    }

    /// The attribute with the markup of the picture `object`, as long as it
    /// fits into `budget` bytes; empty where an `<img>` says all of it.
    pub(crate) fn picture(&self, object: &InlineObject, budget: &mut usize) -> String {
        let mut out = String::new();
        let says_more = object.anchor.is_some() || object.source_xml.is_some();
        let Some(write) = self.write.filter(|_| says_more) else {
            return out;
        };
        let before = self.pictures.get();
        if before == MAX_OBJECTS {
            return out;
        }
        let most = MAX_MARKUP.min(*budget);
        if let Some(bytes) = write.object(object).filter(|bytes| bytes.len() <= most) {
            self.pictures.set(before + 1);
            *budget -= bytes.len();
            push_attr(&mut out, OBJECT, &crate::base64::encode(&bytes));
        }
        out
    }

    /// The attribute with what is set for `field`; empty for any other field.
    pub(crate) fn form(&self, field: &Field) -> String {
        let mut out = String::new();
        if field.keyword() == "FORMTEXT"
            && field.source.is_some()
            && let Some(write) = self.write
            && self.one_more()
            && let Some(bytes) = write.form(field).filter(|bytes| bytes.len() <= MAX_FORM)
        {
            push_attr(&mut out, FORM, &crate::base64::encode(&bytes));
        }
        out
    }
}

/// What the chart `object` says; `None`: it is none. One no part describes
/// says nothing.
fn chart_of(object: &InlineObject, doc: Option<&DocumentTree>) -> Option<Arc<ChartSpec>> {
    let part = object.kind.chart_part()?;
    let known = doc.and_then(|d| d.charts.as_ref()?.get(part));
    Some(known.cloned().unwrap_or_default())
}

/// What the drawing or the chart `object` is called.
pub fn description(object: &InlineObject, doc: &DocumentTree) -> String {
    let own = object.alt_text().map(|a| a.text);
    if let Some(own) = own.filter(|text| !text.is_empty()) {
        return own;
    }
    match chart_of(object, Some(doc)) {
        Some(chart) => chart.description(),
        None => object
            .external_picture()
            .unwrap_or_else(|| "Drawing".into()),
    }
}

/// The text a drawing or a chart shows, for a reader that cannot draw it.
pub fn push_shown_text(object: &InlineObject, doc: Option<&DocumentTree>, out: &mut String) {
    if let Some(chart) = chart_of(object, doc) {
        escape_text_into(&chart.label(), out);
        return;
    }
    if let Some(words) = object.external_picture() {
        escape_text_into(&words, out);
        return;
    }
    let mut lines = 0;
    for shape in object.drawing.iter().flat_map(|d| &d.shapes) {
        if let Some(text) = &shape.text {
            push_story_text(&text.story.body, &mut lines, out);
        }
    }
}

/// The paragraphs of a story inside an object, one line each, without struck
/// text (issue #1102): no decision reaches what a shape only paints.
pub(crate) fn push_story_text(body: &[Block], lines: &mut usize, out: &mut String) {
    crate::nesting::for_each_paragraph_nested(body, &mut |_, p| {
        let live = p.live_ranges(0, p.text.len() as u32);
        let pieces = live.iter().map(|&(a, b)| &p.text[a as usize..b as usize]);
        let text = pieces.collect::<String>().replace('\u{FFFC}', "");
        if *lines > 0 {
            out.push_str("<br>");
        }
        *lines += 1;
        push_text(&text, 0, text.len(), out);
    });
}

/// Whether HTML has no element for an object of `kind`, and a copy carries it
/// as a whole: a picture with a relationship is an `<img>`.
pub fn travels_whole(kind: &InlineKind) -> bool {
    match kind {
        InlineKind::Image { rel_id, .. } => rel_id.is_empty(),
        InlineKind::TextBox { .. } | InlineKind::FormField { .. } => true,
        _ => false,
    }
}

impl HtmlTarget<'_> {
    /// What the attribute `payload` holds, `most` bytes of it; `None` when
    /// this paste has read as many as it may.
    pub(crate) fn payload(&mut self, payload: &str, most: usize) -> Option<Vec<u8>> {
        self.carried += 1;
        unpacked(payload, most).filter(|_| self.carried <= MAX_OBJECTS)
    }

    /// `picture`, which the `<img>` of the tag `body` shows, with what its
    /// own markup says beyond that; as it is where there is none to be read.
    pub(crate) fn with_own_markup(&mut self, body: &str, picture: InlineObject) -> InlineObject {
        let Some(payload) = attr(body, OBJECT) else {
            return picture;
        };
        let InlineKind::Image {
            rel_id, media_key, ..
        } = &picture.kind
        else {
            return picture;
        };
        self.carried_pictures += 1;
        let key = media_key.as_deref().unwrap_or(rel_id);
        let own = self
            .objects
            .filter(|_| self.carried_pictures <= MAX_OBJECTS)
            .zip(self.media.blob(key))
            .and_then(|(read, blob)| read.picture(&unpacked(&payload, MAX_MARKUP)?, key, blob))
            .filter(|own| self.place.refuses(own).is_none());
        own.unwrap_or(picture)
    }

    /// The object the element of the tag `body` carries. `None`: its text is
    /// all that is pasted, and where it is meant to be one the paste says so.
    pub(crate) fn carried_object(&mut self, body: &str) -> Option<InlineObject> {
        let payload = attr(body, OBJECT)?;
        let read = self.objects?;
        self.copied_styles();
        let linked = attr(body, LEFT_OUT).as_deref() == Some(LINKED);
        let pasted = self
            .payload(&payload, crate::media::MAX_CLIPBOARD_MEDIA_BYTES)
            .and_then(|bytes| read.object(&bytes, &|name| self.media.holds(name)));
        /* Issue #1236 — nothing is left of it where its link means nothing. */
        let pasted = pasted.filter(|p| !linked || p.object.external_picture().is_some());
        let Some(mut pasted) = pasted else {
            self.media.skipped.push(match linked {
                true => PictureSkip::LinkedFile,
                false => PictureSkip::Drawing,
            });
            return None;
        };
        if let Some(why) = self.place.refuses(&pasted.object) {
            self.media.skipped.push(why);
            return None;
        }
        self.media.added.extend(pasted.parts);
        self.charts.extend(pasted.charts);
        for story in pasted.object.stories_mut() {
            /* The paragraph around it is another one. */
            story.host_range = None;
            if !story.unstyled {
                story.dirty |= self.settle_styles(&mut story.body);
                for_each_paragraph_mut(&mut story.body, &mut |p| self.restyle(p));
            }
        }
        Some(pasted.object)
    }

    /// What the element of the tag `body` says is set for the form field in
    /// it, when its code is `code`.
    pub(crate) fn carried_form(&mut self, body: &str, code: &str) -> Option<Box<FieldSource>> {
        let payload = attr(body, FORM)?;
        let read = self.objects?;
        let form = read.form(&self.payload(&payload, MAX_FORM)?)?;
        form.is_current(code).then(|| Box::new(form))
    }
}

/// The bytes of the attribute `payload`, `most` of them.
pub(crate) fn unpacked(payload: &str, most: usize) -> Option<Vec<u8>> {
    (payload.len() / 4 * 3 <= most)
        .then(|| crate::base64::decode(payload.trim()))
        .flatten()
        .filter(|bytes| !bytes.is_empty())
}

/// `f` over the paragraphs of a story, in table cells too: it was read from a
/// file, which bounds how deep they nest.
pub(crate) fn for_each_paragraph_mut(blocks: &mut [Block], f: &mut dyn FnMut(&mut Paragraph)) {
    for block in blocks {
        match block {
            Block::Paragraph(p) => f(p),
            Block::Table(t) => {
                for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                    for_each_paragraph_mut(&mut cell.blocks, f);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Counts what it is given to read, and takes nothing.
    struct Counts(Cell<usize>);

    impl ObjectReader for Counts {
        fn object(&self, _: &[u8], _: &dyn Fn(&str) -> bool) -> Option<PastedObject> {
            self.0.set(self.0.get() + 1);
            None
        }

        fn picture(&self, _: &[u8], _: &str, _: &ImageBlob) -> Option<InlineObject> {
            self.0.set(self.0.get() + 1);
            None
        }

        fn form(&self, _: &[u8]) -> Option<FieldSource> {
            self.0.set(self.0.get() + 1);
            None
        }
    }

    #[test]
    fn a_paste_reads_no_more_objects_than_a_copy_writes() {
        let doc = DocumentTree::default();
        let counts = Counts(Cell::new(0));
        let mut target = HtmlTarget::new(&doc).with_object_reader(&counts);
        let one = format!(
            "<p><span {OBJECT}=\"AAAA\">object</span> \
             <span data-nge-field=\"FORMTEXT\" {FORM}=\"AAAA\">field</span></p>"
        );
        let blocks = crate::html::from_html_blocks_into(&one.repeat(MAX_OBJECTS), &mut target);
        assert_eq!(counts.0.get(), MAX_OBJECTS);
        /* The text of the others is still pasted. */
        let texts = blocks.iter().filter_map(Block::as_paragraph);
        assert_eq!(
            texts.filter(|p| p.text == "object field").count(),
            MAX_OBJECTS
        );
    }
}
