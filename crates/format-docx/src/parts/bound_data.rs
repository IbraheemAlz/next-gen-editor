//! Issue #1190 — the parts whose values content controls show
//! (`engine::data_binding`): the document's properties and the custom XML
//! parts. [`stored`] says what stands at a place, [`write_into`] puts there
//! what an edit made of it. Only the bytes of the value change; a comment, a
//! space or a prefix of the source stays.
//!
//! A part is found by its store id. Word gives the two property parts a fixed
//! one and finds them by their relationship; every other part has a properties
//! part of its own with the id (`<ds:datastoreItem ds:itemID>`, ECMA-376 Part 1
//! §22.5.2.1), whatever the files are called.

use crate::opc::limits::{PackageLimits, has_too_many_attributes};
use crate::opc::part_names::target_candidates;
use crate::opc::relationships::{TargetMode, parse_relationships};
use crate::opc::word_file::source_of;
use crate::parts::core_props::{CP, DCTERMS};
use crate::parts::document::strip_utf8_bom;
use crate::writer::{push_escaped, push_escaped_attr};
use engine::SourcePackage;
use engine::data_binding::{BoundPlace, BoundStep, BoundValue};
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{Namespace, ResolveResult};
use quick_xml::reader::NsReader;
use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;

const CORE_STORE: &str = "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}";
const APP_STORE: &str = "{6668398D-A668-4E3E-A5EB-62B293D839F1}";
const XSI: &[u8] = b"http://www.w3.org/2001/XMLSchema-instance";

/// What stands at a place of a package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stored {
    Value(String),
    /// Nothing yet: a document property that was never set. Writing it makes
    /// the element.
    Missing,
    /// No part has the store id, or it holds no such element: nothing fills
    /// the control in, its own words stand.
    Nowhere,
    /// Something this editor does not write into: an element with elements
    /// inside, a part in another encoding, a package without properties.
    Unusable,
}

/// The parts of a package by name.
type Parts<'p> = Vec<(&'p str, &'p [u8])>;

fn part<'p>(parts: &Parts<'p>, name: &str) -> Option<&'p [u8]> {
    let found = parts.iter().find(|(n, _)| *n == name)?;
    Some(found.1)
}

/// The parts the relationships part `name` relates to by a type that ends
/// with one of `kinds` (the two spellings of the format differ in front).
fn related(parts: &Parts<'_>, name: &str, kinds: &[&str]) -> Vec<String> {
    let rels = part(parts, name).and_then(|xml| parse_relationships(xml).ok());
    let rels = rels.map(|r| r.items).unwrap_or_default();
    rels.iter()
        .filter(|r| r.target_mode == TargetMode::Internal)
        .filter(|r| kinds.iter().any(|k| r.rel_type.ends_with(k)))
        .filter_map(|r| target_candidates(&source_of(name), &r.target).ok())
        .filter_map(|names| names.into_iter().find(|n| part(parts, n).is_some()))
        .collect()
}

/// The `ds:itemID` of a custom XML properties part.
fn item_id(xml: &[u8]) -> Option<String> {
    let mut reader = NsReader::from_reader(strip_utf8_bom(xml));
    loop {
        match reader.read_event().ok()? {
            Event::Start(tag) | Event::Empty(tag) => {
                if has_too_many_attributes(&tag) {
                    return None;
                }
                let mut attrs = tag.attributes().flatten();
                let id = attrs.find(|a| a.key.local_name().as_ref() == b"itemID")?;
                return Some(id.unescape_value().ok()?.trim().to_uppercase());
            }
            Event::Eof => return None,
            _ => {}
        }
    }
}

/// The name of the part the store id `store` (in capitals) stands for.
fn part_of(parts: &Parts<'_>, store: &str) -> Option<String> {
    const ROOT: &str = "_rels/.rels";
    let own = match store {
        CORE_STORE => Some(["/metadata/core-properties"].as_slice()),
        APP_STORE => Some(["/extended-properties", "/extendedProperties"].as_slice()),
        _ => None,
    };
    if let Some(kinds) = own {
        return related(parts, ROOT, kinds).into_iter().next();
    }
    let mut rels = parts.iter().filter(|(name, _)| name.ends_with(".rels"));
    rels.find_map(|(name, _)| {
        let props = related(parts, name, &["/customXmlProps"]);
        let mut ids = props.iter().filter_map(|p| item_id(part(parts, p)?));
        ids.any(|id| id == store)
            .then(|| source_of(name))
            .filter(|item| part(parts, item).is_some())
    })
}

