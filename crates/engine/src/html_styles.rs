//! Issue #1301 — the styles of a copied text go along with it.
//!
//! What a style says only the file format can write, so the first element of a
//! copy carries a small package ([`STYLES`], base64) with the definitions its
//! text names and those they lean on (`<w:basedOn>`, `<w:next>`, `<w:link>`),
//! with their lists ([`ObjectWriter::styles`]). Two kinds stay behind: a style
//! of Word's that says what Word says, which every document knows by its id,
//! and the default style of each kind, whose place the target's own takes (the
//! package says which one that is).
//!
//! A paste looks for a style by its NAME, whatever its id:
//!
//! 1. the target's style of that name, whatever it looks like;
//! 2. a style of Word's that the menu of every new document has, in one that
//!    comes from no file;
//! 3. the definition the copy brings, under its id where that is free here.
//!
//! What a brought style leans on is looked for in the same way. Text that goes
//! into another paragraph is in that one's style: a style that came along and
//! that nothing is in goes again ([`DocumentTree::without_idle_styles`]). The
//! package is as untrusted as all pasted markup: the reader of files reads it,
//! once, and only where the target lacks a style.

use crate::builtin_styles::BUILTIN_PARAGRAPH_STYLES;
use crate::builtin_table_styles::{self as tables, TABLE_NORMAL};
use crate::char_styles::{DEFAULT_CHARACTER_STYLE, OFFERED_CHARACTER_STYLES};
use crate::html::{HtmlTarget, push_attr};
use crate::html_object::{ObjectWriter, unpacked};
use crate::html_para::PStyle;
use crate::html_tags::{attr, next_tag};
use crate::nesting::for_each_block_within;
use crate::own_styles::{is_style_name, may_be_its_id};
use crate::{
    Block, CharacterStyle, DocumentTree, ListItem, NumPr, ParaProperties, ParagraphStyle,
    TableStyle,
};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

/// The styles of a copy, on its first element.
pub(crate) const STYLES: &str = "data-nge-styles";

/// The most styles a copy takes along, and the most bytes they are.
const MAX_STYLES: usize = 500;
const MAX_BYTES: usize = 256 << 10;

/// What a style formats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Kind {
    Paragraph,
    Character,
    Table,
}

/* ---- writing ----------------------------------------------------------- */

/// `html`, the copy of `blocks` of `source`, with the styles they are in.
pub(crate) fn with_styles<'a>(
    mut html: String,
    blocks: impl Iterator<Item = &'a Block>,
    source: &DocumentTree,
    write: Option<&dyn ObjectWriter>,
) -> String {
    let first = next_tag(&html, 0).filter(|tag| !tag.end);
    let place = first.map(|tag| tag.at + 1 + tag.name.len());
    if let Some((write, place)) = write.zip(place) {
        let named = source.styles_to_bring(blocks);
        let bytes = (!named.is_empty()).then(|| write.styles(&named)).flatten();
        if let Some(bytes) = bytes.filter(|bytes| bytes.len() <= MAX_BYTES) {
            let mut attribute = String::new();
            push_attr(&mut attribute, STYLES, &crate::base64::encode(&bytes));
            html.insert_str(place, &attribute);
        }
    }
    html
}

/// Add the styles `block` is in to `named`; what stands in it aside.
fn styles_named_by<'b>(block: &'b Block, named: &mut HashSet<&'b str>) {
    match block {
        Block::Paragraph(p) => {
            named.extend(p.style_id.as_deref());
            let runs = p.spans.iter().map(|run| &run.style);
            let looks = runs.chain(p.mark_style.as_deref());
            named.extend(looks.filter_map(|look| look.char_style.as_deref()));
        }
        Block::Table(t) => named.extend(t.props.table_style_id.as_deref()),
    }
}

