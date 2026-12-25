//! Issues #765 / #746 — `word/numbering.xml` as a save writes it.
//!
//! One list command used to have the whole part built again from the
//! engine's list definitions. Those hold what a list counts and shows by:
//! every level of the opened document lost its linked style, its picture
//! bullet and whatever else the model does not know, every definition its
//! `<w:nsid>`, name and style links. Now the package's part is PATCHED, like `styles.xml` (#371) and
//! `settings.xml` (#354):
//!
//! - what the editor added goes in at its schema position, new
//!   `<w:abstractNum>`s behind the last one and new `<w:num>`s behind the
//!   last of theirs, unless nothing in the document uses it (#746,
//!   [`NumberingDefinitions::for_save`]);
//! - a source definition that changed (the indents of a moved list) is
//!   spliced: the values that changed are re-written, nothing else;
//! - a level written anew into a num (the `<w:lvlOverride>` of a moved list
//!   that shares its definition, of a restarted one) is the source `<w:lvl>`
//!   it was copied from, with the changes spliced in, so it keeps what the
//!   model does not hold;
//! - every other byte is copied. No source definition is ever dropped.
//!
//! The same functions build the part from the model alone, for a package
//! that has none or whose part cannot be followed.

use super::part_edit::{Child, Edit, PartLayout, open_up, scan};
use super::ppr_splice::{
    Gen, SrcElement, by_name, parse_element, rewrap, splice_children, splice_ppr, splice_rpr,
};
use super::{emit_ppr, mint_root, ppr_children, push_escaped_attr, rpr_children};
use crate::parts::numbering::parse_numbering_xml;
use crate::schema::ct_rpr::{attr_val, rpr_child_rank};
use crate::schema::grab_bag::{NamespaceScope, bound_by_root};
use crate::schema::mce::NS_MC;
use engine::numbering::{
    AbstractNum, LevelPlace, LvlDef, LvlOverride, NumInstance, NumberingDefinitions,
};
use engine::{DocumentTree, ParaProperties};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// The numbering part this save of `doc` writes; `source` is the part its
/// lists were read from. `None` when that one stays as it is (or, with no
/// part, when the document has no list).
pub(super) fn saved_part(source: Option<&[u8]>, doc: &DocumentTree) -> Option<Vec<u8>> {
    let live = &doc.numbering;
    let Some(source) = source else {
        let saved = live.for_save(None, &doc.referenced_num_ids());
        return (!saved.num_instances.is_empty()).then(|| built_part(live, &saved));
    };
    if !live.dirty {
        return None;
    }
    let mut recorded = parse_numbering_xml(source).unwrap_or_default();
    recorded.style_nums.clone_from(&live.style_nums);
    let saved = live.for_save(Some(&recorded), &doc.referenced_num_ids());
    if saved.abstract_nums == recorded.abstract_nums
        && saved.num_instances == recorded.num_instances
    {
        return None;
    }
    Some(patched_part(source, &recorded, &saved).unwrap_or_else(|| built_part(live, &saved)))
}

/// `xml` with what `saved` adds to `recorded` (what the part reads as) or
/// changes in it. `None` when the part cannot be followed.
fn patched_part(
    xml: &[u8],
    recorded: &NumberingDefinitions,
    saved: &NumberingDefinitions,
) -> Option<Vec<u8>> {
    let layout = scan(xml, b"w:numbering")?;
    let source = Source::of(std::str::from_utf8(xml).ok()?, &layout, recorded);
    let mut edits = Vec::new();
    let mut added = String::new();
    for (id, abs) in sorted(&saved.abstract_nums) {
        match recorded.abstract_nums.get(id) {
            Some(rec) if rec == abs => {}
            Some(_) => {
                let slot = source.abstract_nums.get(id)?;
                edits.push(Edit::replace(slot.child, source.abstract_num(abs)));
            }
            None => added.push_str(&source.abstract_num(abs)),
        }
    }
    edits.push(insertion(
        &layout,
        b"w:abstractNum",
        &[b"w:num", b"w:numIdMacAtCleanup"],
        added,
    ));
    let mut added = String::new();
    for (id, num) in sorted(&saved.num_instances) {
        match recorded.num_instances.get(id) {
            Some(rec) if rec == num => {}
            Some(_) => {
                let slot = source.nums.get(id)?;
                edits.push(Edit::replace(slot.child, source.num(num)));
            }
            None => added.push_str(&source.num(num)),
        }
    }
    edits.push(insertion(
        &layout,
        b"w:num",
        &[b"w:numIdMacAtCleanup"],
        added,
    ));
    layout.apply(xml, edits)
}