/// What a path leads to in a part.
enum Found {
    /// `value` stands in `at`; what replaces it is written by `spell`.
    Value {
        at: Range<usize>,
        value: String,
        spell: Spell,
    },
    /// The root is the path's, the element below it is not there: it goes in
    /// at the byte.
    NotThere {
        at: usize,
        name: String,
        declare: bool,
    },
    Nothing,
    Unusable,
}

/// How a value is spelled where it stands.
enum Spell {
    Text,
    Attribute,
    /// The element is `<name/>`, `at` its tail: a value opens it.
    Empty(String),
}

struct Way<'w> {
    steps: &'w [BoundStep],
    /// How many of the open elements are the way's, from the root.
    on: usize,
    /// How many elements below the deepest of them had the next step's name.
    seen: u32,
}

impl Way<'_> {
    /// Whether an element that starts below `depth` open ones is the next on
    /// the way.
    fn steps_on(&mut self, depth: usize, ns: &ResolveResult<'_>, tag: &BytesStart<'_>) -> bool {
        let Some(step) = self.steps.get(self.on).filter(|_| depth == self.on) else {
            return false;
        };
        let namespace = match ns {
            ResolveResult::Bound(Namespace(uri)) => *uri,
            _ => b"",
        };
        let same = tag.local_name().as_ref() == step.name.as_bytes()
            && namespace == step.namespace.as_bytes();
        self.seen += u32::from(same);
        let next = same && self.seen == step.index;
        if next {
            self.on += 1;
            self.seen = 0;
        }
        next
    }
}

/// Where `tag`'s attribute stands in `body`, without its quotes.
fn attribute(
    reader: &NsReader<&[u8]>,
    body: &[u8],
    tag: &BytesStart<'_>,
    (namespace, name): (&[u8], &[u8]),
) -> Option<(Range<usize>, String)> {
    let found = tag.attributes().flatten().find(|a| {
        let (ns, local) = reader.resolve_attribute(a.key);
        let ns = match ns {
            ResolveResult::Bound(Namespace(uri)) => uri,
            _ => b"",
        };
        ns == namespace && local.as_ref() == name
    })?;
    let value = found.unescape_value().ok()?.into_owned();
    /* The reader works on `body` itself, so a value it did not have to copy
    is a piece of it. */
    let Cow::Borrowed(raw) = found.value else {
        return None;
    };
    let from = (raw.as_ptr() as usize).checked_sub(body.as_ptr() as usize)?;
    let to = from + raw.len();
    (to <= body.len()).then_some((from..to, value))
}

/// Issue #1393 — data are not measured when a file is opened: whoever reads
/// them stops at `tag`, `depth` elements deep, where it is past the limits of a
/// part.
fn is_past_limits(depth: usize, tag: &BytesStart<'_>) -> bool {
    depth == PackageLimits::DEFAULT.max_xml_depth || has_too_many_attributes(tag)
}

