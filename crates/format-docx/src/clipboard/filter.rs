//! Issue #968 — what of an object's markup crosses the clipboard.
//!
//! A shape is kept as the bytes its file has for it, and those mean something
//! only in that file: prefixes are bound by its root, relationship ids by its
//! rels, a list or a style by its number or name. On a paste they are also
//! not to be trusted. So the markup is written anew, on the way out and on
//! the way in: the elements of the namespaces an object is made of, under the
//! prefixes every reader knows, declared on the object itself. What is of
//! another place (an annotation, a bookmark, a note), what a reviewer took
//! out, and whatever would fetch, run or link something is not written. What
//! an object names is asked of the [`Place`] it goes to, and without a part it
//! needs there is no object.

use crate::opc::limits::has_too_many_attributes;
use crate::parts::omml::has_whole_fields;
use crate::schema::ct_rpr::rpr_child_rank;
use crate::schema::family::{self, NsFamily};
use crate::schema::mce;
use crate::writer::{push_escaped, push_escaped_attr};
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::ResolveResult;
use quick_xml::reader::NsReader;
use std::collections::BTreeSet;

/// The most elements an object may have, and the most open at once: half of
/// what a part of the file it is saved in may nest (`opc::limits`).
const MAX_ELEMENTS: usize = 50_000;
const MAX_DEPTH: usize = 128;

/// Where an object goes.
pub(crate) trait Place {
    /// What names the relationship `id` of the object there; `None` for one
    /// that cannot come along.
    fn relationship(&mut self, id: &str) -> Option<String>;
    /// The address outside of the document behind `id`.
    fn address(&self, id: &str) -> Option<String>;
    fn has_style(&self, id: &str) -> bool;
    /// Whether the list `num_id` of the object is the one of that number.
    fn has_list(&mut self, num_id: &str) -> bool;
    /// Whether text goes along that nobody sees.
    fn takes_hidden(&self) -> bool;
    /// Whether an object can only stand in the line there (issue #1084).
    fn in_line(&self) -> bool {
        false
    }
    fn family(&self) -> NsFamily;
}

/// What the markup is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Markup {
    /// A main part whose first paragraph holds the object.
    Object,
    /// A chart part: what it names stays behind, and it is a chart still.
    Chart,
    /// A main part whose only paragraph holds an empty content control: what
    /// is in one is read as the text it is (issue #1088).
    Control,
    /// The same with a phonetic guide without its word (issue #1189).
    Guide,
    /// A styles part with nothing but definitions (issue #1301).
    Styles,
}

/// `xml` for `place`. `None`: nothing of it goes there.
pub(crate) fn filtered(xml: &[u8], markup: Markup, place: &mut dyn Place) -> Option<Vec<u8>> {
    let out = Filter::new(markup, true, place).run(xml)?;
    if has_whole_fields(out.as_bytes(), crosses) == Some(true) {
        return Some(out.into_bytes());
    }
    /* A field that begins or ends outside, or one a paste may not bring: the
    results are text. */
    let out = Filter::new(markup, false, place).run(xml)?;
    Some(out.into_bytes())
}

/// Whether a field with the instruction `code` may come along in an object.
fn crosses(code: &str) -> bool {
    let kind = code.split_ascii_whitespace().next().unwrap_or_default();
    engine::html_field::may_be_pasted(code)
        || ["FORMCHECKBOX", "FORMDROPDOWN"]
            .iter()
            .any(|form| form.eq_ignore_ascii_case(kind))
        || engine::is_safe_link_code(code)
}

/// A name with its namespace as the prefix every reader knows.
type Name = (&'static str, String);

const DIAGRAM: &str = "http://schemas.openxmlformats.org/drawingml/2006/diagram";
const CHART_EX: &str = "http://schemas.microsoft.com/office/drawing/2014/chartex";

/// The namespaces an object is made of.
pub(super) const PREFIXES: [&str; 19] = [
    "w", "r", "wp", "wp14", "w14", "w15", "a", "pic", "m", "mc", "v", "o", "w10", "wps", "wpg",
    "wpc", "c", "cx", "dgm",
];

pub(super) fn uri_of(prefix: &str) -> &'static str {
    let uri = match prefix {
        "c" => family::uri_for_prefix("c", NsFamily::Transitional),
        "cx" => Some(CHART_EX),
        "dgm" => Some(DIAGRAM),
        p => mce::conventional_uri(p),
    };
    uri.unwrap_or_default()
}

