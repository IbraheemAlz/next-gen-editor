//! The styles as a family (issue #1300): what a style may be based on, and what
//! becomes of its text and its heirs when it is deleted.
//!
//! A deleted style leaves nothing that names it. Its text falls back to the
//! style it was based on, with whatever formatting it has of its own, and so do
//! the styles based on it and those it was the next paragraph of. Word calls
//! that "Revert to" the style beneath; only a style of one's own goes, Word's
//! own ones stay in every document.
//!
//! Some of what names a style is bytes that are written back as they were read
//! (issue #1378): the runs around the result of a field, a run without text, the
//! opener of a content control, an object. The name in them is changed where it
//! stands, the rest of them is the file's.

use crate::content_control::{Head, encode, find};
use crate::nesting::{MAX_TABLE_NESTING, for_each_paragraph_nested};
use crate::numbering::LvlDef;
use crate::style_gallery::{is_builtin_name, style_display_name};
use crate::{
    Block, BlockPath, BodyFragment, BodyPassthrough, CharacterStyle, DocumentTree, Paragraph,
    SpanStyle, StoryRef, StyleChange, StyleRefusal, Table, TableRow,
    mutate_changed_paragraphs_in_top,
};

/// A deleted style with the one its text is in from then on; `None`: in none
/// of its own.
struct Gone {
    id: String,
    to: Option<String>,
}

impl Gone {
    /// What named the deleted style names `to`; whether it did.
    fn hand_over(&self, named: &mut Option<String>, to: Option<&String>) -> bool {
        let is = named.as_ref() == Some(&self.id);
        if is {
            *named = to.filter(|to| **to != self.id).cloned();
        }
        is
    }

    /// [`Self::hand_over`] for the style of a text.
    fn lead(&self, named: &mut Option<String>) -> bool {
        self.hand_over(named, self.to.as_ref())
    }
}

/// `to` where the elements `element` (`rStyle`, `pStyle`) of `xml` name the
/// style `id`, or without them when there is none; whether one did.
pub(crate) fn rename_in_bytes(
    xml: &mut Vec<u8>,
    element: &[u8],
    id: &str,
    to: Option<&str>,
) -> bool {
    /* Hardly any bytes name a style. */
    if find(xml, 0, element).is_none() {
        return false;
    }
    let to = to.filter(|to| *to != id).map(encode);
    let head = Head::of_field(xml);
    let (mut out, mut done) = (Vec::with_capacity(xml.len()), 0);
    for (i, node) in head.nodes.iter().enumerate() {
        if head.name(i) != element || head.val(i).as_deref() != Some(id) {
            continue;
        }
        let cut = match &to {
            Some(_) => head.val_range(i),
            None => Some(node.tag.start..node.end),
        };
        if let Some(cut) = cut.filter(|cut| cut.start >= done) {
            out.extend_from_slice(&xml[done..cut.start]);
            out.extend_from_slice(to.as_deref().unwrap_or_default().as_bytes());
            done = cut.end;
        }
    }
    if done == 0 {
        return false;
    }
    out.extend_from_slice(&xml[done..]);
    *xml = out;
    true
}

/// What goes together: the halves of a linked style are one style.
struct Leaving {
    paragraph: Option<Gone>,
    character: Option<Gone>,
}

impl Leaving {
    fn text(&self, style: &mut SpanStyle) -> bool {
        let gone = self.character.as_ref();
        gone.is_some_and(|gone| gone.lead(&mut style.char_style))
    }

    /// Bytes that are written back as they were read; whether they named the
    /// style.
    fn bytes(&self, xml: &mut Vec<u8>) -> bool {
        let halves = [
            (&b"rStyle"[..], &self.character),
            (b"pStyle", &self.paragraph),
        ];
        halves.into_iter().fold(false, |left, (element, gone)| {
            let gone = gone.as_ref();
            gone.is_some_and(|g| rename_in_bytes(xml, element, &g.id, g.to.as_deref())) || left
        })
    }