/// Follow `place` in `body`, a part without its byte-order mark. The second
/// answer is where the element says that it is nil, with the space in front.
fn follow(body: &[u8], place: &BoundPlace) -> Option<(Found, Option<Range<usize>>)> {
    std::str::from_utf8(body).ok()?;
    let unusable = || Some((Found::Unusable, None));
    let mut reader = NsReader::from_reader(body);
    let mut way = Way {
        steps: &place.steps,
        on: 0,
        seen: 0,
    };
    let mut depth = 0;
    /* Of the element at the end of the way: where its content starts, what it
    says so far. */
    let mut target: Option<(usize, String, Option<Range<usize>>)> = None;
    let mut root: Option<(String, bool)> = None;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().ok()?;
        let end = reader.buffer_position() as usize;
        match event {
            Event::Decl(decl) => {
                if let Some(Ok(encoding)) = decl.encoding()
                    && !encoding.eq_ignore_ascii_case(b"utf-8")
                    && !encoding.eq_ignore_ascii_case(b"us-ascii")
                {
                    return unusable();
                }
            }
            Event::DocType(_) => return unusable(),
            Event::Start(_) | Event::Empty(_) if target.is_some() => return unusable(),
            Event::Start(ref tag) | Event::Empty(ref tag) => {
                if is_past_limits(depth, tag) {
                    return unusable();
                }
                let empty = matches!(event, Event::Empty(_));
                let (ns, _) = reader.resolve_element(tag.name());
                let on_way = way.steps_on(depth, &ns, tag);
                if depth == 0 {
                    root = child_name(&reader, place);
                }
                if on_way && way.on == way.steps.len() {
                    if let Some((namespace, name)) = &place.attribute {
                        let name = (namespace.as_bytes(), name.as_bytes());
                        let found = attribute(&reader, body, tag, name);
                        let found = found.map_or(Found::Nothing, |(at, value)| Found::Value {
                            at,
                            value,
                            spell: Spell::Attribute,
                        });
                        return Some((found, None));
                    }
                    let nil = attribute(&reader, body, tag, (XSI, b"nil")).map(|(at, _)| {
                        let name = body[..at.start].iter().rposition(u8::is_ascii_whitespace);
                        let mut from = name.unwrap_or(at.start);
                        while from > 0 && body[from - 1].is_ascii_whitespace() {
                            from -= 1;
                        }
                        from..at.end + 1
                    });
                    if empty {
                        let name = String::from_utf8_lossy(tag.name().as_ref()).into_owned();
                        let found = Found::Value {
                            at: end - 2..end,
                            value: String::new(),
                            spell: Spell::Empty(name),
                        };
                        return Some((found, nil));
                    }
                    target = Some((end, String::new(), nil));
                } else if on_way && empty {
                    return Some((Found::Nothing, None));
                }
                depth += usize::from(!empty);
            }
            Event::Text(t) => {
                if let Some((_, text, _)) = &mut target {
                    text.push_str(&t.unescape().ok()?);
                }
            }
            Event::CData(t) => {
                if let Some((_, text, _)) = &mut target {
                    text.push_str(std::str::from_utf8(&t).ok()?);
                }
            }
            Event::End(_) => {
                depth = depth.checked_sub(1)?;
                if let Some((from, value, nil)) = target {
                    let found = Found::Value {
                        at: from..start,
                        value,
                        spell: Spell::Text,
                    };
                    return Some((found, nil));
                }
                if depth < way.on {
                    /* The element the next step had to be in is over. */
                    let new = root.filter(|_| depth == 0 && way.steps.len() == 2);
                    let found = new.map_or(Found::Nothing, |(name, declare)| Found::NotThere {
                        at: start,
                        name,
                        declare,
                    });
                    return Some((found, None));
                }
            }
            Event::Eof => return Some((Found::Nothing, None)),
            _ => {}
        }
    }
}

/// How a child of the root (just read) spells the name of the last step, and
/// whether it has to declare its own prefix.
fn child_name(reader: &NsReader<&[u8]>, place: &BoundPlace) -> Option<(String, bool)> {
    let step = place.steps.last()?;
    for (prefix, Namespace(uri)) in reader.prefixes() {
        if uri == step.namespace.as_bytes() {
            return Some(match prefix {
                quick_xml::name::PrefixDeclaration::Default => (step.name.clone(), false),
                quick_xml::name::PrefixDeclaration::Named(p) => (
                    format!("{}:{}", String::from_utf8_lossy(p), step.name),
                    false,
                ),
            });
        }
    }
    Some((format!("ns0:{}", step.name), true))
}

/// A property part takes an element it does not have; a custom XML part is
/// somebody's own document and does not.
fn grows(place: &BoundPlace) -> bool {
    let first = place.steps.get(1).is_none_or(|s| s.index == 1);
    first && place.attribute.is_none() && matches!(&*place.store, CORE_STORE | APP_STORE)
}

/// `\r\n` and `\r` are one line end to an XML reader.
fn one_line_end(text: String) -> String {
    match text.contains('\r') {
        true => text.replace("\r\n", "\n").replace('\r', "\n"),
        false => text,
    }
}

/// Whether `place` is the document's author (`dc:creator`).
pub fn is_author(place: &BoundPlace) -> bool {
    let name = place.steps.last().map(|s| (&*s.namespace, &*s.name));
    place.store == CORE_STORE && name == Some(("http://purl.org/dc/elements/1.1/", "creator"))
}

/// What stands at `place`, in the package the document was opened from.
pub fn stored(package: Option<&SourcePackage>, place: &BoundPlace) -> Stored {
    let entries = package.into_iter().flat_map(|p| &p.entries);
    let parts: Parts<'_> = entries.map(|e| (&*e.name, &*e.data)).collect();
    let Some(name) = part_of(&parts, &place.store) else {
        /* Word always has the two property parts, empty ones if need be. */
        return match grows(place) {
            true => Stored::Unusable,
            false => Stored::Nowhere,
        };
    };
    let xml = part(&parts, &name).unwrap_or_default();
    match (follow(strip_utf8_bom(xml), place), grows(place)) {
        (Some((Found::Value { value, .. }, _)), _) => Stored::Value(one_line_end(value)),
        (Some((Found::NotThere { .. }, _)), true) => Stored::Missing,
        (Some((Found::NotThere { .. } | Found::Nothing, _)), false) => Stored::Nowhere,
        _ => Stored::Unusable,
    }
}