fn prefix_of(uri: &[u8]) -> Option<&'static str> {
    let uri = std::str::from_utf8(uri).ok()?;
    let uri = family::canonical(uri);
    PREFIXES.into_iter().find(|p| uri_of(p) == uri)
}

/// What becomes of an element.
enum Fate {
    Keep,
    /// Its content without the element.
    Content,
    /// A link to an address, written as the field Word has for one: it needs
    /// no row in the rels of the part it lands in.
    Link(String),
    Leave,
}

struct Open {
    /// `None`: only its content is written.
    name: Option<Name>,
    /// Where it starts in the markup written.
    start: usize,
    /// Something in it says that it does not go along.
    leave: bool,
    /// It was a link: the field around its content ends with it.
    link: bool,
}

struct Filter<'p> {
    place: &'p mut dyn Place,
    markup: Markup,
    fields: bool,
    out: String,
    open: Vec<Open>,
    /// The element that declares the namespaces of all that is in it: where
    /// they go in the markup, its place in `open`, and which they are.
    declaring: Option<(usize, usize, BTreeSet<&'static str>)>,
    paragraphs: usize,
}

const FIELD_END: &str = "<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>";

impl<'p> Filter<'p> {
    fn new(markup: Markup, fields: bool, place: &'p mut dyn Place) -> Self {
        Filter {
            place,
            markup,
            fields,
            out: String::new(),
            open: Vec::new(),
            declaring: None,
            paragraphs: 0,
        }
    }

    fn run(mut self, xml: &[u8]) -> Option<String> {
        let mut reader = NsReader::from_reader(xml);
        reader.config_mut().trim_text(false);
        let mut buf = Vec::new();
        let mut elements = 0;
        let mut root_seen = false;
        loop {
            match reader.read_event_into(&mut buf).ok()? {
                ref event @ (Event::Start(ref e) | Event::Empty(ref e)) => {
                    elements += 1;
                    if elements > MAX_ELEMENTS
                        || self.open.len() == MAX_DEPTH
                        || (self.open.is_empty() && root_seen)
                        || has_too_many_attributes(e)
                    {
                        return None;
                    }
                    root_seen = true;
                    let empty = matches!(event, Event::Empty(_));
                    if !self.element(&reader, e, empty)? && !empty {
                        let end = e.to_end().into_owned();
                        reader.read_to_end_into(end.name(), &mut Vec::new()).ok()?;
                    }
                }
                Event::End(_) => self.end()?,
                Event::Text(t) => self.text(&t.unescape().ok()?)?,
                Event::CData(t) => self.text(std::str::from_utf8(&t).ok()?)?,
                Event::Eof => break,
                Event::Comment(_) | Event::PI(_) | Event::Decl(_) => {}
                Event::DocType(_) => return None,
            }
            buf.clear();
        }
        (root_seen && self.open.is_empty()).then_some(self.out)
    }

    /// The names of the written elements around the next one, innermost first.
    fn around(&self) -> impl Iterator<Item = &Name> {
        self.open.iter().rev().filter_map(|o| o.name.as_ref())
    }

    fn inside(&self, prefix: &str, local: &str) -> bool {
        self.around()
            .next()
            .is_some_and(|(p, l)| *p == prefix && l == local)
    }

    /// The innermost open `prefix:local` does not go along.
    fn leave_out(&mut self, prefix: &str, local: &str) {
        let named = |o: &&mut Open| matches!(&o.name, Some((p, l)) if *p == prefix && l == local);
        if let Some(o) = self.open.iter_mut().rev().find(named) {
            o.leave = true;
        }
    }

