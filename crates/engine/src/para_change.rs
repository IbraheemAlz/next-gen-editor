//! Issue #382 — a tracked paragraph-property change (`<w:pPrChange>`,
//! ECMA-376 §17.13.5.29): the paragraph's direct properties as they were
//! before a reviewer changed its alignment, indents, spacing, style, …
//!
//! The record lives on the paragraph's DIRECT properties
//! ([`ParaProperties::change`] of `Paragraph::direct_overrides`; the
//! resolved `props` carry it through the cascade like the grab bag). The
//! `<w:pPrChange>` element itself keeps riding the `<w:pPr>` grab bag
//! verbatim (issue #84) — the writer re-emits it, its `w:id` made
//! package-unique by the #295 tokens — exactly like a run's
//! `<w:rPrChange>` (issue #295). The model carries what review needs:
//! `w:author` / `w:date` / `w:id` (a `FormatChange` [`Revision`] whose
//! range is unused) and the recorded properties, read like a live
//! `<w:pPr>` (`pStyle` → `style_id`, `numPr` → `list_item`, the rest
//! folded into `props`, unmodeled children in its grab bag).
//!
//! `revision_entries` lists it ([`crate::RevisionSlot::Props`]); accepting
//! drops the record and the bag element; rejecting restores the recorded
//! style, direct properties and list binding (the paragraph MARK's run
//! properties, which ride the same bag, stay) and re-cascades.
//!
//! How a table, its rows and cells are set: [`crate::table_change`].
//!
//! Issue #662 — a paragraph-level command made IN the editor with review
//! mode on records one too, through ONE recorder
//! ([`DocumentTree::paragraph_command`] /
//! [`DocumentTree::settle_paragraph_changes`], per paragraph
//! [`Paragraph::settle_props_change`]): every paragraph whose properties
//! (style, direct properties, own list binding — [`PropsState`]) the
//! command changed records what it had BEFORE (author, review date, no
//! `w:id`), unless it already carries a record — Word keeps ONE, the
//! original, like a run's `<w:rPrChange>` (issue #381) — and a record the
//! change returned the paragraph to (tracked or not) is dropped, exactly
//! as accepting it would. The writer spells an engine-made record as the
//! `<w:pPrChange>` the reader reads back into the same model
//! (format-docx `writer`, `with_props_change`).

use serde::{Deserialize, Serialize};

use crate::{
    BlockPath, DocumentTree, GrabBag, ListItem, LogicalPos, PARAGRAPH_IDENTITY_ATTRS,
    ParaProperties, Paragraph, RangeTarget, ReviewStamp, Revision, RevisionKind, SourceAttr,
    SourceMarkup, StyleCascade,
};

/// Issue #382 — one `<w:pPrChange>` (module docs).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct ParaPropsChange {
    /// `w:author` / `w:date` / `w:id` of the change, as a `FormatChange`
    /// revision (`start` / `end` unused).
    pub revision: Revision,
    /// The recorded `<w:pStyle>`.
    #[serde(default)]
    pub style_id: Option<String>,
    /// The recorded direct properties (its own [`ParaProperties::change`]
    /// is never read: a recorded `<w:pPr>` holds no change record).
    #[serde(default)]
    pub props: ParaProperties,
    /// The recorded list binding (`<w:numPr>`, or the recorded style's).
    #[serde(default)]
    pub list_item: Option<ListItem>,
}

impl Paragraph {
    /// Issue #382 — the paragraph's tracked property change, if any.
    pub fn props_change(&self) -> Option<&ParaPropsChange> {
        self.direct_overrides.change.as_deref()
    }
}

/// `true` for the grab-bag fragment of a `<w:pPrChange>` element.
fn is_change_fragment(f: &[u8]) -> bool {
    f.trim_ascii_start().starts_with(b"<w:pPrChange")
}