/// `text` behind the root's last `own` element; with none, in front of the
/// first of the elements the schema puts `after` them.
fn insertion(layout: &PartLayout, own: &[u8], after: &[&[u8]], text: String) -> Edit {
    let children = &layout.children;
    match children.iter().rposition(|c| c.qname == own) {
        Some(last) => layout.insert_after(Some(last), text),
        None => layout.insert_before(
            children
                .iter()
                .position(|c| after.contains(&c.qname.as_slice())),
            text,
        ),
    }
}

/// Issue #1301 — a part with the lists `ids` of `doc` alone.
pub(crate) fn part_with(doc: &DocumentTree, ids: &BTreeSet<u32>) -> Vec<u8> {
    built_part(&doc.numbering, &doc.numbering.for_save(None, ids))
}

/// The part from the model alone, every abstract definition in front of the
/// nums that name it. A definition holds its levels itself (`live` knows
/// them): there may be no list style to refer to (issue #887).
fn built_part(live: &NumberingDefinitions, saved: &NumberingDefinitions) -> Vec<u8> {
    let nothing = NumberingDefinitions::default();
    let source = Source::none(&nothing);
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    );
    for (_, abs) in sorted(&saved.abstract_nums) {
        out.push_str(&source.abstract_num(&live.standalone(abs)));
    }
    for (_, num) in sorted(&saved.num_instances) {
        out.push_str(&source.num(num));
    }
    out.push_str("</w:numbering>");
    mint_root(out.into_bytes())
}

/// In id order: a save never depends on the map's own order.
fn sorted<T>(map: &HashMap<u32, T>) -> BTreeMap<&u32, &T> {
    map.iter().collect()
}

/// A source definition: where it sits and its text.
struct Slot<'a> {
    child: &'a Child,
    xml: &'a str,
}

/// The source part's definitions by id (of two with one id, the last: the
/// one that was read).
struct Source<'a> {
    recorded: &'a NumberingDefinitions,
    abstract_nums: HashMap<u32, Slot<'a>>,
    nums: HashMap<u32, Slot<'a>>,
    scope: NamespaceScope,
}

impl<'a> Source<'a> {
    fn none(nothing: &'a NumberingDefinitions) -> Self {
        Self {
            recorded: nothing,
            abstract_nums: HashMap::new(),
            nums: HashMap::new(),
            scope: NamespaceScope::default(),
        }
    }

