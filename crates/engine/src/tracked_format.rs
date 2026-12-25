//! Issue #381 — recording a character-formatting change made with review
//! mode on (`<w:rPrChange>`, ECMA-376 §17.13.5.31).
//!
//! Word keeps ONE record per run: the formatting the run had before the
//! first tracked change touched it. The model follows that:
//!
//! - a change records one `FormatChange` revision per stretch of
//!   uniformly formatted text it reaches, carrying THAT stretch's
//!   formatting as `prev_attrs` (a range over plain and italic text
//!   rejects back to plain and italic, not to the style at its start);
//! - bytes a pending `FormatChange` already covers record nothing — that
//!   revision still holds their original formatting;
//! - bytes a formatting change returns to their recorded LOOK lose the
//!   record (bold, then un-bold, leaves no revision) — and, for a record
//!   read from `.docx`, the `<w:rPrChange>` riding the run's grab bag with
//!   it — and get the recorded formatting itself back, as a rejection gives
//!   it: nothing is left that no record speaks of. The look is the run's formatting over what its paragraph style
//!   gives it, an unset on/off property read as off: the explicit OFF an
//!   un-bold writes (`<w:b w:val="0"/>`) looks like the unset bold of
//!   plain text in a plain paragraph, not in a bold heading.
//!
//! The writer serializes each engine-made record as the run's
//! `<w:rPrChange>` (format-docx `writer`, issue #381), and the reader reads
//! it back as the same revision, so accept / reject work after a reopen.
//!
//! Issue #372 — a covered paragraph MARK (`RangeTarget::mark`, issue
//! #489: the formatting reaches it) records its change the same way: ONE
//! `FormatChange` in `Paragraph::mark_revisions` per mark (the original
//! `mark_style` as `prev_attrs`; `None` = the mark had no modeled
//! formatting), dropped again when a later change makes the mark look as
//! recorded. It is the mark's `<w:pPr><w:rPr><w:rPrChange>`: the reader
//! lifts a source one into the same slot, the writer re-injects it as the
//! mark `<w:rPr>`'s last child, and the resolver's mark walk accepts (drop
//! the record) or rejects (restore `prev_attrs`) it.

use crate::para_change::is_mark_rpr_fragment;
use crate::table_style::CellCascades;
use crate::text_ground::{AUTOMATIC, NO_COLOR};
use crate::{
    BlockPath, DocumentTree, GrabBag, Paragraph, RangeTarget, Revision, RevisionKind, SpanStyle,
    StyleCascade, UnderlineStyle, VertAlign,
};

/// How formatted text LOOKS in one paragraph (module docs): a run
/// formatting folded over the paragraph's run baseline through the ONE
/// text fold ([`StyleCascade::text_style`], issue #558 — the default
/// character style included), revision records excluded, every unset
/// on/off property read as off, an unset underline as none, an unset
/// vertical alignment as the baseline, an unset colour as the automatic one
/// and unset colours behind the text as none.
pub(crate) struct Look<'a> {
    /// `None`: how it looks does not count ([`Self::as_written`]).
    cascade: Option<StyleCascade<'a>>,
    base: SpanStyle,
    /// `base` without what the file is only assumed to look like
    /// ([`DocumentTree::look_is_assumed`]); `None`: it says all of `base`.
    said: Option<SpanStyle>,
}

/// The [`Look`]s of the paragraphs a command walks, each in its own place: a
/// table's style belongs to the look of the text in its cells.
pub(crate) struct Looks<'a> {
    places: CellCascades<'a>,
    run_defaults: &'a SpanStyle,
    assumed: bool,
}

impl<'a> Looks<'a> {
    pub(crate) fn of(doc: &'a DocumentTree) -> Self {
        Self {
            places: CellCascades::of(doc),
            run_defaults: &doc.style_run_defaults,
            assumed: doc.look_is_assumed(),
        }
    }

    /// The look of text in the paragraph at `path`, in the style `style_id`.
    pub(crate) fn at(&mut self, path: &BlockPath, style_id: Option<&str>) -> Look<'_> {
        let here = self.places.at(path);
        let nothing = SpanStyle::default();
        Look {
            said: (self.assumed).then(|| here.run(&nothing, style_id)),
            ..Look::new(here, self.run_defaults, style_id)
        }
    }
}