    /// `Some(false)`: neither the element nor what is in it goes along.
    fn element(
        &mut self,
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
        empty: bool,
    ) -> Option<bool> {
        let (ns, local) = reader.resolve_element(e.name());
        let ResolveResult::Bound(ns) = ns else {
            return Some(false);
        };
        let Some(prefix) = prefix_of(ns.as_ref()) else {
            return Some(false);
        };
        let mut local = std::str::from_utf8(local.as_ref()).ok()?.to_owned();
        if prefix == "wp" && local == "anchor" && self.place.in_line() {
            local = "inline".into();
        }
        let name = (prefix, local);
        let start = self.out.len();
        match self.fate(&name, reader, e)? {
            Fate::Leave => return Some(false),
            Fate::Content if empty => {}
            Fate::Content => self.open.push(Open {
                name: None,
                start,
                leave: false,
                link: false,
            }),
            Fate::Link(_) if empty => {}
            Fate::Link(address) => {
                self.out
                    .push_str("<w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText xml:space=\"preserve\"> HYPERLINK ");
                let code = format!("\"{}\" ", address.replace('\\', "\\\\"));
                push_escaped(&code, &mut self.out);
                self.out.push_str(
                    "</w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>",
                );
                self.open.push(Open {
                    name: None,
                    start,
                    leave: false,
                    link: true,
                });
            }
            Fate::Keep => {
                self.out.push('<');
                self.out.push_str(name.0);
                self.out.push(':');
                self.out.push_str(&name.1);
                if self.declaring.is_none() && self.is_top(&name) {
                    let at = self.out.len();
                    self.declaring = Some((at, self.open.len(), BTreeSet::new()));
                }
                self.uses(name.0);
                if self.open.is_empty() && self.markup != Markup::Chart {
                    let w = family::uri_in(uri_of("w"), self.place.family());
                    self.out.push_str(&format!(" xmlns:w=\"{w}\""));
                }
                self.attributes(&name, reader, e)?;
                self.out.push_str(if empty { "/>" } else { ">" });
                self.open.push(Open {
                    name: Some(name),
                    start,
                    leave: false,
                    link: false,
                });
                if empty {
                    self.close();
                }
            }
        }
        Some(true)
    }

    /// How many written elements are open.
    fn depth(&self) -> usize {
        self.around().count()
    }

    /// Whether the next element is what the object is read from: a child of
    /// the paragraph's run, or a run-level choice of its own.
    fn is_top(&self, name: &Name) -> bool {
        match self.markup {
            Markup::Chart => true,
            Markup::Control | Markup::Guide => self.depth() == 3,
            /* Each goes into another part by itself. */
            Markup::Styles => self.depth() == 1,
            Markup::Object => match self.depth() {
                3 => name.0 == "mc",
                4 => self.inside("w", "r"),
                _ => false,
            },
        }
    }

    fn uses(&mut self, prefix: &'static str) {
        if let Some((_, _, used)) = &mut self.declaring {
            used.insert(prefix);
        }
    }

    fn end(&mut self) -> Option<()> {
        let written = self.open.last()?.name.as_ref();
        if let Some((prefix, local)) = written {
            let tag = format!("</{prefix}:{local}>");
            self.out.push_str(&tag);
        } else if self.open.last()?.link {
            self.out.push_str(FIELD_END);
        }
        self.close();
        Some(())
    }