/// A name as an element and a step have it: its namespace, its local part.
type Name<'n> = (&'n [u8], &'n [u8]);

/// The ways to many places of one part, joined where they are the same.
#[derive(Default)]
struct Junction<'w> {
    /// The next steps by their name: a number for the name, and where the
    /// first, the second ... element of it leads.
    next: HashMap<Name<'w>, (usize, HashMap<u32, usize>)>,
    /// The places whose way ends here, by their number.
    here: Vec<usize>,
}

/// An open element on the ways: its junction, and how many elements of each
/// name it had so far.
struct OnWay {
    junction: usize,
    /// By the number of the name.
    seen: HashMap<usize, u32>,
}

/// What stands at the places `asked` of one part, read once (issue #1416): a
/// form has hundreds of fields in one part, and [`follow`] reads it for one.
struct Survey<'w> {
    places: &'w [&'w BoundPlace],
    ways: Vec<Junction<'w>>,
    found: HashMap<usize, Stored>,
    /// How many places have no answer yet.
    left: usize,
}

impl<'w> Survey<'w> {
    fn of(places: &'w [&'w BoundPlace], asked: &[usize]) -> Self {
        let mut ways = vec![Junction::default()];
        for &i in asked {
            let mut at = 0;
            for step in &places[i].steps {
                let name = (step.namespace.as_bytes(), step.name.as_bytes());
                let new = ways.len();
                let next = &mut ways[at].next;
                let number = next.len();
                let (_, leads) = next.entry(name).or_insert_with(|| (number, HashMap::new()));
                at = *leads.entry(step.index).or_insert(new);
                if at == new {
                    ways.push(Junction::default());
                }
            }
            ways[at].here.push(i);
        }
        Self {
            places,
            ways,
            found: HashMap::new(),
            left: asked.len(),
        }
    }

    fn answer(&mut self, i: usize, says: Stored) {
        if let Entry::Vacant(place) = self.found.entry(i) {
            place.insert(says);
            self.left -= 1;
        }
    }

    /// The element at `junction` is over: what was not found in it is not
    /// there. `root` when it was the root and had room for a child.
    fn is_over(&mut self, junction: usize, root: bool) {
        let mut below = vec![junction];
        while let Some(at) = below.pop() {
            let next = self.ways[at].next.values();
            below.extend(next.flat_map(|(_, leads)| leads.values()));
            for i in self.ways[at].here.clone() {
                let place = self.places[i];
                let says = match (grows(place), root && place.steps.len() == 2) {
                    (true, true) => Stored::Missing,
                    (true, false) => Stored::Unusable,
                    (false, _) => Stored::Nowhere,
                };
                self.answer(i, says);
            }
        }
    }

    /// Read `body`, a part without its byte-order mark. `None` where it can
    /// be read no further; what has no answer by then is unusable.
    fn read(&mut self, body: &[u8]) -> Option<()> {
        std::str::from_utf8(body).ok()?;
        let places = self.places;
        let mut reader = NsReader::from_reader(body);
        let at = |junction| OnWay {
            junction,
            seen: HashMap::new(),
        };
        let mut open: Vec<OnWay> = vec![at(0)];
        let mut depth = 0_usize;
        /* The places the open element is the value of, what it says so far. */
        let mut target: Option<(Vec<usize>, String)> = None;
        while self.left > 0 {
            count_event();
            let event = reader.read_event().ok()?;
            match event {
                Event::Decl(decl) => {
                    if let Some(Ok(encoding)) = decl.encoding()
                        && !encoding.eq_ignore_ascii_case(b"utf-8")
                        && !encoding.eq_ignore_ascii_case(b"us-ascii")
                    {
                        return None;
                    }
                }
                Event::DocType(_) => return None,
                Event::Start(ref tag) | Event::Empty(ref tag) => {
                    if is_past_limits(depth, tag) {
                        return None;
                    }
                    for i in target.take().map(|(places, _)| places).unwrap_or_default() {
                        self.answer(i, Stored::Unusable);
                    }
                    let empty = matches!(event, Event::Empty(_));
                    let (ns, local) = reader.resolve_element(tag.name());
                    let namespace = match ns {
                        ResolveResult::Bound(Namespace(uri)) => uri,
                        _ => b"",
                    };
                    let name = (namespace, local.into_inner());
                    let is_on = open.len() == depth + 1;
                    let above = open.last_mut().filter(|_| is_on);
                    let next = above.and_then(|above| {
                        let (number, leads) = self.ways[above.junction].next.get(&name)?;
                        let seen = above.seen.entry(*number).or_default();
                        *seen += 1;
                        leads.get(seen).copied()
                    });
                    if let Some(junction) = next {
                        let mut says = Vec::new();
                        for i in self.ways[junction].here.clone() {
                            let place: &BoundPlace = places[i];
                            match &place.attribute {
                                Some((ns, name)) => {
                                    let name = (ns.as_bytes(), name.as_bytes());
                                    let value = attribute(&reader, body, tag, name);
                                    let value = value.map(|(_, v)| Stored::Value(one_line_end(v)));
                                    self.answer(i, value.unwrap_or(Stored::Nowhere));
                                }
                                None if empty => self.answer(i, Stored::Value(String::new())),
                                None => says.push(i),
                            }
                        }
                        if empty {
                            self.is_over(junction, false);
                        } else {
                            open.push(at(junction));
                            target = (!says.is_empty()).then(|| (says, String::new()));
                        }
                    }
                    depth += usize::from(!empty);
                }
                Event::Text(t) => {
                    if let Some((_, text)) = &mut target {
                        match t.unescape() {
                            Ok(piece) => text.push_str(&piece),
                            Err(_) => {
                                for i in target.take().map(|(all, _)| all).unwrap_or_default() {
                                    self.answer(i, Stored::Unusable);
                                }
                            }
                        }
                    }
                }
                Event::CData(t) => {
                    if let Some((_, text)) = &mut target {
                        text.push_str(std::str::from_utf8(&t).ok()?);
                    }
                }
                Event::End(_) => {
                    depth = depth.checked_sub(1)?;
                    if let Some((places, text)) = target.take() {
                        let text = one_line_end(text);
                        for i in places {
                            self.answer(i, Stored::Value(text.clone()));
                        }
                    }
                    if open.len() > depth + 1
                        && let Some(over) = open.pop()
                    {
                        self.is_over(over.junction, depth == 0);
                    }
                }
                Event::Eof => {
                    self.is_over(0, false);
                    return Some(());
                }
                _ => {}
            }
        }
        Some(())
    }
}