impl<'a> Look<'a> {
    /// The look of text in a `style_id` paragraph of a document whose
    /// `<w:docDefaults>` run formatting is `run_defaults`.
    pub(crate) fn new(
        cascade: StyleCascade<'a>,
        run_defaults: &SpanStyle,
        style_id: Option<&str>,
    ) -> Self {
        Self {
            cascade: Some(cascade),
            base: cascade.run(run_defaults, style_id),
            said: None,
        }
    }

    /// Issue #1298 — for a command that keeps how the text looks and moves
    /// what makes it look so into a style: a record is of no change any more
    /// only where the text SAYS what was recorded.
    pub(crate) fn as_written() -> Self {
        Self {
            cascade: None,
            base: SpanStyle::default(),
            said: None,
        }
    }

    pub(crate) fn of(&self, style: &SpanStyle) -> SpanStyle {
        self.over(&self.base, style)
    }

    /// [`Self::of`] as far as the file says it: what decides whether a value
    /// is written ([`Self::set_by_hand`]) and whether a change is one.
    pub(crate) fn said_of(&self, style: &SpanStyle) -> SpanStyle {
        self.over(self.said.as_ref().unwrap_or(&self.base), style)
    }

    fn over(&self, base: &SpanStyle, style: &SpanStyle) -> SpanStyle {
        let own = style.for_typing();
        let Some(cascade) = self.cascade else {
            return own;
        };
        let mut s = cascade.text_style(base, Some(&own));
        for flag in [
            &mut s.bold,
            &mut s.bold_cs,
            &mut s.italic,
            &mut s.italic_cs,
            &mut s.strike,
            &mut s.caps,
            &mut s.small_caps,
            &mut s.vanish,
            &mut s.rtl,
        ] {
            flag.get_or_insert(false);
        }
        s.advanced.spacing_twips.get_or_insert(0);
        s.advanced.scale_pct.get_or_insert(100);
        s.advanced.position_half_pt.get_or_insert(0);
        s.letters.spell_out();
        s.underline.get_or_insert(UnderlineStyle::None);
        s.vert_align.get_or_insert(VertAlign::Baseline);
        s.highlight.get_or_insert(NO_COLOR);
        s.bg_color.get_or_insert(NO_COLOR);
        if !s.says_color() {
            s.color = Some(AUTOMATIC);
        }
        s.forget_spelled_typography();
        s
    }
}

impl DocumentTree {
    /// Issue #381 — [`Self::apply_style_targets`] with review mode on:
    /// every covered paragraph records its formatting change (see the
    /// module docs) before the patch is applied, and drops the records the
    /// patch made obsolete after.
    pub fn tracked_apply_style_targets(
        &self,
        targets: &[RangeTarget],
        patch: SpanStyle,
        author: &str,
        date: &str,
    ) -> Self {
        self.try_tracked_apply_style_targets(targets, patch, author, date)
            .unwrap_or_else(|| self.clone())
    }

    /// Issue #783 — [`Self::tracked_apply_style_targets`], `None` when the
    /// patch changes no character and no mark of the targets. A format
    /// change that changes nothing records nothing: the record taken
    /// before the patch is dropped again by the restored-look rule, so the
    /// paragraph compares equal and nothing is pushed.
    pub fn try_tracked_apply_style_targets(
        &self,
        targets: &[RangeTarget],
        patch: SpanStyle,
        author: &str,
        date: &str,
    ) -> Option<Self> {
        let live: Vec<&RangeTarget> = targets.iter().filter(|t| t.lo < t.hi || t.mark).collect();
        if live.is_empty() {
            return None;
        }
        let paths: Vec<BlockPath> = live.iter().map(|t| t.path.clone()).collect();
        let mut blocks = self.blocks.clone();
        let mut looks = Looks::of(self);
        let changed = crate::mutate_format_in_top(&mut blocks, &paths, |k, para| {
            let target = live[k];
            let look = looks.at(&target.path, para.style_id.as_deref());
            let (lo, hi) = (para.snap_offset(target.lo), para.snap_offset(target.hi));
            if lo < hi {
                para.record_format_change(lo, hi, author, date);
                *para = para.set_by_hand((lo, hi), &look, &patch);
                para.drop_restored_format_changes(lo, hi, &look);
            }
            if target.mark {
                /* Issue #372 — the mark records its change too. */
                para.record_mark_format_change(author, date);
                para.patch_mark(&look, &patch);
                para.drop_restored_mark_change(&look);
            }
        });
        changed.then(|| self.with_blocks(blocks))
    }
}

