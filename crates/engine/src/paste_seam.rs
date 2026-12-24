//! Where pasted text meets the paragraph it goes into (issues #1114 / #373 /
//! #1107 / #1120).
//!
//! The look of a paragraph — its style, its list, where it stands, which way
//! it runs, how its mark is formatted — belongs to its mark, and a paste
//! brings no mark for the text it ends in. So text of the target that its mark
//! still ends keeps the target's look, whatever was put in front of it. A
//! paragraph that says nothing has no look worth keeping: it takes the one of
//! what comes into it, which review mode records like a command's. Behind
//! whole lines (the copy ends with a mark) nothing comes into it: it keeps its
//! look, empty or not.
//!
//! What stands in the target beside its text (runs, bookmarks, content
//! controls) makes room for a paste as it does for typing. A content control
//! of the line that several paragraphs go through becomes what Enter makes of
//! it ([`control_split`], issue #1296): one in the first and one in the last of
//! them, or one around them all.

use crate::content_control::pairs;
use crate::control_split::{self, ControlCut, Lifted};
use crate::para_change::is_mark_rpr_fragment;
use crate::tracked::mark_change;
use crate::tracked_format::Look;
use crate::{
    Block, DocumentTree, Paragraph, ReviewStamp, RevisionKind, SourceMarkup, StyleCascade,
    control_copy,
};

impl Paragraph {
    /// The characters a reader is left with once every tracked deletion is
    /// accepted, each with its place. One pass over the text and the
    /// deletions: a file may hold any number of both.
    pub fn kept_chars(&self) -> impl Iterator<Item = (usize, char)> + '_ {
        let mut deletions: Vec<(usize, usize)> = self
            .revisions
            .iter()
            .filter(|r| r.kind.removes_on_accept())
            .map(|r| (r.start as usize, r.end as usize))
            .collect();
        crate::sort::natural(&mut deletions);
        let mut deletions = deletions.into_iter().peekable();
        let mut gone_to = 0;
        self.text.char_indices().filter(move |(at, _)| {
            while let Some((_, end)) = deletions.next_if(|(start, _)| start <= at) {
                gone_to = gone_to.max(end);
            }
            *at >= gone_to
        })
    }

    /// Whether it says something itself. The text a paste replaces is still
    /// there in review mode, and gone all the same.
    pub(crate) fn says_something(&self) -> bool {
        self.kept_chars().next().is_some()
    }

    /// Where the struck text at byte `at` ends; `at`, where there is none.
    fn behind_struck(&self, at: u32) -> u32 {
        let struck = self.revisions.iter().filter(|r| r.kind.removes_on_accept());
        let mut struck: Vec<(u32, u32)> = struck.map(|r| (r.start, r.end)).collect();
        crate::sort::natural(&mut struck);
        let through = |at: u32, (from, to): (u32, u32)| match from <= at {
            true => at.max(to),
            false => at,
        };
        struck.into_iter().fold(at, through)
    }

    /// `self` with the look of `other`: its style, its own formatting, its
    /// list and the formatting of its mark.
    pub(crate) fn with_look_of(mut self, other: &Paragraph) -> Paragraph {
        self.props = other.props.clone();
        self.style_id = other.style_id.clone();
        self.direct_overrides = other.direct_overrides.clone();
        self.list_item = other.list_item;
        self.resolved_marker = other.resolved_marker.clone();
        self.resolved_list_indent = other.resolved_list_indent;
        self.mark_style = other.mark_style.clone();
        self
    }

    /// What the file says of it with `len` bytes put in at `at`: a run goes
    /// on, an empty content control takes them in, as when they are typed.
    fn markup_with_room(&self, at: u32, len: u32) -> Option<Box<SourceMarkup>> {
        let mut markup = self.source_markup.clone();
        SourceMarkup::note_insert(&mut markup, self.text.len() as u32, at, len);
        markup
    }

    /// [`Self::markup_with_room`] for the text of `pasted`, with the content
    /// controls (issue #1088) and the ends of bookmarks (issue #1035) in it.
    fn markup_with(&self, at: u32, pasted: &Paragraph) -> Option<Box<SourceMarkup>> {
        let len = pasted.text.len() as u32;
        let mut markup = self.markup_with_room(at, len);
        control_copy::put_in(&mut markup, (at, self.text.len() as u32 + len), pasted);
        markup
    }
}

/// What the file says of the mark of `p` itself.
fn of_mark(p: &Paragraph) -> Option<&Vec<u8>> {
    let bag = p.direct_overrides.grab_bag.as_deref()?;
    bag.fragments.iter().find(|f| is_mark_rpr_fragment(f))
}

