//! Issue #968 — the objects HTML has no element for: shapes, groups, charts,
//! text boxes and form fields. A copy writes the text they show, which is all
//! another program can take, inside a `<span>` that carries the object itself
//! ([`OBJECT`]) in base64; a text form field is a field, and its element
//! carries what is set for it ([`FORM`]). What is in either only the file
//! format knows: whoever copies or pastes hands in what writes or reads it.

use crate::chart::ChartSpec;
use crate::html::{HtmlTarget, PictureSkip, escape_text_into, push_attr};
use crate::html_tags::attr;
use crate::html_text::push_text;
use crate::{Block, DocumentTree, Field, FieldSource, ImageBlob};
use crate::{InlineKind, InlineObject, Paragraph};
use std::sync::Arc;

/// The object an element stands for; empty for one that cannot travel.
pub(crate) const OBJECT: &str = "data-nge-object";

/// What is set for the text form field whose text an element holds.
const FORM: &str = "data-nge-form";

/// The most objects of one copy that travel: more of them are a document,
/// which is sent as a file.
const MAX_OBJECTS: usize = 500;

/// The most bytes the settings of a form field are.
const MAX_FORM: usize = 64 << 10;

/// Writes for the clipboard what HTML has no element for; `None` for what
/// cannot travel.
pub trait ObjectWriter {
    fn object(&self, object: &InlineObject) -> Option<Vec<u8>>;

    /// What `field`, a text form field, was read from.
    fn form(&self, field: &FieldSource) -> Option<Vec<u8>>;
}

/// Reads what an [`ObjectWriter`] wrote. Its input is as untrusted as all
/// markup that is pasted.
pub trait ObjectReader {
    /// The names of the parts the object brings are new: `taken` says which
    /// are not.
    fn object(&self, bytes: &[u8], taken: &dyn Fn(&str) -> bool) -> Option<PastedObject>;

    fn form(&self, bytes: &[u8]) -> Option<FieldSource>;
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
    write: Option<&'a dyn ObjectWriter>,
    written: usize,
}

impl<'a> Objects<'a> {
    pub(crate) fn new(write: Option<&'a dyn ObjectWriter>) -> Self {
        Objects { write, written: 0 }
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
        let bytes = (self.written < MAX_OBJECTS)
            .then(|| write.object(object))
            .flatten()
            .filter(|bytes| bytes.len() <= *budget);
        self.written += 1;
        let value = bytes.map(|bytes| {
            *budget -= bytes.len();
            crate::base64::encode(&bytes)
        });
        out.push_str("<span");
        push_attr(out, OBJECT, value.as_deref().unwrap_or(""));
        out.push('>');
        true
    }

    /// The attribute with what is set for `field`; empty for any other field.
    pub(crate) fn form(&self, field: &Field) -> String {
        let mut out = String::new();
        if field.keyword() == "FORMTEXT"
            && let (Some(write), Some(source)) = (self.write, field.source.as_deref())
            && let Some(bytes) = write.form(source).filter(|bytes| bytes.len() <= MAX_FORM)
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
    match chart_of(object, Some(doc)) {
        Some(chart) => chart.description(),
        None => "Drawing".into(),
    }
}

/// The text a drawing or a chart shows, for a reader that cannot draw it.
pub fn push_shown_text(object: &InlineObject, doc: Option<&DocumentTree>, out: &mut String) {
    if let Some(chart) = chart_of(object, doc) {
        escape_text_into(&chart.label(), out);
        return;
    }
    let mut lines = 0;
    for shape in object.drawing.iter().flat_map(|d| &d.shapes) {
        if let Some(text) = &shape.text {
            push_story_text(&text.story.body, &mut lines, out);
        }
    }
}

/// The paragraphs of a story inside an object, one line each.
pub(crate) fn push_story_text(body: &[Block], lines: &mut usize, out: &mut String) {
    crate::nesting::for_each_paragraph_nested(body, &mut |_, p| {
        let text = p.text.replace('\u{FFFC}', "");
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
    /// The object the element of the tag `body` carries. `None`: its text is
    /// all that is pasted, and where it is meant to be one the paste says so.
    pub(crate) fn carried_object(&mut self, body: &str) -> Option<InlineObject> {
        let payload = attr(body, OBJECT)?;
        let read = self.objects?;
        let most = crate::media::MAX_CLIPBOARD_MEDIA_BYTES;
        let pasted = (payload.len() / 4 * 3 <= most)
            .then(|| crate::base64::decode(payload.trim()))
            .flatten()
            .filter(|bytes| !bytes.is_empty())
            .and_then(|bytes| read.object(&bytes, &|name| self.media.holds(name)));
        let Some(mut pasted) = pasted else {
            self.media.skipped.push(PictureSkip::Drawing);
            return None;
        };
        self.media.added.extend(pasted.parts);
        self.charts.extend(pasted.charts);
        for story in pasted.object.stories_mut() {
            /* The paragraph around it is another one. */
            story.host_range = None;
            if !story.unstyled {
                for_each_paragraph_mut(&mut story.body, &mut |p| self.restyle(p));
            }
        }
        Some(pasted.object)
    }

    /// What the element of the tag `body` says is set for the form field in
    /// it, when its code is `code`.
    pub(crate) fn carried_form(&self, body: &str, code: &str) -> Option<Box<FieldSource>> {
        let payload = attr(body, FORM).filter(|payload| payload.len() / 4 * 3 <= MAX_FORM)?;
        let bytes = crate::base64::decode(payload.trim())?;
        let form = self.objects?.form(&bytes)?;
        form.is_current(code).then(|| Box::new(form))
    }
}

/// `f` over the paragraphs of an object's story, in table cells too: it was
/// read from a file, which bounds how deep they nest.
fn for_each_paragraph_mut(blocks: &mut [Block], f: &mut impl FnMut(&mut Paragraph)) {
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