/// `true` for the paragraph MARK's `<w:rPr>` fragment (issue #369: it
/// rides the pPr bag whole).
pub(crate) fn is_mark_rpr_fragment(f: &[u8]) -> bool {
    let f = f.trim_ascii_start();
    f.starts_with(b"<w:rPr") && matches!(f.get(6), Some(b'>' | b'/' | b' '))
}

/// The bytes of a recorded change that no longer say what the model does: the
/// writer spells the record itself where there are none.
pub(crate) fn without_change_fragment(bag: &mut Option<Box<GrabBag>>) {
    if let Some(b) = bag.as_deref_mut() {
        b.fragments.retain(|f| !is_change_fragment(f));
        if b.fragments.is_empty() {
            *bag = None;
        }
    }
}

/// Accept the paragraph's property change: the record and its bag
/// element go, the current properties stay.
pub(crate) fn accept(para: &mut Paragraph) {
    para.direct_overrides.change = None;
    para.props.change = None;
    without_change_fragment(&mut para.direct_overrides.grab_bag);
    without_change_fragment(&mut para.props.grab_bag);
    para.dirty = true;
}

/// Reject the paragraph's property change: the recorded style, direct
/// properties (their unmodeled children included) and list binding come
/// back, the mark's run properties stay, and `props` re-cascades.
///
/// Issue #662 — the resolved `props` are re-derived from the restored
/// style and direct properties BEFORE the list binding is settled
/// ([`StyleCascade::recompute`] reads the old `props` to tell an own
/// binding from an inherited one), so a list the recorded style gave the
/// paragraph comes back as the style's, never baked in as its own
/// `<w:numPr>`.
pub(crate) fn reject(para: &mut Paragraph, cascade: &StyleCascade<'_>, defaults: &ParaProperties) {
    let Some(change) = para.direct_overrides.change.take() else {
        return;
    };
    let ParaPropsChange {
        style_id,
        props: mut direct,
        list_item,
        ..
    } = *change;
    direct.change = None;
    let mark: Vec<Vec<u8>> = GrabBag::fragments_of(&para.direct_overrides.grab_bag)
        .iter()
        .filter(|f| is_mark_rpr_fragment(f))
        .cloned()
        .collect();
    let mut fragments: Vec<Vec<u8>> = GrabBag::fragments_of(&direct.grab_bag)
        .iter()
        .filter(|f| !is_change_fragment(f) && !is_mark_rpr_fragment(f))
        .cloned()
        .collect();
    fragments.extend(mark);
    direct.grab_bag = (!fragments.is_empty()).then(|| Box::new(GrabBag { fragments }));
    para.props = cascade.resolve(defaults, style_id.as_deref(), &direct);
    para.direct_overrides = direct;
    para.style_id = style_id;
    para.list_item = list_item;
    cascade.recompute(para, defaults);
    para.dirty = true;
}

/// Issue #662 — the paragraph-property state a `<w:pPrChange>` records and
/// a rejection restores: the style and the direct properties with the
/// paragraph's OWN list binding ([`Paragraph::direct_list_binding`]). Left
/// out: the change record itself, and the grab-bag fragments that are no
/// paragraph property — the `<w:pPrChange>` element and the paragraph
/// MARK's `<w:rPr>` (reject keeps the mark's, [`reject`]).
#[derive(PartialEq)]
pub(crate) struct PropsState {
    style_id: Option<String>,
    props: ParaProperties,
}

/// `props` without its change record and the fragments [`PropsState`]
/// leaves out.
fn without_attachments(mut props: ParaProperties) -> ParaProperties {
    props.change = None;
    if let Some(b) = props.grab_bag.as_deref_mut() {
        b.fragments
            .retain(|f| !is_change_fragment(f) && !is_mark_rpr_fragment(f));
        if b.fragments.is_empty() {
            props.grab_bag = None;
        }
    }
    props
}

impl ParaPropsChange {
    /// The state this record restores ([`PropsState`]).
    fn state(&self) -> PropsState {
        PropsState {
            style_id: self.style_id.clone(),
            props: without_attachments(self.props.clone()),
        }
    }
}