/// What stands in the place of a paragraph something was pasted into.
pub(crate) struct Pasted {
    pub(crate) blocks: Vec<Block>,
    /// Where the paste ends in the last of them.
    pub(crate) caret: u32,
    /// Where the target was cut in two.
    pub(crate) cut: u32,
}

/// The target cut in two where a content control of its line is.
struct Halves {
    /// The first pasted paragraph is in it.
    head: Paragraph,
    rest: Paragraph,
    /// The controls that stand around all the paragraphs from now on.
    around: Lifted,
    cut: u32,
}

/// A paste into `target`.
struct Seam<'a> {
    doc: &'a DocumentTree,
    cascade: StyleCascade<'a>,
    target: &'a Paragraph,
    review: Option<ReviewStamp<'a>>,
}

impl Seam<'_> {
    /// `piece`, a part of the target with what was pasted, `pasted`, beside
    /// `own`, the text of the target in it.
    fn dressed(&self, piece: Paragraph, own: &Paragraph, pasted: &Paragraph) -> Paragraph {
        if own.says_something() {
            return self.settled(piece.with_look_of(self.target));
        }
        let mut out = piece.with_look_of(pasted);
        /* The mark is the target's: what the file says of it beyond its
        look stays, and its look is stated, or the file's would count. */
        let of_mark = of_mark(self.target).filter(|f| of_mark(pasted) != Some(*f));
        if let Some(of_mark) = of_mark {
            for props in [&mut out.props, &mut out.direct_overrides] {
                let bag = props.grab_bag.get_or_insert_default();
                bag.fragments.retain(|f| !is_mark_rpr_fragment(f));
                bag.fragments.push(of_mark.clone());
            }
            out.mark_style.get_or_insert_default();
        }
        self.settled(out)
    }

    /// `out`, which stands for the target, with its new look recorded and
    /// what the file recorded of it read through the style it has now.
    fn settled(&self, mut out: Paragraph) -> Paragraph {
        let defaults = &self.doc.style_defaults;
        self.cascade.recompute_recorded(&mut out, defaults);
        if let Some(stamp) = self.review {
            let run_defaults = &self.doc.style_run_defaults;
            let look = Look::new(self.cascade, run_defaults, out.style_id.as_deref());
            out.settle_replaced_look(self.target, stamp, &look);
        }
        out
    }

    /// The target with `pasted` put in at `at`, its look aside, and what
    /// stands in front of that.
    fn filled(&self, at: u32, pasted: &Paragraph) -> (Paragraph, Paragraph) {
        let (head, tail) = self.target.split_at(at);
        let mut out = head.concat(pasted).concat(&tail);
        out.source_markup = self.target.markup_with(at, pasted);
        (out, head)
    }

    /// The target with `pasted` put in at `at`.
    fn inside(&self, at: u32, pasted: &Paragraph) -> Paragraph {
        let (mut out, head) = self.filled(at, pasted);
        let len = pasted.text.len() as u32;
        /* Issue #1132 — what is pasted into a date is a correction of it. */
        match self.review {
            Some(_) => out.corrected_in_review(&head.fields),
            None => out.note_corrected(at, at + len),
        }
        self.dressed(out, self.target, pasted)
    }

    /// The halves of the target where several blocks pasted at `at`, the first
    /// of them the paragraph `first`, go through a content control of its line;
    /// `None`: there is none.
    fn through_a_control(&self, at: u32, first: Option<&Paragraph>) -> Option<Halves> {
        let markup = self.target.source_markup.as_deref()?;
        let there = &markup.markers;
        let touched = |&(o, c): &(usize, usize)| there[o].at <= at && at <= there[c].at;
        if !markup.offsets_valid(self.target.text.len()) || !pairs(there).iter().any(touched) {
            return None;
        }
        let new = first.map_or(0, |p| p.text.len() as u32);
        let mut all = first.map_or_else(|| self.target.clone(), |p| self.filled(at, p).0);
        all.join_pieces(at + new);
        let mut cut = at + new;
        if self.review.is_some() {
            /* What the paste takes the place of is still there, struck. It
            stays with the first half, or its control would be in both with
            nothing in one of them once that is accepted. */
            let end = all.behind_struck(cut);
            let there = all.source_markup.as_deref().map_or(&[][..], |m| &m.markers);
            let begins = pairs(there).into_iter().filter(|p| there[p.0].at == cut);
            let goes_down = begins.min().is_some_and(|(_, c)| there[c].at > end);
            if new > 0 || !goes_down {
                cut = end;
            }
        }
        let mut around = Lifted::default();
        if let Some((ready, lifted)) = control_split::ready_for_enter(&all, cut) {
            (all, around) = (ready, lifted);
        }
        let (head, mut rest) = all.split_controls_too(cut, ControlCut::Closed);
        self.doc.name_halves(&head, &mut rest);
        Some(Halves {
            head,
            rest,
            around,
            cut: cut - new,
        })
    }

    /// `head`, what stands in front of the paste, with the first pasted
    /// paragraph behind it.
    fn first(&self, head: &Paragraph, pasted: &Paragraph) -> Paragraph {
        let mut out = head.concat(pasted);
        out.source_markup = head.markup_with(head.text.len() as u32, pasted);
        self.begun(out, head, pasted)
    }

    /// `out`, the first paragraph of several, `own` what stands in front of
    /// the paste in it: with nothing in front it is the first pasted one.
    fn begun(&self, mut out: Paragraph, own: &Paragraph, pasted: &Paragraph) -> Paragraph {
        if !own.text.is_empty() {
            if self.review.is_some() {
                out.mark_revisions.extend(self.target.pending_mark_look());
            }
            return self.dressed(out, own, pasted);
        }
        if let Some(markup) = out.source_markup.as_deref_mut() {
            let own = pasted.source_markup.as_deref();
            markup.attrs = own.map(|m| m.attrs.clone()).unwrap_or_default();
            markup.ppr = own.and_then(|m| m.ppr.clone());
        }
        out.with_look_of(pasted)
    }

    /// The last pasted paragraph with `rest` behind it, all that the target's
    /// mark still ends. It goes on as `known` in the file.
    fn last(&self, pasted: &Paragraph, rest: &Paragraph, known: &Paragraph) -> Paragraph {
        let mut out = pasted.concat(rest);
        if let Some(own) = out.source_markup.as_deref_mut()
            && let Some(known) = known.source_markup.as_deref()
        {
            own.attrs.clone_from(&known.attrs);
            own.ppr.clone_from(&known.ppr);
        }
        /* The copy ended with the mark of a paragraph, so nothing of it comes
        into this one: an empty Arabic line stays right-to-left. */
        if pasted.text.is_empty() && pasted.inline_objects.is_empty() {
            return self.settled(out.with_look_of(self.target));
        }
        self.dressed(out, rest, pasted)
    }
}