#[cfg(test)]
thread_local! {
    /// How many pieces of XML the tests made [`Survey`] read.
    static EVENTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn count_event() {
    #[cfg(test)]
    EVENTS.with(|n| n.set(n.get() + 1));
}

/// The part each store id stands for, of those that say theirs in a part of
/// properties.
fn items(parts: &Parts<'_>) -> HashMap<String, String> {
    let mut found = HashMap::new();
    for (name, _) in parts.iter().filter(|(name, _)| name.ends_with(".rels")) {
        let item = source_of(name);
        if part(parts, &item).is_none() {
            continue;
        }
        for props in related(parts, name, &["/customXmlProps"]) {
            if let Some(id) = part(parts, &props).and_then(item_id) {
                found.entry(id).or_insert_with(|| item.clone());
            }
        }
    }
    found
}

/// What stands at each of `places` ([`stored`]), in their order. Every part is
/// read once, however many places are in it.
pub fn stored_at(package: Option<&SourcePackage>, places: &[&BoundPlace]) -> Vec<Stored> {
    let entries = package.into_iter().flat_map(|p| &p.entries);
    let parts: Parts<'_> = entries.map(|e| (&*e.name, &*e.data)).collect();
    let items = items(&parts);
    let mut stores: HashMap<&str, Vec<usize>> = HashMap::new();
    for (i, place) in places.iter().enumerate() {
        stores.entry(&place.store).or_default().push(i);
    }
    let mut out = vec![Stored::Unusable; places.len()];
    for (store, asked) in stores {
        let name = match store {
            CORE_STORE | APP_STORE => part_of(&parts, store),
            _ => items.get(store).cloned(),
        };
        let Some(name) = name else {
            for i in asked.into_iter().filter(|&i| !grows(places[i])) {
                out[i] = Stored::Nowhere;
            }
            continue;
        };
        let mut survey = Survey::of(places, &asked);
        let _ = survey.read(strip_utf8_bom(part(&parts, &name).unwrap_or_default()));
        for i in asked {
            if let Some(says) = survey.found.remove(&i) {
                out[i] = says;
            }
        }
    }
    out
}

/// `xml` with `value` at `place`; `None` when it says that already, or takes
/// no value there.
fn with_value(xml: &[u8], place: &BoundPlace, value: &str) -> Option<Vec<u8>> {
    let body = strip_utf8_bom(xml);
    let bom = xml.len() - body.len();
    let (found, nil) = follow(body, place)?;
    let mut text = String::new();
    let at = match found {
        Found::Value { value: old, .. } if one_line_end(old.clone()) == value => return None,
        Found::Value { at, spell, .. } => {
            match spell {
                Spell::Text => push_escaped(value, &mut text),
                Spell::Attribute => {
                    push_escaped_attr(value, &mut text);
                    for (c, spelled) in [('\'', "&apos;"), ('\n', "&#10;"), ('\t', "&#9;")] {
                        text = text.replace(c, spelled);
                    }
                }
                Spell::Empty(name) => {
                    text.push('>');
                    push_escaped(value, &mut text);
                    text.push_str(&format!("</{name}>"));
                }
            }
            at
        }
        Found::NotThere { at, name, declare } if grows(place) && !value.is_empty() => {
            let namespace = &place.steps.last()?.namespace;
            text.push_str(&format!("<{name}"));
            if declare {
                text.push_str(" xmlns:ns0=\"");
                push_escaped_attr(namespace, &mut text);
                text.push('"');
            }
            /* A date of the core properties says how it is written, by a name
            of its own namespace (ECMA-376 Part 2 §11.1). */
            if namespace == DCTERMS {
                text.push_str(&format!(
                    " xmlns:dcterms=\"{DCTERMS}\" \
                     xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
                     xsi:type=\"dcterms:W3CDTF\""
                ));
            }
            text.push('>');
            push_escaped(value, &mut text);
            text.push_str(&format!("</{name}>"));
            at..at
        }
        _ => return None,
    };
    let mut out = xml[..bom + at.start].to_vec();
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&xml[bom + at.end..]);
    /* A value in an element that says it has none (`xsi:nil`). */
    if let Some(nil) = nil.filter(|_| !value.is_empty()) {
        out.drain(bom + nil.start..bom + nil.end);
    }
    Some(out)
}

