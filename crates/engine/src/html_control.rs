//! Issue #1088 — content controls in HTML, both directions. Another program
//! reads the text that stands in one; a paste of our own finds the control on
//! the element around that text ([`CONTROL`]): its markup, which only the file
//! format writes and reads ([`crate::html_object`]).
//!
//! What a control names in other parts of its file (the data it is bound to,
//! the entry its prompt is from) is there in that file only. So the copy says
//! which ones it means ([`PARTS`]), and a document with others gets the control
//! without them; the prompt goes along as text ([`PROMPT`]). A control that is
//! moved keeps its id, a second one in the same document gets its own.

use crate::content_control::{self as cc, Another, ContentControl};
use crate::html::{HtmlTarget, push_attr};
use crate::html_object::Objects;
use crate::html_tags::attr;
use crate::text_input::sanitize_input_text_lossy;
use crate::{Block, BodyFragment, DocumentTree, MarkerRole, Paragraph, SourceMarker, SourceMarkup};
use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::rc::Rc;

/// The control an element stands for.
const CONTROL: &str = "data-nge-control";
/// Which parts of its file it may name ([`DocumentTree::parts_of_controls`]).
const PARTS: &str = "data-nge-control-parts";
/// The prompt of one that shows something else.
const PROMPT: &str = "data-nge-control-prompt";

/// The most bytes the markup of a control is: a long list has some.
const MAX_CONTROL: usize = 256 << 10;
/// The most characters of a prompt.
const MAX_PROMPT: usize = 2000;

/// What ends every control that comes in.
const CLOSE: &[u8] = b"</w:sdtContent></w:sdt>";

/// A paragraph's markers go by the place they have in their file, which is
/// below this, and so is what a cut makes of one ([`crate::control_split`]).
pub(crate) const PASTED: u32 = 1 << 29;

/// A control as the clipboard has it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CopiedControl {
    /// A main part whose only paragraph holds the empty control.
    pub markup: Vec<u8>,
    /// What it asks for while it is empty, when another part says so.
    pub prompt: Option<String>,
}

impl Objects<'_> {
    /// The attributes of the element around what is in the control that the
    /// markup `open` begins, whose `prompt` is known where it was filled in
    /// here. `None`: only what is in it is written.
    fn control(
        &self,
        open: &[u8],
        prompt: Option<&str>,
        source: Option<&DocumentTree>,
    ) -> Option<String> {
        let write = self.write.filter(|_| cc::is_control(open))?;
        if !self.one_more() {
            return None;
        }
        let copied = write.control(open)?;
        if copied.markup.len() > MAX_CONTROL {
            return None;
        }
        let mut out = String::new();
        push_attr(&mut out, CONTROL, &crate::base64::encode(&copied.markup));
        let parts = self
            .parts
            .get_or_init(|| source.and_then(DocumentTree::parts_of_controls));
        if let Some(parts) = parts {
            push_attr(&mut out, PARTS, parts);
        }
        if let Some(prompt) = prompt.or(copied.prompt.as_deref()) {
            push_attr(&mut out, PROMPT, prompt);
        }
        Some(out)
    }

    /// The controls in the text of `p` ([`crate::html::InlineWriter`]).
    pub(crate) fn controls_in(
        &self,
        p: &Paragraph,
        source: Option<&DocumentTree>,
    ) -> Vec<(u32, u32, String)> {
        let markup = p.source_markup.as_deref();
        let Some(markup) = markup.filter(|m| m.offsets_valid(p.text.len())) else {
            return Vec::new();
        };
        let all = &markup.markers;
        /* The pairs come inner first. */
        let pairs = cc::pairs(all).into_iter().rev();
        let written = pairs.filter_map(|(o, c)| {
            let prompt = all[o].placeholder.as_deref();
            let attributes = self.control(&all[o].xml, prompt, source)?;
            Some((all[o].at, all[c].at, attributes))
        });
        written.collect()
    }
}

/// The elements around blocks of one container that are open, by the ids of
/// their controls.
#[derive(Default)]
pub(crate) struct BlockControls(Vec<u32>);