    /// The openers around a block, a row or a cell.
    fn around(&self, markup: &mut Option<Box<BodyPassthrough>>) -> bool {
        let Some(markup) = markup.as_deref_mut() else {
            return false;
        };
        let fragments = markup.before.iter_mut().chain(&mut markup.after);
        fragments.fold(false, |left, fragment| match fragment {
            BodyFragment::Verbatim { xml } | BodyFragment::Open { open_xml: xml, .. } => {
                self.bytes(xml) || left
            }
            BodyFragment::Close { .. } => left,
        })
    }

    /// The bytes of `para`: around the results of its fields, between its runs,
    /// of its objects.
    fn bytes_of(&self, para: &mut Paragraph) -> bool {
        let mut left = self.around(&mut para.body_xml);
        for source in para.fields.iter_mut().filter_map(|f| f.source.as_mut()) {
            left |= self.bytes(&mut source.open);
            left |= self.bytes(&mut source.close);
        }
        for marker in para.source_markup.iter_mut().flat_map(|m| &mut m.markers) {
            left |= self.bytes(&mut marker.xml);
        }
        for xml in para
            .inline_objects
            .iter_mut()
            .filter_map(|o| o.source_xml.as_mut())
        {
            left |= self.bytes(xml);
        }
        left
    }

    /// The openers around `table`, its rows and its cells, and of the tables in
    /// them; its paragraphs are [`Self::paragraph`]'s.
    fn table(&self, table: &mut Table, depth: u32) -> bool {
        let mut left = self.around(&mut table.body_xml);
        for i in 0..table.rows.len() {
            if is_bare(&table.rows[i]) {
                continue;
            }
            let mut row = table.rows[i].clone();
            let markup = row.source_markup.as_deref_mut();
            let mut of_row = markup.is_some_and(|m| self.around(&mut m.body_xml));
            for cell in &mut row.cells {
                let markup = cell.source_markup.as_deref_mut();
                of_row |= markup.is_some_and(|m| self.around(&mut m.body_xml));
                for block in &mut cell.blocks {
                    if let Block::Table(inner) = block
                        && depth < MAX_TABLE_NESTING
                    {
                        of_row |= self.table(inner, depth + 1);
                    }
                }
            }
            if of_row {
                table.rows.set(i, row);
                left = true;
            }
        }
        if left {
            table.dirty = true;
            table.source_xml = None;
        }
        left
    }

    /// `para` out of the deleted style, its text, its mark and what review mode
    /// remembers of them too; whether anything of it named the style.
    fn paragraph(&self, para: &mut Paragraph) -> bool {
        let mut left = self.bytes_of(para);
        if let Some(gone) = &self.paragraph {
            left |= gone.lead(&mut para.style_id);
            for props in [&mut para.direct_overrides, &mut para.props] {
                if let Some(was) = props.change.as_deref_mut()
                    && gone.lead(&mut was.style_id)
                {
                    crate::para_change::without_change_fragment(&mut props.grab_bag);
                    left = true;
                }
            }
        }
        if self.character.is_none() {
            return left;
        }
        let in_it = |para: &Paragraph| {
            let gone = self.character.as_ref().map(|gone| &gone.id);
            para.spans
                .iter()
                .any(|s| s.style.char_style.as_ref() == gone)
        };
        if in_it(para) {
            let len = para.text.len() as u32;
            *para = para.restyle_with(0, len, |mut style| {
                self.text(&mut style);
                style
            });
            left = true;
        }
        if let Some(mark) = para.mark_style.as_deref_mut() {
            left |= self.text(mark);
        }
        /* The bytes a record was read from name the style too. A mark has none:
        its record is written from the model. */
        let mut renamed = Vec::new();
        for was in &mut para.revisions {
            if was.prev_attrs.as_mut().is_some_and(|was| self.text(was)) {
                renamed.push((was.start, was.end));
            }
        }
        for (start, end) in renamed {
            crate::revisions::drop_format_change_records(para, start, end);
            left = true;
        }
        for was in &mut para.mark_revisions {
            left |= was.prev_attrs.as_mut().is_some_and(|was| self.text(was));
        }
        left
    }
}

/// Nothing stands around `row` or its cells, and no table in them.
fn is_bare(row: &TableRow) -> bool {
    let markup = row.source_markup.as_deref();
    markup.is_none_or(|m| m.body_xml.is_none())
        && row.cells.iter().all(|cell| {
            let markup = cell.source_markup.as_deref();
            markup.is_none_or(|m| m.body_xml.is_none())
                && !cell.blocks.iter().any(|b| matches!(b, Block::Table(_)))
        })
}