impl Paragraph {
    /// The paragraph's current [`PropsState`].
    pub(crate) fn props_state(&self) -> PropsState {
        let mut props = without_attachments(self.direct_overrides.clone());
        props.list_item = self.direct_list_binding();
        PropsState {
            style_id: self.style_id.clone(),
            props,
        }
    }

    /// Issue #662 — settle the tracked property change of this paragraph
    /// after an edit made it from `before` (the same paragraph as it was):
    /// when its properties changed ([`PropsState`]), a record the change
    /// returned them to is dropped (accepted — tracked or not), and with
    /// `review` a paragraph without a record records `before`'s state
    /// (one record, the original: a pending one is kept). Returns whether
    /// the paragraph changed. A paragraph whose properties the edit left
    /// alone is never touched.
    pub(crate) fn settle_props_change(
        &mut self,
        before: &Paragraph,
        review: Option<ReviewStamp<'_>>,
    ) -> bool {
        let now = self.props_state();
        let was = before.props_state();
        if was == now {
            return false;
        }
        if let Some(change) = self.props_change() {
            if change.state() == now {
                accept(self);
                return true;
            }
            return false;
        }
        let Some(stamp) = review else {
            return false;
        };
        let change = Box::new(ParaPropsChange {
            revision: stamp.format_change(),
            style_id: was.style_id,
            props: was.props,
            list_item: before.list_item,
        });
        self.props.change = Some(change.clone());
        self.direct_overrides.change = Some(change);
        self.dirty = true;
        true
    }
}

impl Paragraph {
    /// Take from `was` what rides on a paragraph's properties without being
    /// one of them ([`PropsState`]): how its mark looks, and a change of its
    /// properties somebody has still to decide.
    pub(crate) fn keep_attachments_of(&mut self, was: &Paragraph) {
        let rides = |f: &&Vec<u8>| is_mark_rpr_fragment(f) || is_change_fragment(f);
        self.mark_style = was.mark_style.clone();
        for (mine, theirs) in [
            (&mut self.direct_overrides, &was.direct_overrides),
            (&mut self.props, &was.props),
        ] {
            let own = GrabBag::fragments_of(&mine.grab_bag).iter();
            let kept = GrabBag::fragments_of(&theirs.grab_bag).iter();
            let fragments: Vec<Vec<u8>> = own
                .filter(|f| !rides(f))
                .chain(kept.filter(rides))
                .cloned()
                .collect();
            mine.grab_bag = (!fragments.is_empty()).then(|| Box::new(GrabBag { fragments }));
            mine.change = theirs.change.clone();
        }
    }

    /// Be the paragraph of the file `was` is: its attributes and how its
    /// properties are spelled; without `identity` not what names it, which
    /// two paragraphs must not share.
    pub(crate) fn keep_source_of(&mut self, was: &Paragraph, identity: bool) {
        let Some(was) = was.source_markup.as_deref() else {
            return;
        };
        let text_len = self.text.len() as u32;
        let markup = self.source_markup.get_or_insert_with(|| {
            Box::new(SourceMarkup {
                text_len,
                ..SourceMarkup::default()
            })
        });
        let names = |a: &SourceAttr| PARAGRAPH_IDENTITY_ATTRS.contains(&a.name.as_str());
        let attrs = was.attrs.iter().filter(|a| identity || !names(a));
        markup.attrs = attrs.cloned().collect();
        markup.ppr = was.ppr.clone();
    }

    /// Issue #1085 — [`Self::settle_props_change`] where a paste gave the
    /// mark of `was` the properties of another paragraph: what was recorded
    /// of that mark before is still what it had first.
    pub(crate) fn settle_replaced_props(&mut self, was: &Paragraph, stamp: ReviewStamp<'_>) {
        if self.props_change().is_none()
            && let Some(first) = &was.direct_overrides.change
        {
            self.props.change = Some(first.clone());
            self.direct_overrides.change = Some(first.clone());
        }
        self.settle_props_change(was, Some(stamp));
    }