    fn of(part: &'a str, layout: &'a PartLayout, recorded: &'a NumberingDefinitions) -> Self {
        let by_id = |name: &[u8], id: &[u8]| -> HashMap<u32, Slot<'a>> {
            let of_kind = layout.children.iter().filter(|c| c.qname == name);
            of_kind
                .filter_map(|child| {
                    let xml = part.get(child.start..child.end)?;
                    Some((number_attr(xml, id)?, Slot { child, xml }))
                })
                .collect()
        };
        Self {
            recorded,
            abstract_nums: by_id(b"w:abstractNum", b"w:abstractNumId"),
            nums: by_id(b"w:num", b"w:numId"),
            scope: layout.scope.clone(),
        }
    }

    /// `<w:abstractNum>` for `live`: its source element with the levels that
    /// changed spliced, or a new one.
    fn abstract_num(&self, live: &AbstractNum) -> String {
        let rec = self.recorded.abstract_nums.get(&live.id);
        let source = self
            .abstract_nums
            .get(&live.id)
            .and_then(|slot| parse_element(slot.xml, by_level));
        let mut children: Vec<Gen> = live
            .levels
            .iter()
            .map(|level| {
                let key = level_key("w:lvl", level.ilvl);
                let own = child(source.as_ref(), &key).zip(rec.and_then(|r| r.level(level.ilvl)));
                child_of(key, level_xml(level, own))
            })
            .collect();
        if source.is_none() {
            /* What Word's own list buttons write, and for `1.1` its schemes. */
            let kind = match live.levels.iter().any(quotes_another_level) {
                true => "multilevel",
                false => "hybridMultilevel",
            };
            let kind = val("w:multiLevelType", kind);
            children.insert(0, child_of("w:multiLevelType".into(), kind));
        }
        let tag = format!("<w:abstractNum w:abstractNumId=\"{}\"/>", live.id);
        element(source.as_ref(), &tag, &["w:lvl"], &children)
    }

    /// `<w:num>` for `live`: its source element with what changed spliced,
    /// or a new one.
    fn num(&self, live: &NumInstance) -> String {
        let rec = self.recorded.num_instances.get(&live.num_id);
        let source = self
            .nums
            .get(&live.num_id)
            .and_then(|slot| parse_element(slot.xml, by_level));
        let abstract_id = child(source.as_ref(), b"w:abstractNumId")
            .filter(|_| rec.is_some_and(|r| r.abstract_num_id == live.abstract_num_id))
            .map_or_else(
                || val("w:abstractNumId", live.abstract_num_id),
                str::to_owned,
            );
        let mut children = vec![child_of("w:abstractNumId".into(), abstract_id)];
        for o in &live.overrides {
            let key = level_key("w:lvlOverride", o.ilvl);
            let own = child(source.as_ref(), &key).zip(rec.and_then(|r| r.lvl_override(o.ilvl)));
            children.push(child_of(key, self.level_override(live, o, own)));
        }
        let tag = format!("<w:num w:numId=\"{}\"/>", live.num_id);
        let owned = ["w:abstractNumId", "w:lvlOverride"];
        element(source.as_ref(), &tag, &owned, &children)
    }

    /// `<w:lvlOverride>` for `live`, one of `num`'s; `own` is its source
    /// element and what that reads as.
    fn level_override(
        &self,
        num: &NumInstance,
        live: &LvlOverride,
        own: Option<(&str, &LvlOverride)>,
    ) -> String {
        let source = own.and_then(|(xml, _)| parse_element(xml, by_name));
        let rec = own.map(|(_, rec)| rec);
        let mut children = Vec::new();
        if let Some(start) = live.start_override {
            let xml = child(source.as_ref(), b"w:startOverride")
                .filter(|_| rec.is_some_and(|r| r.start_override == live.start_override))
                .map_or_else(|| val("w:startOverride", start), str::to_owned);
            children.push(child_of("w:startOverride".into(), xml));
        }
        if let Some(level) = &live.lvl {
            let xml = level_xml(level, self.level_source(num, live));
            children.push(child_of("w:lvl".into(), xml));
        }
        let tag = format!("<w:lvlOverride w:ilvl=\"{}\"/>", live.ilvl);
        element(
            source.as_ref(),
            &tag,
            &["w:startOverride", "w:lvl"],
            &children,
        )
    }

    /// The source `<w:lvl>` the level of `o`, one of `num`'s overrides, was
    /// made from, and what it reads as: the num's own, the one of the num a
    /// restart copied, else the abstract definition's, which may be a list
    /// style's (issue #887). A copy may only use the prefixes the root binds:
    /// its new place has other ancestors.
    fn level_source(&self, num: &NumInstance, o: &LvlOverride) -> Option<(&'a str, &'a LvlDef)> {
        let of_num = |id: u32| {
            let overriding = level_key("w:lvlOverride", o.ilvl);
            let own = parse_element(self.nums.get(&id)?.xml, by_level)?;
            let own = parse_element(child(Some(&own), &overriding)?, by_name)?;
            let rec = self.recorded.num_instances.get(&id)?.lvl_override(o.ilvl)?;
            Some((child(Some(&own), b"w:lvl")?, rec.lvl.as_ref()?))
        };
        let of_abstract = |id: u32| {
            let own = parse_element(self.abstract_nums.get(&id)?.xml, by_level)?;
            let rec = self.recorded.abstract_nums.get(&id)?.level(o.ilvl)?;
            Some((child(Some(&own), &level_key("w:lvl", o.ilvl))?, rec))
        };
        of_num(num.num_id).or_else(|| {
            o.lvl_from
                .and_then(of_num)
                .or_else(
                    || match self.recorded.level_place(num.abstract_num_id, o.ilvl)? {
                        LevelPlace::Num(id) => of_num(id),
                        LevelPlace::Definition(id) => of_abstract(id),
                    },
                )
                .filter(|(xml, _)| bound_by_root(xml.as_bytes(), &self.scope))
        })
    }
}

