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
//!   it. The look is the run's formatting over what its paragraph style
//!   gives it, an unset on/off property read as off: the explicit OFF an
//!   un-bold writes (`<w:b w:val="0"/>`) looks like the unset bold of
//!   plain text in a plain paragraph, not in a bold heading.
//!
//! The writer serializes each engine-made record as the run's
//! `<w:rPrChange>` (format-docx `writer`, issue #381), and the reader reads
//! it back as the same revision, so accept / reject work after a reopen.

use crate::{
    BlockPath, DocumentTree, Paragraph, RangeTarget, Revision, RevisionKind, SpanStyle,
    UnderlineStyle, VertAlign,
};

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
        let live: Vec<&RangeTarget> = targets.iter().filter(|t| t.lo < t.hi || t.mark).collect();
        if live.is_empty() {
            return self.clone();
        }
        let paths: Vec<BlockPath> = live.iter().map(|t| t.path.clone()).collect();
        let mut blocks = self.blocks.clone();
        let cascade = self.style_cascade();
        crate::mutate_paragraphs_in_top(&mut blocks, &paths, |k, para| {
            let target = live[k];
            let (lo, hi) = (para.snap_offset(target.lo), para.snap_offset(target.hi));
            if lo < hi {
                para.record_format_change(lo, hi, author, date);
                *para = para.apply_style(lo, hi, patch.clone());
                let inherited = cascade.run(&self.style_run_defaults, para.style_id.as_deref());
                para.drop_restored_format_changes(lo, hi, &inherited);
            }
            if target.mark && para.text.is_empty() {
                let mark = para.mark_style.as_deref().cloned().unwrap_or_default();
                para.mark_style = Some(Box::new(mark.merged_with(patch.clone())));
            }
        });
        self.with_blocks(blocks)
    }
}

impl Paragraph {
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
    /// `FormatChange` recorded for them ([`look`] over `inherited`, the
    /// paragraph style's run formatting) are no longer changed. Their part
    /// of the revision goes (the rest keeps it — the first piece keeps the
    /// source `w:id`, like [`crate::tracked::split_revisions`]), and so
    /// does the `<w:rPrChange>` a source run carries for them in its grab
    /// bag.
    pub(crate) fn drop_restored_format_changes(&mut self, lo: u32, hi: u32, inherited: &SpanStyle) {
        if !self
            .revisions
            .iter()
            .any(|r| r.kind == RevisionKind::FormatChange && r.start < hi && lo < r.end)
        {
            return;
        }
        let mut restored: Vec<(u32, u32)> = Vec::new();
        let mut kept: Vec<Revision> = Vec::with_capacity(self.revisions.len());
        for r in std::mem::take(&mut self.revisions) {
            if r.kind != RevisionKind::FormatChange || r.end <= lo || hi <= r.start {
                kept.push(r);
                continue;
            }
            let prev = look(
                inherited,
                r.prev_attrs.as_ref().unwrap_or(&SpanStyle::default()),
            );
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
                let back = lo <= a && b <= hi && look(inherited, &self.style_at(a)) == prev;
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
                    restored.push((a, b));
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
        for (a, b) in restored {
            let recorded = self
                .spans
                .iter()
                .any(|s| s.start < b && a < s.end && s.style.for_typing() != s.style);
            if recorded {
                *self = self.restyle_with(a, b, |style| style.for_typing());
            }
        }
    }
}

/// Issue #381 — how a run formatted `style` looks in a paragraph whose
/// style gives its runs `inherited`: the run's formatting (revision
/// records excluded) over the inherited one, every unset on/off property
/// read as off, an unset underline as none and an unset vertical
/// alignment as the baseline.
fn look(inherited: &SpanStyle, style: &SpanStyle) -> SpanStyle {
    let mut s = inherited.clone().merged_with(style.for_typing());
    for flag in [
        &mut s.bold,
        &mut s.bold_cs,
        &mut s.italic,
        &mut s.italic_cs,
        &mut s.strike,
        &mut s.caps,
        &mut s.small_caps,
    ] {
        flag.get_or_insert(false);
    }
    s.underline.get_or_insert(UnderlineStyle::None);
    s.vert_align.get_or_insert(VertAlign::Baseline);
    s
}