impl DocumentTree {
    /// The ids of the styles `blocks` are in that another document may lack,
    /// and of all those lean on.
    fn styles_to_bring<'b>(&self, blocks: impl Iterator<Item = &'b Block>) -> BTreeSet<&str> {
        let mut named: HashSet<&str> = HashSet::new();
        for_each_block_within(blocks, &mut |block| styles_named_by(block, &mut named));
        let named = named.into_iter().filter_map(|id| self.own_id_of(id));
        let mut open: Vec<&str> = named.collect();
        /* Which ones, if they are too many, is the same every time. */
        crate::sort::natural(&mut open);
        let mut out = BTreeSet::new();
        while let Some(id) = open.pop() {
            if out.len() == MAX_STYLES {
                break;
            }
            if !self.is_known_everywhere(id) && out.insert(id) {
                let leans = self.leans_on(id);
                open.extend(leans.filter_map(|(_, id)| self.own_id_of(id)));
            }
        }
        out
    }

    /// `id` as long as the document lives.
    fn own_id_of(&self, id: &str) -> Option<&str> {
        let paragraphs = self.styles.get_key_value(id).map(|(id, _)| id);
        let characters = || self.char_styles.get_key_value(id).map(|(id, _)| id);
        let tables = || self.table_styles.get_key_value(id).map(|(id, _)| id);
        let id = paragraphs.or_else(characters).or_else(tables)?;
        Some(id)
    }

    /// What the definition of the style `id` names.
    fn leans_on(&self, id: &str) -> impl Iterator<Item = (Kind, &str)> {
        use Kind::{Character, Paragraph, Table};
        let paragraphs = self.styles.get(id).map(|s| {
            [
                (Paragraph, &s.based_on),
                (Paragraph, &s.next),
                (Character, &s.link),
            ]
        });
        let characters = self.char_styles.get(id);
        let characters = characters.map(|s| [(Character, &s.based_on), (Paragraph, &s.link)]);
        let tables = self.table_styles.get(id).map(|s| (Table, &s.based_on));
        let all = paragraphs.into_iter().flatten();
        let all = all.chain(characters.into_iter().flatten()).chain(tables);
        all.filter_map(|(kind, id)| Some((kind, id.as_deref()?)))
    }

    /// Whether nothing has to be said of the style `id`: nobody defines it, it
    /// is the default one of its kind, or Word's as Word has it.
    fn is_known_everywhere(&self, id: &str) -> bool {
        if let Some(own) = self.styles.get(id) {
            let default = self.style_cascade().default_style();
            let normal = default.map_or("Normal", |s| s.id.as_str());
            return own.is_default
                || self.builtin_style(id, normal).is_some_and(|word| {
                    let gallery = own.gallery;
                    let link = own.link.clone();
                    *own == ParagraphStyle {
                        gallery,
                        link,
                        ..word
                    }
                });
        }
        if let Some(own) = self.char_styles.get(id) {
            let default = self.default_char_style_id();
            let default = default.as_deref().unwrap_or(DEFAULT_CHARACTER_STYLE);
            let as_word = self.builtin_char_style(id, default).is_some_and(|word| {
                let gallery = own.gallery;
                *own == CharacterStyle { gallery, ..word }
            });
            /* The other half of a style of paragraphs goes with it. */
            let half = id.strip_suffix("Char").filter(|_| own.link.is_some());
            let half = half.filter(|of| own.link.as_deref() == Some(of));
            return own.is_default
                || as_word
                || half.is_some_and(|of| {
                    self.styles.contains_key(of) && self.is_known_everywhere(of)
                });
        }
        if let Some(own) = self.table_styles.get(id) {
            let word = tables::builtin_table_style(id, self.theme.as_deref());
            return own.is_default
                || word.is_some_and(|word| {
                    let based_on = own.based_on.clone();
                    *own == TableStyle { based_on, ..word }
                });
        }
        true
    }
}

/* ---- reading ----------------------------------------------------------- */

/// The styles a copy brings, and what became of them here.
#[derive(Default)]
pub(crate) struct Brought {
    /// As the markup has them, until the first one is looked for.
    payload: Option<String>,
    copy: Option<Rc<DocumentTree>>,
    /// The target's id for each, `None` for one that can be none here.
    given: HashMap<(Kind, String), Option<String>>,
    /// The list here for a list of theirs.
    lists: HashMap<u32, u32>,
}