impl DocumentTree {
    /// What stands in the place of `target` with `pasted` put in at `at`:
    /// with `whole` all of the target stays behind it. `review` marks the
    /// paragraphs the paste makes as inserted (its text is stamped already)
    /// and records what becomes of the target's look.
    pub(crate) fn pasted_into(
        &self,
        target: &Paragraph,
        at: u32,
        pasted: &[Block],
        whole: bool,
        review: Option<ReviewStamp<'_>>,
    ) -> Pasted {
        let seam = Seam {
            doc: self,
            cascade: self.style_cascade(),
            target,
            review,
        };
        if let [Block::Paragraph(only)] = pasted {
            return Pasted {
                blocks: vec![Block::Paragraph(seam.inside(at, only))],
                caret: at + only.text.len() as u32,
                cut: at,
            };
        }
        let mut middle = pasted;
        let mut blocks = Vec::with_capacity(pasted.len() + 2);
        let mut rest = target.clone();
        let (mut whole, mut cut) = (whole, at);
        let mut around = Lifted::default();
        if !whole {
            let head;
            (head, rest) = target.split_at(at);
            let mut first = None;
            if let [Block::Paragraph(p), more @ ..] = middle {
                middle = more;
                whole = head.text.is_empty();
                first = Some(p);
            }
            let halves = seam.through_a_control(at, first).map(|halves| {
                (rest, around, cut) = (halves.rest, halves.around, halves.cut);
                halves.head
            });
            blocks.push(Block::Paragraph(match (first, halves) {
                (Some(first), Some(made)) => seam.begun(made, &head, first),
                (Some(first), None) => seam.first(&head, first),
                (None, made) => made.unwrap_or(head),
            }));
        }
        let last = match middle {
            [more @ .., Block::Paragraph(last)] => {
                middle = more;
                Some(last)
            }
            _ => None,
        };
        blocks.extend(middle.iter().cloned());
        if let Some(stamp) = review {
            for made in blocks.iter_mut().filter_map(Block::as_paragraph_mut) {
                let mark = mark_change(RevisionKind::Insert, stamp.author, stamp.date);
                made.mark_revisions.insert(0, mark);
            }
        }
        /* With nothing of it in front, the target goes on behind. */
        let known = if whole { target.clone() } else { rest.clone() };
        let caret = last.map_or(0, |p| p.text.len() as u32);
        let rest = match last {
            Some(last) => seam.last(last, &rest, &known),
            None => rest,
        };
        blocks.push(Block::Paragraph(rest));
        if let [Block::Paragraph(first), .., Block::Paragraph(last)] = &mut blocks[..] {
            around.stand_around(first, last);
        }
        Pasted { blocks, caret, cut }
    }
}
