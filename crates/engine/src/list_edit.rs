//! List editing beyond the toggle and the level change, each the way Word
//! does it (oracle epic #733):
//!
//! - Issue #752 — Backspace at the START of a paragraph first undoes its
//!   list and indent formatting, one press at a time: a list item loses its
//!   number but keeps its text indent (as direct `<w:ind>`), then the
//!   indent steps back to the previous half-inch stop, and only a paragraph
//!   with neither joins the previous one
//!   ([`DocumentTree::backspace_outdent_at`]).
//! - Issue #768 — Tab at the start of a list's FIRST item cannot demote it
//!   (there is no item to nest under): the whole list moves one indent step
//!   ([`DocumentTree::shift_list_indent_at`]).
//! - Issue #744 — "Restart at 1" / "Continue numbering"
//!   ([`DocumentTree::restart_numbering_at`],
//!   [`DocumentTree::continue_numbering_at`]): the item and the rest of its
//!   list move to a fresh `<w:num>` (with start overrides), or to the list
//!   of the closest previous item of the same kind.
//! - Issue #932 — a paragraph in `Normal` that becomes an item goes into
//!   Word's "List Paragraph" style, so the items of one list stand close
//!   while the list keeps the document's gap around it. The list button and
//!   Enter in an empty item put it back into `Normal`; Backspace does with
//!   the step that takes its indent (measured in Word for the web,
//!   2026-12-24).
//!
//! Every list membership change is direct formatting through
//! [`crate::StyleCascade::bind_list`] (issue #630) and the markers are
//! re-stamped document-wide after it.

use std::sync::Arc;

use crate::builtin_styles::LIST_PARAGRAPH;
use crate::numbering::{ListCounter, ListSynthesisKind, NumFmt};
use crate::{
    BlockPath, DocumentTree, Indent, ListItem, Paragraph, ReviewStamp,
    mutate_changed_paragraphs_in_top, numbering, visit_rendered_paragraphs,
};

/// Word's default tab stop, 0.5 in (twips): a Backspace at the start of
/// an indented paragraph takes its start indent back to the previous
/// multiple of it.
pub const INDENT_STOP_TWIPS: i32 = 720;

impl DocumentTree {
    /// Is `para` in the document's default paragraph style (`Normal`)?
    pub(crate) fn is_unstyled(&self, para: &Paragraph) -> bool {
        let Some(id) = para.style_id.as_deref() else {
            return true;
        };
        self.styles.get(id).is_some_and(|s| s.is_default)
    }

    /// Is `para` in Word's "List Paragraph", under whatever id the document
    /// has it?
    pub(crate) fn is_list_paragraph(&self, para: &Paragraph) -> bool {
        let Some(id) = para.style_id.as_deref() else {
            return false;
        };
        id == LIST_PARAGRAPH
            || self
                .styles
                .get(id)
                .is_some_and(|s| s.name.eq_ignore_ascii_case("List Paragraph"))
    }

    /// `self` with "List Paragraph" defined, and its id here, when one of
    /// the paragraphs `paths` that `becomes_item` needs it
    /// ([`Self::is_unstyled`]); else `self` as it is.
    pub(crate) fn with_list_paragraph_style(
        &self,
        paths: &[BlockPath],
        becomes_item: impl Fn(&Paragraph) -> bool,
    ) -> (Self, Option<String>) {
        let needed = paths
            .iter()
            .filter_map(|path| self.paragraph_at_path(path))
            .any(|p| self.is_unstyled(p) && becomes_item(p));
        if !needed {
            return (self.clone(), None);
        }
        let (doc, id) = self.with_style_for(LIST_PARAGRAPH);
        (doc, Some(id))
    }

    /// Every paragraph list numbering visits, in its document order
    /// (top-level paragraphs and, depth first, table cells), with its list
    /// binding.
    pub(crate) fn rendered_list_bindings(&self) -> Vec<(BlockPath, Option<ListItem>)> {
        let mut out = Vec::new();
        let mut steps = Vec::new();
        visit_rendered_paragraphs(self.blocks.iter(), &mut steps, 0, &mut |steps, p| {
            out.push((
                BlockPath {
                    steps: steps.to_vec(),
                },
                p.list_item,
            ));
        });
        out
    }