impl Brought {
    /// What the copy `html` brings.
    pub(crate) fn of(html: &str) -> Self {
        let mut payload = None;
        if html.contains(STYLES) {
            let mut from = 0;
            while let Some(tag) = next_tag(html, from) {
                payload = attr(tag.body, STYLES).map(|styles| styles.into_owned());
                if payload.is_some() {
                    break;
                }
                from = tag.after;
            }
        }
        Brought {
            payload,
            ..Brought::default()
        }
    }

    /// Whether the target has a list more by them.
    pub(crate) fn grew(&self) -> bool {
        !self.lists.is_empty()
    }
}

impl HtmlTarget<'_> {
    /// The document the copy's styles were read into.
    pub(crate) fn copied_styles(&mut self) -> Option<Rc<DocumentTree>> {
        if let Some(payload) = self.brought.payload.take() {
            let reader = self.objects;
            let read = reader.and_then(|reader| reader.styles(&unpacked(&payload, MAX_BYTES)?));
            self.brought.copy = read.map(Rc::new);
        }
        self.brought.copy.clone()
    }

    /// The target's id for the style `id` of the copy, defined with all it
    /// leans on where the target lacks it (module docs). `None` where the copy
    /// says nothing of it.
    pub(crate) fn brought_style(&mut self, kind: Kind, id: &str) -> Option<String> {
        let copy = self.copied_styles()?;
        copy.style_name(kind, id)?;
        let first = (kind, id.to_owned());
        if !self.brought.given.contains_key(&first) {
            let mut doc = self.styles()?.clone();
            if self.bring(&copy, first.clone(), &mut doc) {
                self.styled = Some(doc);
            }
        }
        self.brought.given.get(&first).cloned().flatten()
    }

    /// Give the style `first` of `copy`, and all it leans on, a place in
    /// `doc`; whether that is another document now. A list of work, no
    /// recursion: how far they lean on each other is up to whoever wrote them.
    fn bring(
        &mut self,
        copy: &DocumentTree,
        first: (Kind, String),
        doc: &mut DocumentTree,
    ) -> bool {
        let before = doc.styles_in_all();
        let mut new: Vec<(Kind, String, String)> = Vec::new();
        let mut taken = None;
        let mut open = vec![first];
        while let Some((kind, id)) = open.pop() {
            if self.brought.given.contains_key(&(kind, id.clone())) {
                continue;
            }
            let mut here = doc.style_like(copy, kind, &id);
            if here.is_none() && self.brought.given.len() < MAX_STYLES {
                let taken = taken.get_or_insert_with(|| doc.style_ids_taken());
                here = doc.define_like(copy, kind, &id, taken);
                if let Some(here) = &here {
                    let leans = copy.leans_on(&id);
                    open.extend(leans.map(|(kind, id)| (kind, id.to_owned())));
                    new.push((kind, id.clone(), here.clone()));
                }
            }
            self.brought.given.insert((kind, id), here);
        }
        for (kind, id, here) in &new {
            let given = |kind: Kind, id: &Option<String>| {
                let id = id.clone()?;
                self.brought.given.get(&(kind, id)).cloned().flatten()
            };
            /* Two halves are one style: neither goes with a stranger. */
            let half = |kind: Kind, id: &Option<String>| {
                let is = |(k, _, there): &(Kind, String, String), here: &String| {
                    *k == kind && there == here
                };
                given(kind, id).filter(|here| new.iter().any(|one| is(one, here)))
            };
            match kind {
                Kind::Paragraph => {
                    let Some(from) = copy.styles.get(id) else {
                        continue;
                    };
                    let based_on = given(Kind::Paragraph, &from.based_on);
                    let next = given(Kind::Paragraph, &from.next);
                    let link = half(Kind::Character, &from.link);
                    let item = from.para.list_item;
                    let list_item = item.and_then(|item| self.brought_list(copy, id, item, here));
                    if let Some(style) = doc.styles.get_mut(here) {
                        (style.based_on, style.next, style.link) = (based_on, next, link);
                        style.para.list_item = list_item;
                    }
                }
                Kind::Character => {
                    let Some(from) = copy.char_styles.get(id) else {
                        continue;
                    };
                    let based_on = given(Kind::Character, &from.based_on);
                    let link = half(Kind::Paragraph, &from.link);
                    if let Some(style) = doc.char_styles.get_mut(here) {
                        (style.based_on, style.link) = (based_on, link);
                    }
                }
                Kind::Table => {
                    let from = copy.table_styles.get(id);
                    let based_on = from.and_then(|from| given(Kind::Table, &from.based_on));
                    if let Some(style) = doc.table_styles.get_mut(here) {
                        style.based_on = based_on;
                    }
                }
            }
        }
        let other = doc.styles_in_all() != before;
        doc.styles_dirty |= other;
        other
    }

    /// The binding `item` of the style `id` of `copy` for that style here,
    /// where it is `here`: its list comes along, once for all its styles.
    fn brought_list(
        &mut self,
        copy: &DocumentTree,
        id: &str,
        item: NumPr,
        here: &str,
    ) -> Option<NumPr> {
        let Some(num) = item.num_id.filter(|&num| num != 0) else {
            return Some(item);
        };
        let numbering = Arc::make_mut(self.numbering.as_mut()?);
        let list = match self.brought.lists.get(&num) {
            Some(list) => *list,
            None => {
                let levels = copy.numbering.levels_of_nobody(num);
                if levels.is_empty() {
                    return None;
                }
                let list = numbering.start_own_list(levels);
                self.brought.lists.insert(num, list);
                list
            }
        };
        /* The list says on which level a style stands (issue #1398). */
        let its = |ilvl: &u8| {
            let level = copy.numbering.level_for(num, *ilvl);
            level.is_some_and(|level| level.style.as_deref() == Some(id))
        };
        let ilvl = (0..=crate::numbering::MAX_LEVEL).find(its);
        let ilvl = ilvl.or(item.ilvl).unwrap_or(0);
        let num_id = numbering.give_level(list, ilvl, here);
        Some(ListItem { num_id, ilvl }.into())
    }

    /// The target's id for the style of the table `id` names; `None` where it
    /// knows none.
    pub(crate) fn table_style(&mut self, id: &str) -> Option<String> {
        if let Some(here) = self.brought_style(Kind::Table, id) {
            return Some(here);
        }
        let doc = self.styles()?;
        if let Some(own) = doc.table_style_for(id) {
            return Some(own.to_owned());
        }
        let defined = doc.with_table_style(id)?;
        let own = defined.table_style_for(id)?.to_owned();
        self.styled = Some(defined);
        Some(own)
    }

    /// The styles the text of an object that came along names, as they are
    /// called here: `true` where one is called otherwise.
    pub(crate) fn settle_styles(&mut self, blocks: &mut [Block]) -> bool {
        fn is_another(id: &mut Option<String>, here: Option<String>) -> bool {
            let is = *id != here;
            *id = here;
            is
        }
        let mut changed = false;
        for block in blocks {
            let mut other = false;
            match block {
                Block::Paragraph(p) => {
                    if let Some(id) = p.style_id.as_deref() {
                        let copy = self.copied_styles();
                        let name = copy
                            .as_ref()
                            .and_then(|c| c.style_name(Kind::Paragraph, id));
                        let style = PStyle {
                            id: id.into(),
                            name: name.map(Into::into),
                        };
                        let here = self.paragraph_style(&style);
                        other |= is_another(&mut p.style_id, here);
                    }
                    let runs = p.spans.iter_mut().map(|run| &mut run.style);
                    for look in runs.chain(p.mark_style.as_deref_mut()) {
                        if let Some(id) = look.char_style.as_deref() {
                            let here = self.character_style(id);
                            other |= is_another(&mut look.char_style, here);
                        }
                    }
                    for story in p.inline_objects.iter_mut().flat_map(|o| o.stories_mut()) {
                        if !story.unstyled && self.settle_styles(&mut story.body) {
                            story.dirty = true;
                            other = true;
                        }
                    }
                    p.dirty |= other;
                }
                Block::Table(t) => {
                    if let Some(id) = t.props.table_style_id.as_deref() {
                        let here = self.table_style(id);
                        other |= is_another(&mut t.props.table_style_id, here);
                    }
                    for cell in t.rows.iter_mut().flat_map(|r| &mut r.cells) {
                        other |= self.settle_styles(&mut cell.blocks);
                    }
                    t.dirty |= other;
                }
            }
            changed |= other;
        }
        changed
    }
}