/// `<w:lvl>` for `live`: `source`'s element (with what it reads as) and only
/// what changed re-written, or a new one.
fn level_xml(live: &LvlDef, source: Option<(&str, &LvlDef)>) -> String {
    let spliced = source.and_then(|(xml, rec)| {
        if rec == live {
            return Some(xml.to_owned());
        }
        let mut source = parse_element(xml, by_name)?;
        if (&rec.num_fmt, &rec.lvl_text) != (&live.num_fmt, &live.lvl_text) {
            /* Word draws the picture in place of the marker chosen here. */
            source.children.retain(|c| c.qname != b"w:lvlPicBulletId");
        }
        let mut children = String::new();
        splice_children(
            &mut children,
            &source.children,
            &level_children(rec),
            &level_children(live),
            &|c| rank(&c.key),
            &|c, _, new| {
                let spliced = match c.qname.as_slice() {
                    b"w:pPr" => splice_ppr(
                        c.xml.as_bytes(),
                        &ppr_children(&paragraph_props(rec), None, None, None).items,
                        &ppr_children(&paragraph_props(live), None, None, None).items,
                    ),
                    b"w:rPr" => splice_rpr(c.xml, &look(rec), &look(live)),
                    _ => None,
                };
                spliced.unwrap_or_else(|| new.xml.clone())
            },
        );
        let mut out = String::new();
        rewrap(&source, &children, &mut out);
        Some(out)
    });
    spliced.unwrap_or_else(|| {
        let children: String = level_children(live).into_iter().map(|c| c.xml).collect();
        open_up(&format!("<w:lvl w:ilvl=\"{}\"/>", live.ilvl), &children)
    })
}

/// Does the level show the number of a level above it (`%1.%2`)?
fn quotes_another_level(l: &LvlDef) -> bool {
    let mut quoted = (1..=l.ilvl).map(|k| format!("%{k}"));
    l.num_fmt != engine::numbering::NumFmt::Bullet && quoted.any(|k| l.lvl_text.contains(&k))
}