impl Paragraph {
    /// Issue #372 — record the MARK's formatting change BEFORE the mark
    /// is patched: one `FormatChange` in `mark_revisions` (appended, after
    /// any insertion / deletion of the mark), `prev_attrs` = the current
    /// `mark_style` (`None`: the mark had no modeled formatting). A mark
    /// that already carries one records nothing — that one holds the
    /// original formatting (one record per mark, like a run).
    pub(crate) fn record_mark_format_change(&mut self, author: &str, date: &str) {
        if self
            .mark_revisions
            .iter()
            .any(|r| r.kind == RevisionKind::FormatChange)
        {
            return;
        }
        self.mark_revisions.push(Revision {
            start: 0,
            end: 0,
            kind: RevisionKind::FormatChange,
            author: author.to_owned(),
            date: date.to_owned(),
            id: None,
            prev_attrs: self.mark_style.as_deref().cloned(),
            move_name: None,
        });
    }

    /// What is pending about the look of this mark, for a new mark that looks
    /// like it: a rejection finds it on either of them.
    pub(crate) fn pending_mark_look(&self) -> impl Iterator<Item = Revision> + '_ {
        let looks = |r: &&Revision| r.kind == RevisionKind::FormatChange;
        self.mark_revisions.iter().filter(looks).map(|r| Revision {
            id: None,
            ..r.clone()
        })
    }

    /// What the paragraph mark says about its look.
    pub(crate) fn mark_look(&self) -> SpanStyle {
        self.mark_style.as_deref().cloned().unwrap_or_default()
    }

    /// The mark says `look` from now on. One that comes to say nothing says so
    /// where its file spells something: `None` is the mark as the file has it.
    pub(crate) fn set_mark_look(&mut self, look: SpanStyle) {
        let mut spelled = GrabBag::fragments_of(&self.props.grab_bag).iter();
        let spelled = spelled.any(|f| is_mark_rpr_fragment(f));
        self.mark_style = (spelled || look != SpanStyle::default()).then(|| Box::new(look));
    }

    /// Issue #489 — the covered mark takes the character formatting
    /// `patch` (`Paragraph::mark_style`; it sizes the last line and types
    /// into the emptied paragraph), by the rule of text
    /// ([`Look::set_by_hand`]).
    pub(crate) fn patch_mark(&mut self, look: &Look<'_>, patch: &SpanStyle) {
        let own = self.mark_style.as_deref().cloned().unwrap_or_default();
        self.mark_style = self.mark_from(look.set_by_hand(own, patch));
    }

    /// Issue #372 — after the mark's formatting changed (tracked or not):
    /// a mark `FormatChange` whose recorded formatting LOOKS like the
    /// mark again ([`Look`]) is no longer a change and goes, and the mark
    /// has that formatting again.
    pub(crate) fn drop_restored_mark_change(&mut self, look: &Look<'_>) {
        let now = look.said_of(self.mark_style.as_deref().unwrap_or(&SpanStyle::default()));
        let restored = self.mark_revisions.iter().position(|r| {
            let was = || r.prev_attrs.clone().unwrap_or_default();
            r.kind == RevisionKind::FormatChange && look.said_of(&was()) == now
        });
        if let Some(i) = restored {
            let change = self.mark_revisions.remove(i);
            self.reject_mark_format_change(&change);
        }
    }

    /// Issue #1110 — the mark looks like `look` from now on, a change by
    /// `stamp`'s author; one that has the recorded look again is no change.
    pub(crate) fn give_mark_look(
        &mut self,
        look: Option<Box<SpanStyle>>,
        stamp: crate::ReviewStamp<'_>,
    ) {
        let now = look.as_deref().cloned().unwrap_or_default();
        if self.mark_style.as_deref().cloned().unwrap_or_default() != now {
            self.record_mark_format_change(stamp.author, stamp.date);
        }
        self.mark_style = look;
        self.mark_revisions.retain(|r| {
            r.kind != RevisionKind::FormatChange || r.prev_attrs.clone().unwrap_or_default() != now
        });
        self.dirty = true;
    }

    /// Issue #372 — reject the mark formatting change `rev`: the mark
    /// takes its recorded formatting back.
    pub(crate) fn reject_mark_format_change(&mut self, rev: &Revision) {
        self.mark_style = rev.prev_attrs.clone().map(Box::new);
        self.dirty = true;
    }

    /// Issue #381 — record a `FormatChange` over `[lo, hi)` BEFORE its
    /// formatting changes: one revision per stretch of one current style
    /// that no pending `FormatChange` covers, `prev_attrs` = that style
    /// (revision records excluded, [`SpanStyle::for_typing`]).
    pub(crate) fn record_format_change(&mut self, lo: u32, hi: u32, author: &str, date: &str) {
        let covered: Vec<(u32, u32)> = self
            .revisions
            .iter()
            .filter(|r| r.kind == RevisionKind::FormatChange && r.start < r.end)
            .map(|r| (r.start, r.end))
            .collect();
        let mut bounds = vec![lo, hi];
        for &(s, e) in &covered {
            bounds.extend([s, e]);
        }
        for s in &self.spans {
            bounds.extend([s.start, s.end]);
        }
        bounds.retain(|&b| lo <= b && b <= hi);
        bounds.sort_unstable();
        bounds.dedup();
        let mut fresh: Vec<Revision> = Vec::new();
        for w in bounds.windows(2) {
            let (a, b) = (w[0], w[1]);
            if covered.iter().any(|&(s, e)| s <= a && b <= e) {
                continue;
            }
            let prev = self.style_at(a).for_typing();
            match fresh.last_mut() {
                Some(last) if last.end == a && last.prev_attrs.as_ref() == Some(&prev) => {
                    last.end = b;
                }
                _ => fresh.push(Revision {
                    start: a,
                    end: b,
                    kind: RevisionKind::FormatChange,
                    author: author.to_owned(),
                    date: date.to_owned(),
                    id: None,
                    prev_attrs: Some(prev),
                    move_name: None,
                }),
            }
        }
        self.revisions.extend(fresh);
    }

    /// Issue #381 — after a formatting change over `[lo, hi)` (tracked or
    /// not): the bytes of that range that LOOK again like what a
    /// `FormatChange` recorded for them ([`Look`]) are no longer changed. Their part
    /// of the revision goes (the rest keeps it — the first piece keeps the
    /// source `w:id`, like [`crate::tracked::split_revisions`]), and so
    /// does the `<w:rPrChange>` a source run carries for them in its grab
    /// bag: they have the recorded formatting again.
    pub(crate) fn drop_restored_format_changes(&mut self, lo: u32, hi: u32, look: &Look<'_>) {
        if !self
            .revisions
            .iter()
            .any(|r| r.kind == RevisionKind::FormatChange && r.start < hi && lo < r.end)
        {
            return;
        }
        let mut restored: Vec<(u32, u32, SpanStyle)> = Vec::new();
        let mut kept: Vec<Revision> = Vec::with_capacity(self.revisions.len());
        for r in std::mem::take(&mut self.revisions) {
            if r.kind != RevisionKind::FormatChange || r.end <= lo || hi <= r.start {
                kept.push(r);
                continue;
            }
            let recorded = r.prev_attrs.clone().unwrap_or_default();
            let prev = look.said_of(&recorded);
            let mut bounds = vec![r.start, r.end, lo.max(r.start), hi.min(r.end)];
            for s in &self.spans {
                bounds.extend([s.start, s.end]);
            }
            bounds.retain(|&b| r.start <= b && b <= r.end);
            bounds.sort_unstable();
            bounds.dedup();
            /* (start, end, restored) pieces, adjacent equal flags merged. */
            let mut pieces: Vec<(u32, u32, bool)> = Vec::new();
            for w in bounds.windows(2) {
                let (a, b) = (w[0], w[1]);
                let back = lo <= a && b <= hi && look.said_of(&self.style_at(a)) == prev;
                match pieces.last_mut() {
                    Some(last) if last.1 == a && last.2 == back => last.1 = b,
                    _ => pieces.push((a, b, back)),
                }
            }
            if !pieces.iter().any(|p| p.2) {
                kept.push(r);
                continue;
            }
            let mut first = true;
            for (a, b, back) in pieces {
                if back {
                    restored.push((a, b, recorded.clone()));
                    continue;
                }
                kept.push(Revision {
                    start: a,
                    end: b,
                    id: if first { r.id } else { None },
                    ..r.clone()
                });
                first = false;
            }
        }
        self.revisions = kept;
        for (a, b, style) in restored {
            *self = self.set_style(a, b, style);
        }
    }
}