impl DocumentTree {
    /// How many styles the document defines.
    fn styles_in_all(&self) -> usize {
        self.styles.len() + self.char_styles.len() + self.table_styles.len()
    }

    /// This document, `before` with something pasted, without the styles that
    /// came along and that nothing is in.
    pub fn without_idle_styles(mut self, before: &Self) -> Self {
        if self.styles_in_all() == before.styles_in_all() {
            return self;
        }
        let paragraphs = self.styles.keys();
        let ids = paragraphs
            .chain(self.char_styles.keys())
            .chain(self.table_styles.keys());
        let mut idle: HashSet<&str> = ids
            .map(String::as_str)
            .filter(|id| before.own_id_of(id).is_none())
            .collect();
        let mut named = HashSet::new();
        self.for_each_block_anywhere(&mut |block| styles_named_by(block, &mut named));
        let mut open: Vec<&str> = named.into_iter().collect();
        while let Some(id) = open.pop() {
            if idle.remove(id) {
                open.extend(self.leans_on(id).map(|(_, id)| id));
            }
        }
        let idle: Vec<String> = idle.into_iter().map(str::to_owned).collect();
        for id in &idle {
            self.styles.remove(id);
            self.char_styles.remove(id);
            self.table_styles.remove(id);
        }
        self.free_levels_of(&|id| idle.iter().any(|gone| gone == id));
        let more = self.styles_in_all() != before.styles_in_all();
        self.styles_dirty = before.styles_dirty || more;
        self
    }