/// What the model says of a level, as `<w:lvl>`'s children. `<w:pPr>` and
/// `<w:rPr>` are always listed (as nothing when the model has nothing for
/// them), so a source one is spliced, never dropped with what else it holds.
fn level_children(l: &LvlDef) -> Vec<Gen> {
    let mut out = vec![
        child_of("w:start".into(), val("w:start", l.start)),
        format_child(&l.num_fmt),
        child_of("w:lvlText".into(), val("w:lvlText", &l.lvl_text)),
    ];
    if let Some(after) = l.lvl_restart {
        out.push(child_of("w:lvlRestart".into(), val("w:lvlRestart", after)));
    }
    if let Some(style) = &l.style {
        out.push(child_of("w:pStyle".into(), val("w:pStyle", style)));
    }
    if l.is_legal {
        out.push(child_of("w:isLgl".into(), "<w:isLgl/>".into()));
    }
    if !l.suffix.is_default() {
        out.push(child_of("w:suff".into(), val("w:suff", l.suffix.token())));
    }
    if !l.align.is_default() {
        out.push(child_of("w:lvlJc".into(), val("w:lvlJc", l.align.token())));
    }
    let mut ppr = String::new();
    emit_ppr(&paragraph_props(l), None, None, None, None, &mut ppr);
    out.push(child_of("w:pPr".into(), ppr));
    let look: String = look(l).into_iter().map(|(_, xml)| xml).collect();
    let rpr = match look.as_str() {
        "" => String::new(),
        look => open_up("<w:rPr/>", look),
    };
    out.push(child_of("w:rPr".into(), rpr));
    engine::sort::by_key(&mut out, |c| c.rank);
    out
}

/// `<w:numFmt>`.
fn format_child(format: &engine::numbering::NumFmt) -> Gen {
    use engine::numbering::NumFmt;
    let NumFmt::Custom(pattern) = format else {
        return child_of("w:numFmt".into(), val("w:numFmt", format.token()));
    };
    child_of(CUSTOM_FORMAT.into(), pattern_format_xml(pattern, "decimal"))
}

/// The `<w:numFmt>` of a level, or of the notes, with a pattern of its own
/// (issues #889 / #1339): Word writes it beside the format to fall back to. The
/// bindings are inline, because the part's root need not have them.
pub(crate) fn pattern_format_xml(pattern: &str, fallback: &str) -> String {
    let mut escaped = String::new();
    push_escaped_attr(pattern, &mut escaped);
    format!(
        "<mc:AlternateContent xmlns:mc=\"{NS_MC}\">\
         <mc:Choice Requires=\"w14\" xmlns:w14=\"{W14}\">\
         <w:numFmt w:val=\"custom\" w:format=\"{escaped}\"/></mc:Choice>\
         <mc:Fallback><w:numFmt w:val=\"{fallback}\"/></mc:Fallback></mc:AlternateContent>"
    )
}

const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";
/// The child of a `<w:lvl>` that holds a pattern, at `<w:numFmt>`'s place.
const CUSTOM_FORMAT: &str = "mc:AlternateContent";

/// What the level gives its paragraphs (indents, tab stops), for the writer's
/// one `<w:ind>` and one `<w:tabs>`.
fn paragraph_props(l: &LvlDef) -> ParaProperties {
    ParaProperties {
        indent: l.indent,
        tab_stops: l.tab_stops.clone(),
        ..ParaProperties::default()
    }
}

/// Issue #886 — the number's own formatting, as `<w:rPr>`'s children in
/// schema order.
fn look(l: &LvlDef) -> Vec<(u16, String)> {
    let style = l.marker_style.as_deref();
    let mut out = style.map_or_else(Vec::new, |style| rpr_children(style).items);
    let rank = rpr_child_rank(b"w:rFonts");
    /* Issue #730 — the marker's face (a Word bullet's Symbol / Wingdings):
    the code in `<w:lvlText>` means nothing without it. */
    if let Some(face) = l.marker_font.as_deref()
        && out.iter().all(|(r, _)| *r != rank)
    {
        let mut name = String::new();
        push_escaped_attr(face, &mut name);
        out.push((
            rank,
            format!("<w:rFonts w:ascii=\"{name}\" w:hAnsi=\"{name}\" w:hint=\"default\"/>"),
        ));
    }
    engine::sort::by_key(&mut out, |(rank, _)| *rank);
    out
}

/// `<name w:val="value"/>`.
fn val(name: &str, value: impl ToString) -> String {
    let mut out = format!("<{name} w:val=\"");
    push_escaped_attr(&value.to_string(), &mut out);
    out.push_str("\"/>");
    out
}

fn child_of(key: Vec<u8>, xml: String) -> Gen {
    Gen {
        rank: rank(&key),
        key,
        xml,
    }
}