    /// Issue #1219 — [`Self::settle_replaced_props`] of a paragraph put in under
    /// review that runs on in `was`, whose mark stays. What was recorded of the
    /// paragraph whose mark went says nothing any more.
    pub(crate) fn settle_joined_props(&mut self, was: &Paragraph, stamp: ReviewStamp<'_>) {
        if self.props_change().is_some() && self.props_change() != was.props_change() {
            accept(self);
        }
        self.settle_replaced_props(was, stamp);
    }

    /// Issue #1216 — this new line stands behind `before` and nothing it could
    /// join follows: it ends with the mark that was there first, `before` with
    /// the new one. What is still to be decided of the old mark comes along,
    /// and how that mark and its paragraph were set is recorded. Where `before`
    /// holds only new text a rejection leaves this line alone: then it is the
    /// element of the file that `before` was.
    pub(crate) fn take_over_mark(&mut self, before: &mut Paragraph, stamp: ReviewStamp<'_>) {
        let new = crate::tracked::mark_change(RevisionKind::Insert, stamp.author, stamp.date);
        self.mark_revisions = std::mem::replace(&mut before.mark_revisions, vec![new]);
        if self.mark_style != before.mark_style {
            let own = std::mem::replace(&mut self.mark_style, before.mark_style.clone());
            self.record_mark_format_change(stamp.author, stamp.date);
            self.mark_style = own;
        }
        self.settle_replaced_props(before, stamp);
        if self.source_markup.is_none()
            && crate::revisions::holds_only_new_text(before)
            && let Some(was) = before.source_markup.as_deref_mut()
        {
            self.source_markup = Some(Box::new(SourceMarkup {
                text_len: self.text.len() as u32,
                attrs: was.attrs.clone(),
                ppr: was.ppr.clone(),
                ..SourceMarkup::default()
            }));
            was.forget_identity();
        }
    }

    /// Issue #1107 — [`Self::settle_replaced_props`] and the formatting of
    /// the mark with it: all of a paragraph's look.
    pub(crate) fn settle_replaced_look(
        &mut self,
        was: &Paragraph,
        stamp: ReviewStamp<'_>,
        look: &crate::tracked_format::Look<'_>,
    ) {
        self.settle_replaced_props(was, stamp);
        self.settle_mark_change(was, Some(stamp), look);
    }

    /// The mark's half of [`Self::settle_run_changes`]: after an edit gave the
    /// mark of `was` another formatting.
    pub(crate) fn settle_mark_change(
        &mut self,
        was: &Paragraph,
        stamp: Option<ReviewStamp<'_>>,
        look: &crate::tracked_format::Look<'_>,
    ) {
        if self.mark_style == was.mark_style {
            return;
        }
        if let Some(stamp) = stamp {
            /* Record against the formatting the mark HAD. */
            let now = std::mem::replace(&mut self.mark_style, was.mark_style.clone());
            self.record_mark_format_change(stamp.author, stamp.date);
            self.mark_style = now;
        }
        self.drop_restored_mark_change(look);
    }
}

/// Issue #662 × #747 — did the edit change the character formatting of
/// the paragraph's runs or of its mark (`ApplyStyle`'s reset)?
fn runs_moved(now: &Paragraph, was: &Paragraph) -> bool {
    now.spans != was.spans || now.mark_style != was.mark_style
}