/// The part with the core properties in a package, as the package names it.
pub(crate) fn core_part_name(entries: &[(String, Vec<u8>)]) -> Option<String> {
    let parts: Parts<'_> = entries.iter().map(|(n, d)| (&**n, &**d)).collect();
    part_of(&parts, CORE_STORE)
}

/// The core properties `xml` with `value` in the element `name`. `None`: it is
/// there already, or the part is none this editor writes into.
pub(crate) fn with_core_value(
    xml: &[u8],
    namespace: &str,
    name: &str,
    value: &str,
) -> Option<Vec<u8>> {
    let step = |(namespace, name): (&str, &str)| BoundStep {
        namespace: namespace.to_owned(),
        name: name.to_owned(),
        index: 1,
    };
    let place = BoundPlace {
        store: CORE_STORE.to_owned(),
        steps: [(CP, "coreProperties"), (namespace, name)].map(step).into(),
        attribute: None,
    };
    with_value(xml, &place, value)
}

/// The document's core properties (`docProps/core.xml`), with the values the
/// edits gave them.
pub fn core_part<'x>(xml: &'x [u8], changed: &[BoundValue]) -> Cow<'x, [u8]> {
    let of_core = changed.iter().filter(|v| v.place.store == CORE_STORE);
    of_core.fold(Cow::Borrowed(xml), |xml, v| {
        let new = with_value(&xml, &v.place, &v.value);
        new.map_or(xml, Cow::Owned)
    })
}

/// Put what the edits made of the values into the parts of a package. A part
/// whose values are the source's stays as it is.
pub(crate) fn write_into(entries: &mut [(String, Vec<u8>)], changed: &[BoundValue]) {
    for BoundValue { place, value } in changed {
        let parts: Parts<'_> = entries.iter().map(|(n, d)| (&**n, &**d)).collect();
        let Some(name) = part_of(&parts, &place.store) else {
            continue;
        };
        let new = part(&parts, &name).and_then(|xml| with_value(xml, place, value));
        if let (Some(new), Some((_, xml))) = (new, entries.iter_mut().find(|(n, _)| *n == name)) {
            *xml = new;
        }
    }
}

#[cfg(test)]
#[path = "bound_data_tests.rs"]
mod tests;