    /// What the style `id` is called, where the document defines it.
    pub(crate) fn style_name(&self, kind: Kind, id: &str) -> Option<&str> {
        let (id, name) = match kind {
            Kind::Paragraph => self.styles.get(id).map(|s| (&s.id, &s.name)),
            Kind::Character => self.char_styles.get(id).map(|s| (&s.id, &s.name)),
            Kind::Table => self.table_styles.get(id).map(|s| (&s.id, &s.name)),
        }?;
        Some(if name.trim().is_empty() { id } else { name })
    }

    /// The document's style, or Word's, that the style `id` of `copy` is here;
    /// `None` where it lacks it (module docs, 1 and 2).
    fn style_like(&mut self, copy: &DocumentTree, kind: Kind, id: &str) -> Option<String> {
        let Some(name) = copy.style_name(kind, id) else {
            /* It stayed behind: Word's as Word has it. */
            return self.style_of_word(kind, id);
        };
        let default = match kind {
            Kind::Paragraph => copy.styles[id].is_default.then_some("Normal"),
            Kind::Character => copy.char_styles[id]
                .is_default
                .then_some(DEFAULT_CHARACTER_STYLE),
            Kind::Table => copy.table_styles[id].is_default.then_some(TABLE_NORMAL),
        };
        if let Some(default) = default {
            return self.style_of_word(kind, default);
        }
        if let Some(own) = self.style_called(kind, name) {
            return Some(own);
        }
        let word = id_of_word(kind, name).filter(|id| match kind {
            Kind::Paragraph => BUILTIN_PARAGRAPH_STYLES.contains(&id.as_str()),
            Kind::Character => OFFERED_CHARACTER_STYLES.contains(&id.as_str()),
            Kind::Table => true,
        });
        let word = word.filter(|_| self.source_package.is_none())?;
        self.style_of_word(kind, &word)
    }

    /// The style that Word calls `id`, defined where the document lacks it.
    fn style_of_word(&mut self, kind: Kind, id: &str) -> Option<String> {
        match kind {
            Kind::Paragraph => self.paragraph_style_for(id).ok(),
            Kind::Character => self.character_style_for(id).ok(),
            Kind::Table if id == TABLE_NORMAL => self.base_of_table_styles(),
            Kind::Table => {
                let doc = self.with_table_style(id)?;
                let id = doc.table_style_for(id)?.to_owned();
                *self = doc;
                Some(id)
            }
        }
    }