    /// Issue #768 — is the paragraph at `path` the first item of its list?
    /// The first one, in numbering order, bound to its numId — and, issue
    /// #803, whose count does not go on from an earlier item's: a num over
    /// an abstract definition other items used before it only starts a list
    /// where it restarts level 0 (bullets count nothing: every num is a list
    /// of its own). `false` for a paragraph in no list.
    pub fn is_first_list_item(&self, path: &BlockPath) -> bool {
        let bindings = self.rendered_list_bindings();
        let Some(at) = bindings.iter().position(|(p, _)| p == path) else {
            return false;
        };
        let Some(ListItem { num_id, ilvl }) = bindings[at].1 else {
            return false;
        };
        let defs = &self.numbering;
        let restarts = ilvl == 0
            && defs
                .num_instances
                .get(&num_id)
                .is_some_and(|n| n.start_override(0).is_some());
        let own_count =
            restarts || defs.list_kind_of(num_id) == Some(numbering::ListSynthesisKind::Bullet);
        !bindings[..at]
            .iter()
            .filter_map(|(_, li)| *li)
            .any(|li| li.num_id == num_id || (!own_count && defs.count_together(li.num_id, num_id)))
    }

    /// Does a level key at the paragraph at `path` move its whole list (issue
    /// #768)? At the first item it does, but a heading whose level is its
    /// style's takes the style of the next one (issue #1224), and so does an
    /// item of "List Bullet" (issue #1250).
    pub fn level_key_moves_list(&self, path: &BlockPath) -> bool {
        let para = self.paragraph_at_path(path);
        let by_style = para.is_some_and(|p| self.has_list_style_beside(p));
        !by_style && !self.has_level_of_its_style(path) && self.is_first_list_item(path)
    }

    /// Issue #752 — does a collapsed Backspace at offset 0 of the
    /// paragraph at `path` undo formatting ([`Self::backspace_outdent_at`])
    /// instead of joining it to the previous paragraph?
    pub fn backspace_outdents_at(&self, path: &BlockPath) -> bool {
        let para = self.paragraph_at_path(path);
        para.is_some_and(|p| self.backspace_outdents(p))
    }

    /// [`Self::backspace_outdents_at`] of a paragraph that stands nowhere yet:
    /// the one that several will be (`paragraph_when_accepted`).
    pub fn backspace_outdents(&self, p: &Paragraph) -> bool {
        p.list_item.is_some()
            || p.direct_overrides.indent.start_twips > 0
            || self.is_list_paragraph(p)
    }

    /// Issue #752 — Backspace at the start of the paragraph at `path`,
    /// Word's order (Word for the web and Google Docs agree): a list item
    /// leaves its list keeping the text indent it showed (start / end as
    /// direct `<w:ind>`, no hanging: the text stays where it was, the
    /// marker goes); a paragraph with a direct start indent steps it back
    /// to the previous [`INDENT_STOP_TWIPS`] stop (a level-2 item's text
    /// at 1080 twips goes to 720, the level-1 text position, then to the
    /// margin, and with that step out of "List Paragraph"). `None` when
    /// neither applies — the caller joins the paragraph to the previous one,
    /// as before.
    pub fn backspace_outdent_at(&self, path: &BlockPath) -> Option<Self> {
        if !self.backspace_outdents_at(path) {
            return None;
        }
        let para = self.paragraph_at_path(path)?;
        let cascade = self.style_cascade();
        /* Issue #819 — the style's own indent ("List Paragraph" has one):
        a zero is spelled where it must be held off. */
        let inherited_from = |style: Option<&str>| cascade.para(&self.style_defaults, style).indent;
        let inherited = inherited_from(para.style_id.as_deref());
        let mut blocks = self.blocks.clone();
        if para.list_item.is_some() {
            /* What layout showed, without the marker's gutter. */
            let shown = para.shown_indent();
            let mut kept = Indent::default();
            kept.set_start(shown.start_twips);
            kept.set_end(shown.end_twips);
            kept.set_first_line(0);
            /* The start is the paragraph's now: the next press steps it
            back. What else the style gives stays the style's (issue #217). */
            let mut own = para.direct_overrides.indent;
            own.set_start(shown.start_twips);
            let kept = kept
                .zeros_over(&inherited, &para.direct_overrides.indent)
                .without_inherited(&inherited, &own);
            mutate_changed_paragraphs_in_top(&mut blocks, std::slice::from_ref(path), |_, p| {
                cascade.bind_list(p, &self.style_defaults, None);
                p.direct_overrides.indent = kept;
                cascade.recompute(p, &self.style_defaults);
                p.resolved_marker = None;
                p.resolved_list_indent = None;
                true
            });
            return Some(self.with_blocks(blocks).with_list_markers_refreshed());
        }
        let start = para.direct_overrides.indent.start_twips;
        let stepped = ((start - 1) / INDENT_STOP_TWIPS) * INDENT_STOP_TWIPS;
        let out_of_style = stepped <= 0 && self.is_list_paragraph(para);
        let inherited = if out_of_style {
            inherited_from(None)
        } else {
            inherited
        };
        mutate_changed_paragraphs_in_top(&mut blocks, std::slice::from_ref(path), |_, p| {
            if out_of_style {
                p.style_id = None;
            }
            let own = &mut p.direct_overrides.indent;
            own.set_start(stepped);
            own.zero.start &= inherited.start_twips != 0;
            cascade.recompute(p, &self.style_defaults);
            true
        });
        Some(self.with_blocks(blocks))
    }