impl Paragraph {
    /// Issue #662 × #747 — the RUN half of a tracked paragraph command:
    /// applying a style resets the direct character formatting of most of
    /// the paragraph (`reset_direct_formatting_for_style`). With review
    /// mode on that is a formatting change like `ApplyFormatting`'s and
    /// goes through the same recorders (`tracked_format`): each stretch of
    /// text the edit restyled records its formatting from `was` (one record
    /// per run — a pending one is kept), the mark records its old
    /// `mark_style`, and every record whose text / mark LOOKS as recorded
    /// under the new paragraph style (`look`) is dropped again — so only
    /// the runs that really changed carry a `<w:rPrChange>`, and rejecting
    /// the style brings back the size the reset removed. `was` is the same
    /// paragraph before the edit (same text). Returns whether the paragraph
    /// changed.
    pub(crate) fn settle_run_changes(
        &mut self,
        was: &Paragraph,
        stamp: ReviewStamp<'_>,
        look: &crate::tracked_format::Look<'_>,
    ) -> bool {
        let whole = (0, self.text.len() as u32);
        self.settle_run_changes_in(was, whole, Some(stamp), look)
    }

    /// Issue #847 — [`Self::settle_run_changes`] for a command that
    /// restyled the bytes `[lo, hi)` only (char boundaries), tracked or not:
    /// without a `stamp` nothing is recorded, but a record whose text or mark
    /// the command returned to its recorded look still goes (issues #381 /
    /// #372, as for every formatting command).
    fn settle_run_changes_in(
        &mut self,
        was: &Paragraph,
        (lo, hi): (u32, u32),
        stamp: Option<ReviewStamp<'_>>,
        look: &crate::tracked_format::Look<'_>,
    ) -> bool {
        if !runs_moved(self, was) || self.text != was.text {
            return false;
        }
        let (revisions, mark_revisions) = (self.revisions.clone(), self.mark_revisions.clone());
        if self.spans != was.spans {
            if let Some(stamp) = stamp {
                /* Record against the formatting the runs HAD. */
                let now = std::mem::replace(&mut self.spans, was.spans.clone());
                self.record_format_change(lo, hi, stamp.author, stamp.date);
                self.spans = now;
            }
            self.drop_restored_format_changes(lo, hi, look);
        }
        self.settle_mark_change(was, stamp, look);
        let changed = self.revisions != revisions || self.mark_revisions != mark_revisions;
        if changed {
            self.dirty = true;
        }
        changed
    }
}

impl DocumentTree {
    /// Issue #847 — settle the tracked records of a command that changed
    /// the character and the paragraph formatting of `targets` in one step:
    /// `self` is what it made of `before` (same blocks, same text). The
    /// character half of a target is its covered bytes and mark
    /// ([`Paragraph::settle_run_changes`]), the paragraph half its properties
    /// ([`Paragraph::settle_props_change`]); both are recorded with
    /// `review`. A record the command returned its text, mark or paragraph
    /// to is dropped either way.
    pub(crate) fn settle_format_changes(
        &self,
        before: &DocumentTree,
        targets: &[RangeTarget],
        review: Option<ReviewStamp<'_>>,
    ) -> Self {
        self.settle_changes_of(before, targets, review, false)
    }

    /// Issue #1298 — [`Self::settle_format_changes`] for a command that moved
    /// formatting into a style ([`crate::tracked_format::Look::as_written`]).
    pub(crate) fn settle_moved_formatting(
        &self,
        before: &DocumentTree,
        targets: &[RangeTarget],
        review: Option<ReviewStamp<'_>>,
    ) -> Self {
        self.settle_changes_of(before, targets, review, true)
    }