    /// The document's style of that kind named `name`, the smallest id of
    /// several.
    fn style_called(&self, kind: Kind, name: &str) -> Option<String> {
        let named = |id: &str, own: &str| crate::own_styles::is_named(id, own, name);
        let id = match kind {
            Kind::Paragraph => {
                let styles = self.styles.values().filter(|s| named(&s.id, &s.name));
                styles.map(|s| &s.id).min()
            }
            Kind::Character => {
                let styles = self.char_styles.values().filter(|s| named(&s.id, &s.name));
                styles.map(|s| &s.id).min()
            }
            Kind::Table => {
                let styles = self.table_styles.values().filter(|s| named(&s.id, &s.name));
                styles.map(|s| &s.id).min()
            }
        };
        id.cloned()
    }

    /// Define the style `id` of `copy`, which names nothing yet, and answer its
    /// id here: the one it has, where no style and no text has it, and `taken`
    /// has it from now on. `None` for one that no document can have.
    fn define_like(
        &mut self,
        copy: &DocumentTree,
        kind: Kind,
        id: &str,
        taken: &mut HashSet<String>,
    ) -> Option<String> {
        let called = copy.style_name(kind, id)?.trim();
        if !is_style_name(called) {
            return None;
        }
        let of_word = id_of_word(kind, called);
        /* A style of another kind may have the name: it is one of a kind. */
        let numbered = (1u32..).map(|n| format!("{called}{n}"));
        let name = std::iter::once(called.to_owned())
            .chain(numbered)
            .find(|name| !self.style_named(name, None))?;
        let wanted = of_word.as_deref().unwrap_or(id);
        let here = match may_be_its_id(wanted, of_word.is_some(), taken) {
            true => wanted.to_owned(),
            false => crate::own_styles::style_id_for(&name, taken),
        };
        taken.insert(here.to_ascii_lowercase());
        match kind {
            Kind::Paragraph => {
                let from = copy.styles.get(id)?;
                let style = ParagraphStyle {
                    id: here.clone(),
                    name,
                    based_on: None,
                    next: None,
                    link: None,
                    para: ParaProperties {
                        list_item: None,
                        ..from.para.clone()
                    },
                    ..from.clone()
                };
                self.styles.insert(here.clone(), style);
            }
            Kind::Character => {
                let style = CharacterStyle {
                    id: here.clone(),
                    name,
                    based_on: None,
                    link: None,
                    ..copy.char_styles.get(id)?.clone()
                };
                self.char_styles.insert(here.clone(), style);
            }
            Kind::Table => {
                let style = TableStyle {
                    id: here.clone(),
                    name,
                    based_on: None,
                    ..copy.table_styles.get(id)?.clone()
                };
                self.table_styles.insert(here.clone(), style);
            }
        }
        Some(here)
    }
}

/// The id Word has for its own style of that kind named `name`: its names give
/// them (`heading 1`: `Heading1`).
pub(crate) fn id_of_word(kind: Kind, name: &str) -> Option<String> {
    let name = name.trim();
    let id = || {
        let capitalized = |word: &str| {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase());
            first.into_iter().chain(chars).collect::<String>()
        };
        match name.get(..4) {
            Some(toc) if toc.eq_ignore_ascii_case("toc ") => format!("TOC{}", &name[4..]),
            _ => name.split(' ').map(capitalized).collect(),
        }
    };
    let named = |own: &str| own.eq_ignore_ascii_case(name);
    match kind {
        Kind::Paragraph => {
            let own = crate::builtin_styles::builtin_paragraph_style(&id(), "Normal");
            own.filter(|own| named(&own.name)).map(|own| own.id)
        }
        Kind::Character => {
            let own = crate::char_styles::builtin_character_style(&id(), "");
            own.filter(|own| named(&own.name)).map(|own| own.id)
        }
        Kind::Table => tables::builtin_table_style_named(name),
    }
}

#[cfg(test)]
#[path = "html_styles_tests.rs"]
mod tests;