    /// Issue #768 — move every level of the list the paragraph at `path`
    /// is in by `delta` indent steps
    /// ([`crate::numbering::NumberingDefinitions::shift_list_indent`]): the
    /// whole list shifts, every item keeps its level. `None` when the
    /// paragraph is in no list or nothing moves.
    pub fn shift_list_indent_at(&self, path: &BlockPath, delta: i8) -> Option<Self> {
        let item = self.paragraph_at_path(path)?.list_item?;
        let mut out = self.clone();
        if !out
            .numbering_mut()
            .shift_list_indent(item.num_id, item.ilvl, delta)
        {
            return None;
        }
        Some(out.with_list_markers_refreshed())
    }

    /// Issue #867 — [`Self::settle_paragraph_changes`] of a command that
    /// moves paragraphs to another list and finds them itself ("Restart at
    /// 1": the item and every later one of its list).
    pub fn settle_list_changes(&self, before: &Self, review: Option<ReviewStamp<'_>>) -> Self {
        let was = before.rendered_list_bindings();
        let now = self.rendered_list_bindings();
        let moved = now.into_iter().zip(was).filter(|(now, was)| now != was);
        let paths: Vec<BlockPath> = moved.map(|((path, _), _)| path).collect();
        self.settle_paragraph_changes(before, &paths, review)
    }

    /// Issue #744 — "Restart at 1" on the item at `path`: it and every
    /// later paragraph of its list (numbering order, cells included) move
    /// to a fresh `<w:num>` over the same definition that restarts the
    /// item's level and the deeper ones
    /// ([`crate::numbering::NumberingDefinitions::restart_list`]). `None`
    /// when the paragraph is in no list, or no marker would change (the item
    /// already starts its count; bullets).
    pub fn restart_numbering_at(&self, path: &BlockPath) -> Option<Self> {
        let item = self.paragraph_at_path(path)?.list_item?;
        let mut numbering = self.numbering.clone();
        let fresh = Arc::make_mut(&mut numbering).restart_list(item.num_id, item.ilvl)?;
        let mut out = self.rebind_list_from(path, item.num_id, fresh)?;
        out.numbering = numbering;
        self.renumbered_as(out)
    }

    /// Issue #1222 — "Start at …" on the item at `path`: as
    /// [`Self::restart_numbering_at`], with the number `first` in front of it.
    pub fn start_numbering_at(&self, path: &BlockPath, first: i32) -> Option<Self> {
        let item = self.paragraph_at_path(path)?.list_item?;
        let mut numbering = self.numbering.clone();
        let numbers = Arc::make_mut(&mut numbering);
        let fresh = numbers.restart_list_at(item.num_id, item.ilvl, first)?;
        let mut out = self.rebind_list_from(path, item.num_id, fresh)?;
        out.numbering = numbering;
        self.renumbered_as(out)
    }

    /// Issue #1222 — the number of the item at `path`, whatever its marker
    /// makes of it. `None` for a bullet, and outside a list.
    pub fn item_number(&self, path: &BlockPath) -> Option<i32> {
        let own = self.paragraph_at_path(path)?.list_item?;
        let level = self.numbering.level_for(own.num_id, own.ilvl)?;
        if matches!(level.num_fmt, NumFmt::Bullet | NumFmt::None) {
            return None;
        }
        let mut counter = ListCounter::default();
        let mut found = None;
        visit_rendered_paragraphs(self.blocks.iter(), &mut Vec::new(), 0, &mut |at, p| {
            if found.is_none()
                && let Some(item) = p.list_item
            {
                let numbers = counter.count(&self.numbering, item);
                if at == path.steps {
                    let own = numbers.and_then(|n| n.get(usize::from(item.ilvl)).copied());
                    found = Some(own.flatten());
                }
            }
        });
        found.flatten()
    }

