//! A list on the HTML clipboard: which list it is, and the number it shows.
//!
//! ## Which list (issue #970)
//!
//! `data-nge-list` names a list by its numId, and every document counts its
//! numIds from one: in another document that number is another list. So the
//! copy also says how to recognise its list ([`list_id`]): a hash of the
//! definition, then hashes of items the list keeps in its document. A paste
//! takes the numId ([`is_same_list`]) where the target's list of that number
//! still holds one of those items, or holds none at all and is defined alike
//! (the whole list was cut). Anything else is another document's list.
//!
//! Evidence instead of a document id: an id would have to be minted, kept in
//! the snapshot and replayed. This is a function of the document and the
//! fragment, so a replayed paste (`Command::Recover`) decides the same. Only
//! hashes travel: the text of an item that was not copied stays at home.
//!
//! ## What number (issue #993)
//!
//! Another application reads `start` and `type` ([`number_attributes`]). A
//! marker HTML has no format for (`1.1`, `(a)`) shows as the plain number:
//! written into the item's text it would stand beside the number every
//! editor that takes the list gives it.

use crate::numbering::{LvlDef, NumFmt, NumberingDefinitions};
use crate::{Block, DateLanguage, DocumentTree, ListItem, Paragraph, visit_rendered_paragraphs};
use std::collections::HashMap;
use std::fmt::Write as _;

/// `ul` for a bullet level of list `num_id`, else `ol` (a numbered level,
/// or a list `doc` does not define).
pub fn list_tag(doc: Option<&DocumentTree>, num_id: u32, ilvl: u8) -> &'static str {
    let bullet = doc
        .and_then(|d| d.numbering.level_for(num_id, ilvl))
        .is_none_or(|lvl| lvl.num_fmt == NumFmt::Bullet);
    if bullet { "ul" } else { "ol" }
}

struct OpenList {
    tag: &'static str,
    num_id: u32,
    ilvl: u8,
    rtl: bool,
    /// How far in its items stand.
    start: i32,
}

/// The list elements open while paragraphs are written in order, for the
/// clipboard (issue #714) and the HTML export (issue #977): one element per
/// level, so the NESTING depth is the level (a level skipped on the way
/// down opens an unmarked `<li>` holding the deeper list). Every open list
/// holds exactly one open `<li>`.
pub struct OpenLists {
    open: Vec<OpenList>,
    /// The markup around the lists runs from the right.
    around: bool,
}

impl OpenLists {
    /// None yet, in markup that runs from the right or not.
    pub fn new(around: bool) -> Self {
        OpenLists {
            open: Vec::new(),
            around,
        }
    }

    /// Whether what is written next stands in markup that runs from the
    /// right.
    pub fn rtl(&self) -> bool {
        self.open.last().map_or(self.around, |top| top.rtl)
    }

    /// How far in the innermost list puts its items.
    pub fn start(&self) -> i32 {
        self.open.last().map_or(0, |top| top.start)
    }

    /// Everything up to and with the `<li` of `item`, an item of a `tag`
    /// ([`list_tag`]) that runs from the right (`rtl`) or not and whose text
    /// stands `start` in. `attributes` adds to each list element it opens,
    /// told whether that is the item's own and how much further in than the
    /// one around it that puts its items.
    pub fn next_item(
        &mut self,
        item: ListItem,
        tag: &'static str,
        rtl: bool,
        start: i32,
        attributes: &mut dyn FnMut(bool, i32, &mut String),
        out: &mut String,
    ) {
        let ilvl = item.ilvl.min(8);
        while self.open.last().is_some_and(|top| {
            top.ilvl > ilvl || (top.ilvl == ilvl && (top.num_id != item.num_id || top.tag != tag))
        }) {
            self.close_one(out);
        }
        if self.open.last().is_some_and(|top| top.ilvl == ilvl) {
            out.push_str("</li>");
        } else {
            let from = self.open.last().map_or(0, |top| top.ilvl + 1);
            for lvl in from..=ilvl {
                out.push('<');
                out.push_str(tag);
                /* The room for the markers is on the list's own start side. */
                if rtl != self.rtl() {
                    out.push_str(if rtl { " dir=\"rtl\"" } else { " dir=\"ltr\"" });
                }
                let around = self.start();
                let start = if lvl == ilvl {
                    start.max(around)
                } else {
                    around
                };
                attributes(lvl == ilvl, start - around, out);
                out.push('>');
                self.open.push(OpenList {
                    tag,
                    num_id: item.num_id,
                    ilvl: lvl,
                    rtl,
                    start,
                });
                if lvl < ilvl {
                    out.push_str("<li style=\"list-style-type:none\">");
                }
            }
        }
        out.push_str("<li");
    }

    /// The list is over: anything but an item follows, or nothing.
    pub fn close(&mut self, out: &mut String) {
        while !self.open.is_empty() {
            self.close_one(out);
        }
    }

    fn close_one(&mut self, out: &mut String) {
        if let Some(l) = self.open.pop() {
            out.push_str("</li></");
            out.push_str(l.tag);
            out.push('>');
        }
    }
}