impl DocumentTree {
    /// Whether the style `id`, of paragraphs or of characters, is one of the
    /// user's own: Word has no style by its name.
    pub fn is_own_style(&self, id: &str) -> bool {
        let paragraph = self.styles.get(id).map(|s| (&s.name, s.is_default));
        let character = self.char_styles.get(id).map(|s| (&s.name, s.is_default));
        (paragraph.or(character)).is_some_and(|(name, plain)| !plain && !is_builtin_name(name))
    }

    /// `change` of the style `id` as its definition takes it, and the document
    /// with the styles defined it names: a name it can have and does not have
    /// yet, and a base that is not based on it.
    pub(crate) fn settled_change(
        &self,
        id: &str,
        change: &mut StyleChange,
    ) -> Result<Self, StyleRefusal> {
        let of_paragraphs = self.styles.get(id).map(|s| &s.name);
        let of_characters = || self.char_styles.get(id).map(|s| &s.name);
        let Some(name) = of_paragraphs.or_else(of_characters) else {
            return Err(StyleRefusal::NoSuchStyle(id.to_owned()));
        };
        if let Some(new) = change.name.take()
            && ![name, &style_display_name(id, name)].contains(&&new)
        {
            if !self.is_own_style(id) {
                return Err(StyleRefusal::KeepsItsName);
            }
            change.name = Some(self.free_style_name(&new, Some(id))?.to_owned());
        }
        let mut doc = self.clone();
        if let Some(Some(base)) = &mut change.based_on {
            *base = match of_paragraphs {
                Some(_) => doc.paragraph_style_for(base)?,
                None => doc.character_style_for(base)?,
            };
            if base == id || doc.heirs_of_style(id).contains(&base.as_str()) {
                return Err(StyleRefusal::Circle);
            }
        }
        if let Some(next) = &mut change.next {
            *next = doc.paragraph_style_for(next)?;
        }
        Ok(doc)
    }

    /// The style the style `id` is based on, where the document has that one.
    pub fn base_of_style(&self, id: &str) -> Option<&str> {
        match self.styles.get(id) {
            Some(style) => {
                let base = style.based_on.as_deref();
                base.filter(|base| self.styles.contains_key(*base))
            }
            None => {
                let base = self.char_styles.get(id)?.based_on.as_deref();
                base.filter(|base| self.char_styles.contains_key(*base))
            }
        }
    }

    /// The style of the paragraph behind one of the paragraph style `id`.
    pub fn style_behind(&self, id: &str) -> Option<&str> {
        let style = self.styles.get(id)?;
        let next = style.next.as_deref();
        let next = next.filter(|next| self.styles.contains_key(*next));
        Some(next.unwrap_or(&style.id))
    }

    /// The styles based on the style `id`, in however many steps: it can be
    /// based on none of them.
    pub fn heirs_of_style(&self, id: &str) -> Vec<&str> {
        let all: Vec<&str> = match self.styles.contains_key(id) {
            true => self.styles.keys().map(String::as_str).collect(),
            false => self.char_styles.keys().map(String::as_str).collect(),
        };
        let mut heirs = all.clone();
        heirs.retain(|heir| {
            /* A file may hold a circle already. */
            std::iter::successors(self.base_of_style(heir), |at| self.base_of_style(at))
                .take(all.len())
                .any(|at| at == id)
        });
        crate::sort::natural(&mut heirs);
        heirs
    }

    /// The character half of the paragraph style `id`, where they are linked.
    fn half_of(&self, id: &str) -> Option<&CharacterStyle> {
        let half = self
            .char_styles
            .get(self.styles.get(id)?.link.as_deref()?)?;
        (half.link.as_deref() == Some(id)).then_some(half)
    }