impl BlockControls {
    /// The start tags of the controls that begin with `block`.
    pub(crate) fn begin(
        &mut self,
        block: &Block,
        objects: &Objects<'_>,
        source: Option<&DocumentTree>,
    ) -> String {
        let mut out = String::new();
        let Some(envelope) = block.body_xml() else {
            return out;
        };
        for part in &envelope.before {
            if let BodyFragment::Open { id, open_xml, .. } = part
                && let Some(attributes) =
                    objects.control(open_xml, envelope.placeholder_of(*id), source)
            {
                self.0.push(*id);
                out.push_str(&format!("<div{attributes}>"));
            }
        }
        out
    }

    /// The end tags of those that end with `block`, and of what is open in
    /// them.
    pub(crate) fn end(&mut self, block: &Block) -> String {
        let mut out = String::new();
        for part in block.body_xml().into_iter().flat_map(|e| &e.after) {
            if let BodyFragment::Close { id } = part
                && let Some(at) = self.0.iter().rposition(|open| open == id)
            {
                out.push_str(&"</div>".repeat(self.0.len() - at));
                self.0.truncate(at);
            }
        }
        out
    }

    /// The end tags of all that are left.
    pub(crate) fn end_all(self) -> String {
        "</div>".repeat(self.0.len())
    }
}

impl DocumentTree {
    /// What tells the parts of its file that a control here can name from those
    /// of another one; `None`: there are none.
    fn parts_of_controls(&self) -> Option<String> {
        let named = |name: &str| {
            name.starts_with("customXml/")
                || name.starts_with("docProps/")
                || name.contains("/glossary/")
        };
        let mut all = Vec::new();
        for part in &self.source_package.as_deref()?.entries {
            if named(&part.name) {
                all.extend_from_slice(part.name.as_bytes());
                all.extend_from_slice(&crate::package::sha256(&part.data));
            }
        }
        (!all.is_empty()).then(|| format!("{:016x}", cc::hash(&all)))
    }

    /// The ids of the content controls in every story.
    fn ids_of_all_controls(&self) -> HashSet<i64> {
        let mut found = Vec::new();
        for (_, blocks) in self.stories() {
            let all = cc::Reach::default();
            cc::walk(blocks.into_iter(), all, &mut Vec::new(), &mut found);
        }
        let controls = found.iter().filter_map(|f| ContentControl::parse(f.xml));
        controls.filter_map(|control| control.id).collect()
    }
}

/// What a paste knows of the controls where it lands.
#[derive(Default)]
pub(crate) struct Landing {
    /// None can stand there.
    pub refused: bool,
    /// The ids that are taken.
    taken: Option<HashSet<i64>>,
    parts: OnceCell<Option<String>>,
}

/// A control from the clipboard, as it will stand in the target, or the guide
/// over a word ([`crate::html_ruby`]).
#[derive(Debug)]
pub(crate) struct Carried {
    /// What its two ends know each other by.
    pub(crate) id: u32,
    pub(crate) open: Vec<u8>,
    pub(crate) close: &'static [u8],
    pub(crate) prompt: Option<String>,
}

impl Carried {
    /// The start of one that stands around blocks, and its prompt.
    pub(crate) fn around_blocks(&self) -> (BodyFragment, Option<String>) {
        let open = BodyFragment::Open {
            id: self.id,
            open_xml: self.open.clone(),
            close_xml: self.close.to_vec(),
        };
        (open, self.prompt.clone())
    }
}

/// An element that is a control, until its end tag.
pub(crate) struct HeldControl {
    pub control: Rc<Carried>,
    /// The paragraph it begins in ([`crate::html_reader`]).
    pub number: u32,
    /// The block it begins with, for one that stands around blocks.
    pub block: Option<usize>,
}

/// The ends of the controls in the text of a paragraph, in the order of the
/// markup: where, whose, and whether it begins there.
#[derive(Default)]
pub(crate) struct LineControls(Vec<(usize, Rc<Carried>, bool)>);

impl LineControls {
    /// `control` begins behind the first `at` bytes.
    pub(crate) fn begin(&mut self, at: usize, control: &Rc<Carried>) {
        self.0.push((at, Rc::clone(control), true));
    }