    /// Issue #744 — "Continue numbering" on the item at `path`: it and
    /// every later paragraph of its list join the list of the closest
    /// PREVIOUS item (numbering order) that is in another list of the same
    /// kind ([`crate::numbering::NumberingDefinitions::same_list_kind`]),
    /// each keeping its level. Where no list before it counts in the same
    /// signs, the closest one that counts at all: behind `١.` `٢.` `٣.` and a
    /// paragraph, `1.` goes on with `٤.`. The numbers of the headings are not
    /// that list for a text item (issue #972), nor a text list for a heading.
    /// `None` when there is no such list, or no marker would change (the
    /// item's num shares that list's count already; bullets).
    pub fn continue_numbering_at(&self, path: &BlockPath) -> Option<Self> {
        let item = self.paragraph_at_path(path)?.list_item?;
        let bindings = self.rendered_list_bindings();
        let at = bindings.iter().position(|(p, _)| p == path)?;
        let headings = crate::toc::HeadingLevels::of(self);
        let is_heading = |path: &BlockPath| {
            self.paragraph_at_path(path)
                .is_some_and(|p| headings.level(p).is_some())
        };
        let of_headings = is_heading(path);
        let closest = |joins: &dyn Fn(u32) -> bool| {
            bindings[..at].iter().rev().find_map(|(before, li)| {
                li.filter(|li| li.num_id != item.num_id && joins(li.num_id))
                    .filter(|_| is_heading(before) == of_headings)
                    .map(|li| li.num_id)
            })
        };
        let counts =
            |num_id| self.numbering.list_kind_of(num_id) == Some(ListSynthesisKind::Number);
        let target = closest(&|n| self.numbering.same_list_kind(n, item.num_id))
            .or_else(|| closest(&counts).filter(|_| counts(item.num_id)))?;
        self.renumbered_as(self.rebind_list_from(path, item.num_id, target)?)
    }

    /// `next` with its markers re-stamped; `None` when every paragraph shows
    /// the marker and the indent it shows in `self`: a renumbering nobody
    /// can see is no edit.
    fn renumbered_as(&self, next: Self) -> Option<Self> {
        let next = next.with_list_markers_refreshed();
        let shown = |doc: &Self| {
            let mut out = Vec::new();
            visit_rendered_paragraphs(doc.blocks.iter(), &mut Vec::new(), 0, &mut |_, p| {
                out.push((p.resolved_marker.clone(), p.resolved_list_indent));
            });
            out
        };
        (shown(self) != shown(&next)).then_some(next)
    }

    /// The paragraph at `path` and every later one (numbering order) bound
    /// to `from`, rebound to `to` at their own levels (direct `<w:numPr>`).
    /// Markers are NOT re-stamped (the caller does, after any numbering
    /// change). `None` when nothing is rebound.
    fn rebind_list_from(&self, path: &BlockPath, from: u32, to: u32) -> Option<Self> {
        let bindings = self.rendered_list_bindings();
        let at = bindings.iter().position(|(p, _)| p == path)?;
        self.rebind(&bindings[at..], from, to)
    }

    /// Issue #1221 — every paragraph of the list `from` rebound to `to`, as
    /// [`Self::rebind_list_from`] does; those that are in it because the level
    /// belongs to their style (issue #1224) through the style, so the next
    /// heading is one of them.
    pub(crate) fn with_list_rebound(&self, from: u32, to: u32) -> Option<Self> {
        let styled = self.with_styles_rebound(from, to);
        let doc = styled.as_ref().unwrap_or(self);
        let moved = doc.rebind(&doc.rendered_list_bindings(), from, to);
        moved.or(styled)
    }

    fn rebind(
        &self,
        bindings: &[(BlockPath, Option<ListItem>)],
        from: u32,
        to: u32,
    ) -> Option<Self> {
        let targets: Vec<BlockPath> = bindings
            .iter()
            .filter(|(_, li)| li.is_some_and(|li| li.num_id == from))
            .map(|(p, _)| p.clone())
            .collect();
        let cascade = self.style_cascade();
        let mut blocks = self.blocks.clone();
        let changed = mutate_changed_paragraphs_in_top(&mut blocks, &targets, |_, p| {
            let Some(li) = p.list_item else {
                return false;
            };
            cascade.bind_list(
                p,
                &self.style_defaults,
                Some(ListItem {
                    num_id: to,
                    ilvl: li.ilvl,
                }),
            );
            p.resolved_marker = None;
            true
        });
        changed.then(|| self.with_blocks(blocks))
    }
}