/// Items named per list. One that is still there is enough.
const MAX_WITNESSES: usize = 16;

/// The highest letter / roman number looked for behind a marker.
const MAX_SPELLED: i32 = 1_000;

fn hash(text: &str) -> u32 {
    let h = text.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
    });
    (h ^ (h >> 32)) as u32
}

/// A mark of how the list `num_id` counts and looks: the same for two lists
/// of one definition.
pub fn definition(defs: &NumberingDefinitions, num_id: u32) -> Option<u32> {
    let num = defs.num_instances.get(&num_id)?;
    defs.abstract_nums.get(&num.abstract_num_id)?;
    let levels: Vec<_> = defs.definition_levels(num.abstract_num_id).collect();
    Some(hash(&format!("{levels:?}{:?}", num.overrides)))
}

/// The items of `blocks` that count with `num_id`; an empty one tells
/// nothing.
fn items<'a>(
    blocks: impl IntoIterator<Item = &'a Block>,
    defs: &NumberingDefinitions,
    num_id: u32,
) -> Vec<u32> {
    let mut out = Vec::new();
    visit_rendered_paragraphs(blocks, &mut Vec::new(), 0, &mut |_, p: &'a Paragraph| {
        let text = p.text.trim();
        if !text.is_empty()
            && p.list_item
                .is_some_and(|li| li.num_id == num_id || defs.count_together(li.num_id, num_id))
        {
            out.push(hash(text));
        }
    });
    out
}

/// The `data-nge-list-id` of `doc`'s list `num_id` in a copy of `copied`:
/// the items that stay behind, which a cut leaves too; the copied ones when
/// they are all there is.
pub(crate) fn list_id(doc: &DocumentTree, num_id: u32, copied: &[Block]) -> Option<String> {
    let definition = definition(&doc.numbering, num_id)?;
    let taken = items(copied, &doc.numbering, num_id);
    let mut left: HashMap<u32, usize> = HashMap::new();
    for h in &taken {
        *left.entry(*h).or_default() += 1;
    }
    let mut stay = items(doc.blocks.iter(), &doc.numbering, num_id);
    stay.retain(|h| match left.get_mut(h) {
        Some(n) if *n > 0 => {
            *n -= 1;
            false
        }
        _ => true,
    });
    let mut id = format!("{definition:08x}");
    let witnesses = if stay.is_empty() { taken } else { stay };
    for h in witnesses.iter().take(MAX_WITNESSES) {
        let _ = write!(id, " {h:08x}");
    }
    Some(id)
}

/// Is `doc`'s list `num_id` the one a fragment calls `id` ([`list_id`])?
pub(crate) fn is_same_list(doc: &DocumentTree, num_id: u32, id: &str) -> bool {
    let mut hashes = id
        .split_ascii_whitespace()
        .filter_map(|h| u32::from_str_radix(h, 16).ok());
    let copied_from = hashes.next();
    let here = items(doc.blocks.iter(), &doc.numbering, num_id);
    if here.is_empty() {
        return copied_from.is_some() && copied_from == definition(&doc.numbering, num_id);
    }
    hashes.any(|h| here.contains(&h))
}

/// ` start="3" type="a"` for the `<ol>` that `p`, `item` of `doc`, opens.
pub fn number_attributes(doc: &DocumentTree, p: &Paragraph, item: ListItem) -> String {
    let mut out = String::new();
    let Some(level) = doc.numbering.level_for(item.num_id, item.ilvl) else {
        return out;
    };
    if let Some(n) = p
        .resolved_marker
        .as_deref()
        .and_then(|marker| shown_number(level, marker, doc.marker_language(p)))
        .filter(|n| *n != 1)
    {
        let _ = write!(out, " start=\"{n}\"");
    }
    let kind = match level.num_fmt {
        NumFmt::LowerLetter => "a",
        NumFmt::UpperLetter => "A",
        NumFmt::LowerRoman => "i",
        NumFmt::UpperRoman => "I",
        _ => return out,
    };
    let _ = write!(out, " type=\"{kind}\"");
    out
}

/// The number of its own level in the marker `level` renders: what stands
/// where `<w:lvlText>` says `%N`; `language` is the one its words are in.
fn shown_number(level: &LvlDef, marker: &str, language: DateLanguage) -> Option<i32> {
    let own = format!("%{}", level.ilvl + 1);
    let (before, after) = level.lvl_text.split_once(&own)?;
    let head = marker.strip_suffix(after)?;
    let number = match before.rfind('%') {
        None => head.strip_prefix(before)?,
        /* Behind another level's number (`%1.%2`): past what parts them. */
        Some(i) => {
            let between = before.get(i + 2..).filter(|s| !s.is_empty())?;
            head.rsplit_once(between)?.1
        }
    };
    number
        .parse()
        .ok()
        .or_else(|| (1..=MAX_SPELLED).find(|n| level.num_fmt.spell(*n, language) == number))
}

#[cfg(test)]
#[path = "html_list_tests.rs"]
mod tests;