    /// `control` ends there; whether nothing is in it.
    pub(crate) fn end(&mut self, at: usize, control: &Rc<Carried>) -> bool {
        let mut begun = self.0.iter().filter(|(_, c, _)| Rc::ptr_eq(c, control));
        let empty = begun.next().is_some_and(|(from, ..)| *from == at);
        self.0.push((at, Rc::clone(control), false));
        empty
    }

    pub(crate) fn count(&self) -> usize {
        self.0.len()
    }

    /// Whether something that begins behind the first `slot` ends is not over.
    pub(crate) fn open_since(&self, slot: usize) -> bool {
        let since = self.0.get(slot..).unwrap_or_default();
        let (begun, over): (Vec<_>, Vec<_>) = since.iter().partition(|(_, _, begins)| *begins);
        begun.len() != over.len()
    }

    /// `around` stands around the text `word` and around all ends behind the
    /// first `slot`.
    pub(crate) fn stand_around(&mut self, slot: usize, word: Range<usize>, around: Rc<Carried>) {
        let slot = slot.min(self.0.len());
        self.0.insert(slot, (word.start, Rc::clone(&around), true));
        self.0.push((word.end, around, false));
    }

    /// The markup of the paragraph, whose text is `text` in the end: what came
    /// behind an end can have taken the space in front of it.
    pub(crate) fn finish(self, text: &str) -> Option<Box<SourceMarkup>> {
        let mut ends: HashMap<*const Carried, usize> = HashMap::new();
        for (_, control, _) in &self.0 {
            *ends.entry(Rc::as_ptr(control)).or_default() += 1;
        }
        let mut upto = text.len() as u32;
        let mut markers: Vec<SourceMarker> = Vec::new();
        for (at, control, begins) in self.0.iter().rev() {
            upto = upto.min(crate::snap_offset(text, *at as u32));
            if ends.get(&Rc::as_ptr(control)) != Some(&2) {
                continue;
            }
            let id = control.id;
            let close_xml = control.close.to_vec();
            let (xml, role) = if *begins {
                (control.open.clone(), MarkerRole::Open { id, close_xml })
            } else {
                (close_xml, MarkerRole::Close { id })
            };
            markers.push(SourceMarker {
                at: upto,
                xml,
                role,
                placeholder: control.prompt.clone().filter(|_| *begins),
                ..SourceMarker::default()
            });
        }
        markers.reverse();
        crate::control_copy::with_markers(markers, text.len() as u32)
    }
}

impl HtmlTarget<'_> {
    /// The fragment lands where no control can stand, when `none` says so:
    /// what is in them is pasted.
    pub fn without_controls(mut self, none: bool) -> Self {
        self.controls.refused = none;
        self
    }

    /// The control that the element of the tag `body` is.
    pub(crate) fn carried_control(&mut self, body: &str) -> Option<Rc<Carried>> {
        let payload = attr(body, CONTROL)?;
        let read = self.objects.filter(|_| !self.controls.refused)?;
        let doc = self.document()?;
        let mut open = read.control(&self.payload(&payload, MAX_CONTROL)?)?;
        let parts = self.controls.parts.get_or_init(|| doc.parts_of_controls());
        if parts.is_none() || attr(body, PARTS).as_deref() != parts.as_deref() {
            open = cc::without_parts(&open);
        }
        let control = ContentControl::parse(&open)?;
        let taken = self
            .controls
            .taken
            .get_or_insert_with(|| doc.ids_of_all_controls());
        if control.id.is_none_or(|id| !taken.insert(id)) {
            open = cc::as_another(&open, Another::Copy, taken)?;
        }
        let prompt = attr(body, PROMPT).map(|text| {
            let text = sanitize_input_text_lossy(&text);
            let signs = text.chars().map(|c| if c < ' ' { ' ' } else { c });
            signs.take(MAX_PROMPT).collect::<String>()
        });
        Some(Rc::new(Carried {
            id: PASTED | (cc::hash(&open) as u32 & (PASTED - 1)),
            open,
            close: CLOSE,
            prompt: prompt.filter(|text| !text.trim().is_empty()),
        }))
    }
}