    fn settle_changes_of(
        &self,
        before: &DocumentTree,
        targets: &[RangeTarget],
        review: Option<ReviewStamp<'_>>,
        as_written: bool,
    ) -> Self {
        /* Only the paragraphs with something to settle are visited, as in
        [`Self::settle_paragraph_changes`]. */
        let work: Vec<(&RangeTarget, &Paragraph)> = targets
            .iter()
            .filter_map(|target| {
                let now = self.paragraph_at_path(&target.path)?;
                let was = before.paragraph_at_path(&target.path)?;
                let runs = runs_moved(now, was)
                    && (review.is_some()
                        || !now.revisions.is_empty()
                        || !now.mark_revisions.is_empty());
                let props = (review.is_some() || now.props_change().is_some())
                    && now.props_state() != was.props_state();
                (runs || props).then_some((target, was))
            })
            .collect();
        if work.is_empty() {
            return self.clone();
        }
        let paths: Vec<BlockPath> = work.iter().map(|(t, _)| t.path.clone()).collect();
        let mut looks = crate::tracked_format::Looks::of(self);
        let mut blocks = self.blocks.clone();
        let changed = crate::mutate_changed_paragraphs_in_top(&mut blocks, &paths, |k, para| {
            let (target, was) = work[k];
            let look = if as_written {
                crate::tracked_format::Look::as_written()
            } else {
                looks.at(&target.path, para.style_id.as_deref())
            };
            let covered = (para.snap_offset(target.lo), para.snap_offset(target.hi));
            let props = para.settle_props_change(was, review);
            let runs = para.settle_run_changes_in(was, covered, review, &look);
            props || runs
        });
        if changed {
            self.with_blocks(blocks)
        } else {
            self.clone()
        }
    }
}

impl DocumentTree {
    /// Issue #662 — the ONE recorder of paragraph-property changes: `self`
    /// is what a paragraph-level command made of `before`, `paths` the
    /// paragraphs it addressed (they address the same paragraphs in
    /// both trees — a paragraph command moves no block). Every one whose
    /// properties changed settles its `<w:pPrChange>`
    /// ([`Paragraph::settle_props_change`]: recorded with `review`, a
    /// restored record dropped either way).
    pub fn settle_paragraph_changes(
        &self,
        before: &DocumentTree,
        paths: &[BlockPath],
        review: Option<ReviewStamp<'_>>,
    ) -> Self {
        /* Only the paragraphs with something to settle are visited (a
        mutation pass clones each top-level block it enters — a big table
        formatted cell by cell must not pay it for nothing). */
        let work: Vec<(BlockPath, &Paragraph)> = paths
            .iter()
            .filter_map(|path| {
                let now = self.paragraph_at_path(path)?;
                let was = before.paragraph_at_path(path)?;
                let props_moved = (review.is_some() || now.props_change().is_some())
                    && now.props_state() != was.props_state();
                (props_moved || (review.is_some() && runs_moved(now, was)))
                    .then(|| (path.clone(), was))
            })
            .collect();
        if work.is_empty() {
            return self.clone();
        }
        let work_paths: Vec<BlockPath> = work.iter().map(|(p, _)| p.clone()).collect();
        let mut looks = crate::tracked_format::Looks::of(self);
        let mut blocks = self.blocks.clone();
        let changed =
            crate::mutate_changed_paragraphs_in_top(&mut blocks, &work_paths, |k, para| {
                let was = work[k].1;
                let props = para.settle_props_change(was, review);
                let runs = review.is_some_and(|stamp| {
                    let look = looks.at(&work_paths[k], para.style_id.as_deref());
                    para.settle_run_changes(was, stamp, &look)
                });
                props || runs
            });
        if changed {
            self.with_blocks(blocks)
        } else {
            self.clone()
        }
    }

    /// Issue #662 — run the paragraph-level range command `f` (alignment,
    /// indents, spacing, direction, style, borders, shading, tab stops,
    /// list membership and level — every one resolves its paragraphs with
    /// [`Self::range_paragraph_paths`]) over `[start, end]`, then settle the
    /// tracked property change of each paragraph it reached
    /// ([`Self::settle_paragraph_changes`]). `None` when `f` changed
    /// nothing.
    pub fn paragraph_command(
        &self,
        start: LogicalPos,
        end: LogicalPos,
        review: Option<ReviewStamp<'_>>,
        f: impl FnOnce(&Self, LogicalPos, LogicalPos) -> Option<Self>,
    ) -> Option<Self> {
        let (start, end) = crate::order_positions(start, end);
        let paths = self.range_paragraph_paths(&start, &end);
        let after = f(self, start, end)?;
        Some(after.settle_paragraph_changes(self, &paths, review))
    }
}