    /// Issue #1300 — the document without the style of one's own `id` (module
    /// docs).
    pub fn try_delete_style(&self, id: &str) -> Result<Self, StyleRefusal> {
        let whole = (self.char_styles.get(id)).and_then(|style| style.link.as_deref());
        let whole = whole.filter(|whole| self.half_of(whole).is_some_and(|half| half.id == id));
        let id = whole.unwrap_or(id);
        let paragraph = self.styles.get(id);
        if paragraph.is_none() && !self.char_styles.contains_key(id) {
            return Err(StyleRefusal::NoSuchStyle(id.to_owned()));
        }
        if !self.is_own_style(id) {
            return Err(StyleRefusal::BuiltIn);
        }
        let character = match paragraph {
            Some(_) => self.half_of(id),
            None => self.char_styles.get(id),
        };
        let cascade = self.style_cascade();
        let leaving = Leaving {
            paragraph: paragraph.map(|style| {
                let base = style.based_on.clone();
                let base = base.filter(|to| to != id && self.styles.contains_key(to));
                Gone {
                    id: id.to_owned(),
                    to: cascade.named_style(base),
                }
            }),
            character: character.map(|style| Gone {
                id: style.id.clone(),
                to: (style.based_on.clone())
                    .filter(|to| *to != style.id)
                    .filter(|to| self.char_styles.get(to).is_some_and(|to| !to.is_default)),
            }),
        };

        /* Of each story its paragraphs and its tables that name the style. */
        let mut places: Vec<(StoryRef, Vec<BlockPath>, Vec<usize>)> = Vec::new();
        for (at, blocks) in self.stories() {
            let tables = (0..blocks.len()).filter(|&i| match blocks[i] {
                Block::Table(table) => leaving.table(&mut table.clone(), 0),
                Block::Paragraph(_) => false,
            });
            let tables: Vec<usize> = tables.collect();
            let mut paths = Vec::new();
            for_each_paragraph_nested(blocks, &mut |path, para| {
                if leaving.paragraph(&mut para.clone()) {
                    paths.push(path);
                }
            });
            if !paths.is_empty() || !tables.is_empty() {
                places.push((at, paths, tables));
            }
        }
        let mut doc = self.clone();
        for (at, paths, tables) in &places {
            doc.edit_story(at, |blocks| {
                for &i in tables {
                    if let Some(Block::Table(table)) = blocks.get_mut(i) {
                        leaving.table(table, 0);
                    }
                }
                mutate_changed_paragraphs_in_top(blocks, paths, |_, para| {
                    let left = leaving.paragraph(para);
                    cascade.recompute(para, &self.style_defaults);
                    left
                })
            });
        }
        doc.forget_style(&leaving);
        doc.renew_halves_over(id, self);
        Ok(doc.with_styles_applied())
    }

    /// The definitions and the lists without the styles that go.
    fn forget_style(&mut self, leaving: &Leaving) {
        if let Some(gone) = &leaving.paragraph {
            let base = self.styles.remove(&gone.id).and_then(|s| s.based_on);
            let plain = self.style_cascade().default_style().map(|s| s.id.clone());
            for style in self.styles.values_mut() {
                gone.hand_over(&mut style.based_on, base.as_ref());
                gone.hand_over(&mut style.next, base.as_ref().or(plain.as_ref()));
            }
            for style in self.char_styles.values_mut() {
                gone.hand_over(&mut style.link, None);
            }
            self.free_levels_of(&|id| id == gone.id);
        }
        if let Some(gone) = &leaving.character {
            let base = self.char_styles.remove(&gone.id).and_then(|s| s.based_on);
            for style in self.char_styles.values_mut() {
                gone.hand_over(&mut style.based_on, base.as_ref());
            }
            for style in self.styles.values_mut() {
                gone.hand_over(&mut style.link, None);
            }
        }
        self.styles_dirty = true;
        self.refold_derived_char_styles();
    }

    /// The levels of a list that were those of the styles that are `gone`
    /// belong to none.
    pub(crate) fn free_levels_of(&mut self, gone: &dyn Fn(&str) -> bool) {
        let of_them = |level: &LvlDef| level.style.as_deref().is_some_and(gone);
        if self.numbering.levels_anywhere().any(of_them) {
            let numbering = self.numbering_mut();
            for level in numbering.levels_anywhere_mut().filter(|l| of_them(l)) {
                level.style = None;
            }
            numbering.dirty = true;
        }
    }
}

#[cfg(test)]
#[path = "style_family_tests.rs"]
mod tests;