/// The text of `source`'s child `key`.
fn child<'a>(source: Option<&SrcElement<'a>>, key: &[u8]) -> Option<&'a str> {
    let children = &source?.children;
    children.iter().find(|c| c.key == key).map(|c| c.xml)
}

/// The element `tag` (as written with nothing in it) with `children` in it,
/// or `source` with its children named in `owned` replaced by them: one
/// whose text is the same stays in its place, and so does everything else.
fn element(source: Option<&SrcElement<'_>>, tag: &str, owned: &[&str], children: &[Gen]) -> String {
    let Some(source) = source else {
        let inside: String = children.iter().map(|c| c.xml.as_str()).collect();
        return open_up(tag, &inside);
    };
    let recorded: Vec<Gen> = source
        .children
        .iter()
        .filter(|c| owned.iter().any(|name| c.qname == name.as_bytes()))
        .map(|c| child_of(c.key.clone(), c.xml.to_owned()))
        .collect();
    let mut inside = String::new();
    splice_children(
        &mut inside,
        &source.children,
        &recorded,
        children,
        &|c| rank(&c.key),
        &|_, _, new| new.xml.clone(),
    );
    let mut out = String::new();
    rewrap(source, &inside, &mut out);
    out
}

/// `<w:lvl>` and `<w:lvlOverride>` are told apart by their level
/// ([`level_key`]), everything else by its name.
fn by_level(qname: &[u8], e: &BytesStart) -> Vec<u8> {
    match attr_val(e, b"w:ilvl").and_then(|v| v.trim().parse().ok()) {
        Some(level) => level_key(&String::from_utf8_lossy(qname), level),
        None => qname.to_vec(),
    }
}

fn level_key(name: &str, level: u8) -> Vec<u8> {
    format!("{name}@{level}").into_bytes()
}

/// Where the schema puts a child in its parent (CT_AbstractNum, CT_Num,
/// CT_NumLvl, CT_Lvl: no name has two places), the levels in order. A name
/// the schema does not know goes last.
fn rank(key: &[u8]) -> i64 {
    const ORDER: [&str; 22] = [
        "w:nsid",
        "w:multiLevelType",
        "w:tmpl",
        "w:name",
        "w:styleLink",
        "w:numStyleLink",
        "w:abstractNumId",
        "w:startOverride",
        "w:lvlOverride",
        "w:lvl",
        "w:start",
        "w:numFmt",
        "w:lvlRestart",
        "w:pStyle",
        "w:isLgl",
        "w:suff",
        "w:lvlText",
        "w:lvlPicBulletId",
        "w:legacy",
        "w:lvlJc",
        "w:pPr",
        "w:rPr",
    ];
    let key = String::from_utf8_lossy(key);
    let (name, level) = key.split_once('@').unwrap_or((&key, "0"));
    let name = if name == CUSTOM_FORMAT {
        "w:numFmt"
    } else {
        name
    };
    let place = ORDER.iter().position(|n| *n == name);
    let level: i64 = level.parse().unwrap_or(0);
    place.map_or(i64::MAX, |place| place as i64 * 256 + level)
}

/// The number in attribute `name` of the element `xml`.
fn number_attr(xml: &str, name: &[u8]) -> Option<u32> {
    let mut reader = Reader::from_str(xml);
    let (Event::Start(e) | Event::Empty(e)) = reader.read_event().ok()? else {
        return None;
    };
    attr_val(&e, name)?.trim().parse().ok()
}

#[cfg(test)]
#[path = "writer_heading_numbers_tests.rs"]
mod heading_numbers_tests;
#[cfg(test)]
#[path = "writer_list_choice_tests.rs"]
mod list_choice_tests;
#[cfg(test)]
#[path = "writer_list_format_tests.rs"]
mod list_format_tests;
#[cfg(test)]
#[path = "writer_list_style_link_tests.rs"]
mod list_style_link_tests;
#[cfg(test)]
#[path = "writer_numbering_tests.rs"]
mod tests;