    /// The innermost element is written.
    fn close(&mut self) {
        let Some(o) = self.open.pop() else { return };
        if o.leave {
            self.out.truncate(o.start);
        }
        let mine = |d: &(usize, usize, BTreeSet<&'static str>)| d.1 == self.open.len();
        let Some((at, _, used)) = self.declaring.take_if(|d| mine(d)) else {
            return;
        };
        if o.leave {
            return;
        }
        let family = self.place.family();
        let declared: String = used
            .into_iter()
            .filter(|p| *p != "w" || self.markup == Markup::Chart)
            .map(|p| format!(" xmlns:{p}=\"{}\"", family::uri_in(uri_of(p), family)))
            .collect();
        self.out.insert_str(at, &declared);
    }

    fn text(&mut self, text: &str) -> Option<()> {
        let structure = match self.markup {
            Markup::Object => 4,
            Markup::Chart => 1,
            Markup::Control | Markup::Styles => usize::MAX,
            /* In a text element of a run of the small text. */
            Markup::Guide => 8,
        };
        if self.depth() >= structure {
            push_escaped(text, &mut self.out);
            Some(())
        } else {
            text.trim().is_empty().then_some(())
        }
    }

    fn fate(&mut self, name: &Name, reader: &NsReader<&[u8]>, e: &BytesStart<'_>) -> Option<Fate> {
        let (prefix, local) = (name.0, name.1.as_str());
        /* What the object stands in. */
        match (self.markup, self.depth()) {
            (Markup::Chart, 0) => {
                return (prefix == "c" && local == "chartSpace").then_some(Fate::Keep);
            }
            (Markup::Object | Markup::Control | Markup::Guide, depth @ 0..=2) => {
                let want = ["document", "body", "p"][depth];
                if prefix == "w" && local == want {
                    self.paragraphs += usize::from(depth == 2);
                    return (self.paragraphs < 2).then_some(Fate::Keep);
                }
                let beside = depth > 0 && prefix == "w" && matches!(local, "sectPr" | "background");
                return beside.then_some(Fate::Leave);
            }
            (Markup::Object, 3) => {
                return Some(match (prefix, local) {
                    ("w", "r") | ("mc", "AlternateContent") => Fate::Keep,
                    ("w", "ins" | "moveTo" | "sdt" | "sdtContent" | "hyperlink" | "smartTag") => {
                        Fate::Content
                    }
                    _ => Fate::Leave,
                });
            }
            (Markup::Control, _) => return self.control_fate(name, reader, e),
            (Markup::Guide, _) => return self.guide_fate(name, reader, e),
            (Markup::Styles, 0) => {
                return (prefix == "w" && local == "styles").then_some(Fate::Keep);
            }
            (Markup::Styles, 1) => {
                let keep = prefix == "w" && local == "style";
                return Some(if keep { Fate::Keep } else { Fate::Leave });
            }
            (Markup::Styles, _) => return self.style_fate(name, reader, e),
            _ => {}
        }
        let keep_if = |yes: bool| if yes { Fate::Keep } else { Fate::Leave };
        Some(match (prefix, local) {
            (_, "extLst") => Fate::Leave,
            ("w", _) => self.word_fate(local, reader, e)?,
            ("mc", "AlternateContent" | "Fallback") => Fate::Keep,
            ("mc", "Choice") => keep_if(
                self.required(reader, e)
                    .is_some_and(|needs| !needs.is_empty()),
            ),
            ("mc", _) => Fate::Leave,
            (
                "a",
                "hlinkClick" | "hlinkHover" | "hlinkMouseOver" | "audioCd" | "audioFile"
                | "videoFile" | "wavAudioFile" | "quickTimeFile" | "snd",
            ) => Fate::Leave,
            /* The workbook of a chart, when it is there. */
            ("c", "externalData") => {
                let id = relationship_id(reader, e, "id");
                keep_if(id.is_some_and(|id| self.place.relationship(&id).is_some()))
            }
            ("c", "userShapes") => Fate::Leave,
            /* Where it floats, and how the text goes round it. */
            ("wp", "simplePos" | "positionH" | "positionV") | ("wp14", "sizeRelH" | "sizeRelV")
                if self.place.in_line() =>
            {
                Fate::Leave
            }
            ("wp", _) if self.place.in_line() && local.starts_with("wrap") => Fate::Leave,
            _ => Fate::Keep,
        })
    }

    /// A content control is what its properties say (ECMA-376 §17.5.2,
    /// [MS-DOCX] 2.4 and 2.5), and nothing else is one.
    fn control_fate(
        &mut self,
        (prefix, local): &Name,
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
    ) -> Option<Fate> {
        let local = local.as_str();
        if self.around().any(|(p, l)| *p == "w" && l == "rPr") {
            return self.run_property_fate((prefix, local), reader, e);
        }
        let around = self.around().next().map(|(p, l)| (*p, l.as_str()))?;
        let known: &[&str] = match (around, *prefix) {
            (("w", "p"), "w") => &["sdt"],
            (("w", "sdt"), "w") => &["sdtPr", "sdtEndPr", "sdtContent"],
            (("w", "sdtPr"), "w") => &[
                "rPr",
                "alias",
                "tag",
                "id",
                "lock",
                "placeholder",
                "temporary",
                "showingPlcHdr",
                "dataBinding",
                "label",
                "tabIndex",
                "equation",
                "comboBox",
                "date",
                "docPartObj",
                "docPartList",
                "dropDownList",
                "picture",
                "richText",
                "text",
                "citation",
                "group",
                "bibliography",
            ],
            (("w", "sdtPr"), "w14") => &["checkbox"],
            (("w", "sdtPr"), "w15") => &[
                "appearance",
                "color",
                "dataBinding",
                "repeatingSection",
                "repeatingSectionItem",
            ],
            (("w", "sdtEndPr"), "w") => &["rPr"],
            (("w", "placeholder"), "w") => &["docPart"],
            (("w", "comboBox" | "dropDownList"), "w") => &["listItem"],
            (("w", "date"), "w") => &["dateFormat", "lid", "storeMappedDataAs", "calendar"],
            (("w", "docPartObj" | "docPartList"), "w") => {
                &["docPartGallery", "docPartCategory", "docPartUnique"]
            }
            (("w14", "checkbox"), "w14") => &["checked", "checkedState", "uncheckedState"],
            (("w15", "repeatingSection"), "w15") => {
                &["sectionTitle", "doNotAllowInsertDeleteSection"]
            }
            _ => &[],
        };
        Some(match known.contains(&local) {
            true => Fate::Keep,
            false => Fate::Leave,
        })
    }

    /// What stands in the properties of a run.
    fn run_property_fate(
        &mut self,
        (prefix, local): (&str, &str),
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
    ) -> Option<Fate> {
        /* What is no run property ranks behind them all. */
        let known = |name: String| rpr_child_rank(name.as_bytes()) < u16::MAX - 1;
        match prefix {
            "w" if known(format!("w:{local}")) => self.word_fate(local, reader, e),
            "w14" => Some(Fate::Keep),
            _ => Some(Fate::Leave),
        }
    }

    /// A guide is how it stands and the runs of its small text (ECMA-376
    /// §17.3.3.25); what else can be in a run has no place in a line of small
    /// letters.
    fn guide_fate(
        &mut self,
        (prefix, local): &Name,
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
    ) -> Option<Fate> {
        let local = local.as_str();
        if self.around().any(|(p, l)| *p == "w" && l == "rPr") {
            return self.run_property_fate((prefix, local), reader, e);
        }
        let around = self.around().next().map(|(_, l)| l.as_str())?;
        let known: &[&str] = match (around, self.depth()) {
            ("p", _) => &["r"],
            ("r", 4) => &["rPr", "ruby"],
            ("r", _) => &["rPr", "t", "tab", "br", "cr", "noBreakHyphen"],
            ("ruby", _) => &["rubyPr", "rt", "rubyBase"],
            ("rubyPr", _) => &["rubyAlign", "hps", "hpsRaise", "hpsBaseText", "lid"],
            ("rt", _) => &["r"],
            _ => &[],
        };
        Some(match *prefix == "w" && known.contains(&local) {
            true => Fate::Keep,
            false => Fate::Leave,
        })
    }

    /// A definition says how text looks (ECMA-376 §17.7.4.17), and in what
    /// list it is; no text is in one, and who edited it when (`<w:rsid>`) is a
    /// matter of its file.
    fn style_fate(
        &mut self,
        (prefix, local): &Name,
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
    ) -> Option<Fate> {
        if self.around().any(|(p, l)| *p == "w" && l == "rPr") {
            return self.run_property_fate((prefix, local), reader, e);
        }
        match (*prefix, local.as_str()) {
            ("w", "p" | "r" | "tbl" | "sdt" | "customXml" | "smartTag" | "rsid") => {
                Some(Fate::Leave)
            }
            ("w", local) => self.word_fate(local, reader, e),
            _ => Some(Fate::Leave),
        }
    }

    fn word_fate(
        &mut self,
        local: &str,
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
    ) -> Option<Fate> {
        let value = || word_attribute(reader, e, "val");
        let known = |yes: bool| if yes { Fate::Keep } else { Fate::Leave };
        Some(match local {
            "ins" | "moveTo" if self.inside("w", "rPr") || self.inside("w", "trPr") => Fate::Leave,
            "ins" | "moveTo" | "sdt" | "sdtContent" | "customXml" | "smartTag" => Fate::Content,
            "del" | "moveFrom" | "delText" | "delInstrText" | "cellIns" | "cellDel"
            | "cellMerge" | "numberingChange" | "tblGridChange" => Fate::Leave,
            "sdtPr" | "sdtEndPr" | "customXmlPr" | "smartTagPr" => Fate::Leave,
            "altChunk" | "subDoc" | "control" | "movie" | "sectPr" | "contentPart" => Fate::Leave,
            "footnoteReference"
            | "endnoteReference"
            | "footnoteRef"
            | "endnoteRef"
            | "annotationRef"
            | "separator"
            | "continuationSeparator"
            | "commentReference"
            | "proofErr"
            | "lastRenderedPageBreak"
            | "entryMacro"
            | "exitMacro" => Fate::Leave,
            /* Bookmarks, comments, permissions, tracked moves. */
            _ if local.ends_with("Start") || local.ends_with("End") => Fate::Leave,
            _ if local.ends_with("PrChange") || local.ends_with("PrExChange") => Fate::Leave,
            "fldChar" | "instrText" => known(self.fields),
            "fldSimple" => {
                let code = word_attribute(reader, e, "instr").unwrap_or_default();
                if self.fields && crosses(code.trim()) {
                    Fate::Keep
                } else {
                    Fate::Content
                }
            }
            "hyperlink" => {
                let anchor = word_attribute(reader, e, "anchor");
                match (relationship_id(reader, e, "id"), anchor) {
                    (Some(id), anchor) => {
                        let mut address = self.place.address(&id).unwrap_or_default();
                        if let Some(place) = anchor.filter(|_| !address.contains('#')) {
                            address.push('#');
                            address.push_str(&place);
                        }
                        /* A quote would end the address in the code. */
                        match engine::openable_url(&address) {
                            Some(url) if !url.contains('"') => Fate::Link(url.to_owned()),
                            _ => Fate::Content,
                        }
                    }
                    (None, Some(_)) => Fate::Keep,
                    (None, None) => Fate::Content,
                }
            }
            "pStyle" | "rStyle" | "tblStyle" => {
                known(value().is_some_and(|id| self.place.has_style(&id)))
            }
            "numId" if self.inside("w", "numPr") => {
                /* 0 is Word's "in no list". */
                let id = value().unwrap_or_default();
                if id != "0" && !self.place.has_list(&id) {
                    self.leave_out("w", "numPr");
                }
                Fate::Keep
            }
            "vanish" if !self.place.takes_hidden() => {
                let on = !matches!(value().as_deref(), Some("0" | "false" | "off"));
                let mut around = self.around();
                let of_a_run = around.next().is_some_and(|(_, l)| l == "rPr")
                    && around.next().is_some_and(|(p, l)| *p == "w" && l == "r");
                drop(around);
                if on && of_a_run {
                    self.leave_out("w", "r");
                }
                Fate::Keep
            }
            _ => Fate::Keep,
        })
    }

    /// The prefixes an `<mc:Choice>` asks a reader to know, as they are
    /// written; `None` when one is not known here.
    fn required(&self, reader: &NsReader<&[u8]>, e: &BytesStart<'_>) -> Option<Vec<&'static str>> {
        let requires = e.try_get_attribute("Requires").ok()??;
        let requires = requires.unescape_value().ok()?;
        requires
            .split_ascii_whitespace()
            .map(|p| {
                let probe = format!("{p}:x");
                match reader
                    .resolve_element(quick_xml::name::QName(probe.as_bytes()))
                    .0
                {
                    ResolveResult::Bound(ns) => prefix_of(ns.as_ref()),
                    _ => None,
                }
            })
            .collect()
    }

    fn attributes(
        &mut self,
        name: &Name,
        reader: &NsReader<&[u8]>,
        e: &BytesStart<'_>,
    ) -> Option<()> {
        /* What is around text has no attributes but those of the text's markup. */
        let around_text = matches!(self.markup, Markup::Control | Markup::Guide);
        for a in e.attributes() {
            let a = a.ok()?;
            let key = a.key.as_ref();
            if key == b"xmlns" || key.starts_with(b"xmlns:") {
                continue;
            }
            let value = a.unescape_value().ok()?;
            if key == b"xml:space" {
                self.attribute(None, "space", &value);
                continue;
            }
            let (ns, local) = reader.resolve_attribute(a.key);
            let local = std::str::from_utf8(local.as_ref()).ok()?;
            let prefix = match ns {
                ResolveResult::Unbound => None,
                ResolveResult::Bound(ns) => match prefix_of(ns.as_ref()) {
                    Some(prefix) => Some(prefix),
                    None => continue,
                },
                ResolveResult::Unknown(_) => continue,
            };
            match (prefix, local) {
                (None, _) if around_text => {}
                /* A file, a page, a place to go to; another copy of the
                object in a format of its own. */
                (None, "src" | "href" | "target") => {}
                (Some("o"), "href" | "althref" | "relid" | "gfxdata" | "dgmlayoutmru") => {}
                /* Only this element was this element. */
                (Some("w14"), "paraId" | "textId") | (Some("wp14"), "anchorId" | "editId") => {}
                (Some("w"), id) if id.starts_with("rsid") => {}
                (Some("mc"), _) => {}
                (None, _) if name.0 == "wp" && name.1 == "inline" && !local.starts_with("dist") => {
                }
                (None, "Requires") if name.0 == "mc" => {
                    let needs = self.required(reader, e)?;
                    for p in &needs {
                        self.uses(p);
                    }
                    self.attribute(None, local, &needs.join(" "));
                }
                (None, "uri") => {
                    let uri = family::canonical(&value).into_owned();
                    let uri = family::to_family(&uri, self.place.family());
                    self.attribute(None, local, &uri);
                }
                (Some("r"), _) if value.is_empty() || around_text => {}
                (Some("r"), _) => {
                    match self.place.relationship(&value) {
                        Some(there) => self.attribute(prefix, local, &there),
                        /* The object is nothing without it. */
                        None if self.markup == Markup::Object
                            && !matches!(local, "link" | "href" | "pict") =>
                        {
                            return None;
                        }
                        None => {}
                    }
                }
                _ => self.attribute(prefix, local, &value),
            }
        }
        Some(())
    }

    fn attribute(&mut self, prefix: Option<&'static str>, local: &str, value: &str) {
        self.out.push(' ');
        if local == "space" && prefix.is_none() {
            self.out.push_str("xml:");
        }
        if let Some(prefix) = prefix {
            self.uses(prefix);
            self.out.push_str(prefix);
            self.out.push(':');
        }
        self.out.push_str(local);
        self.out.push_str("=\"");
        push_escaped_attr(value, &mut self.out);
        self.out.push('"');
    }
}

/// The attribute `local` of the namespace of `prefix`.
fn attribute_of(
    prefix: &str,
    reader: &NsReader<&[u8]>,
    e: &BytesStart<'_>,
    local: &str,
) -> Option<String> {
    e.attributes().flatten().find_map(|a| {
        let (ns, name) = reader.resolve_attribute(a.key);
        let ResolveResult::Bound(ns) = ns else {
            return None;
        };
        (name.as_ref() == local.as_bytes() && prefix_of(ns.as_ref()) == Some(prefix))
            .then(|| a.unescape_value().ok().map(|v| v.into_owned()))?
    })
}

fn word_attribute(reader: &NsReader<&[u8]>, e: &BytesStart<'_>, local: &str) -> Option<String> {
    attribute_of("w", reader, e, local)
}

fn relationship_id(reader: &NsReader<&[u8]>, e: &BytesStart<'_>, local: &str) -> Option<String> {
    attribute_of("r", reader, e, local).filter(|id| !id.is_empty())
}
