//! Where pasted text meets the paragraph it goes into (issues #1114 / #373).
//!
//! The look of a paragraph — its style, its list, where it stands, which way
//! it runs, how its mark is formatted — belongs to its mark, and a paste
//! brings no mark for the text it ends in. So text of the target that its mark
//! still ends keeps the target's look, whatever was put in front of it. A
//! paragraph that says nothing has no look worth keeping: it takes the one of
//! what comes into it.

use crate::{DocumentTree, Paragraph};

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
        deletions.sort_unstable();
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
    fn says_something(&self) -> bool {
        self.kept_chars().next().is_some()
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

    /// `self`, what stands in front of a paste of several paragraphs, with
    /// the first of them, `pasted`, behind it.
    pub(crate) fn before_paste(&self, pasted: &Paragraph) -> Paragraph {
        let joined = self.concat(pasted);
        if self.says_something() {
            joined
        } else {
            joined.with_look_of(pasted)
        }
    }

    /// The attributes and the `<w:pPr>` the file gives `source` are `self`'s.
    fn with_source_of(mut self, source: &Paragraph) -> Paragraph {
        if let Some(own) = self.source_markup.as_deref_mut()
            && let Some(of) = source.source_markup.as_deref()
        {
            own.attrs.clone_from(&of.attrs);
            own.ppr.clone_from(&of.ppr);
        }
        self
    }
}

/// The paragraph whose mark ends a paste.
#[derive(Clone, Copy)]
pub(crate) struct PasteSeam<'a> {
    /// It, as it was.
    target: &'a Paragraph,
    /// What its mark still ends.
    rest: &'a Paragraph,
    /// Whose attributes in the file it goes on with.
    source: &'a Paragraph,
}

impl<'a> PasteSeam<'a> {
    /// The paste stays inside `target`.
    pub(crate) fn whole(target: &'a Paragraph) -> Self {
        Self::rest(target, target)
    }

    /// The paste parts `target` into `head`, which goes on in the first
    /// pasted paragraph, and `rest`. Without a head all of it is the rest.
    pub(crate) fn cut(target: &'a Paragraph, head: &Paragraph, rest: &'a Paragraph) -> Self {
        PasteSeam {
            source: if head.text.is_empty() { target } else { rest },
            ..Self::rest(target, rest)
        }
    }

    /// The paste stands between `rest` and a head of its own.
    pub(crate) fn rest(target: &'a Paragraph, rest: &'a Paragraph) -> Self {
        PasteSeam {
            target,
            rest,
            source: rest,
        }
    }
}

impl DocumentTree {
    /// `piece`, the last paragraph of a paste, `pasted`, joined with what
    /// `seam` ends: it looks like that paragraph while anything of it is there
    /// to be read, else like what was pasted.
    pub(crate) fn end_of_paste(
        &self,
        piece: Paragraph,
        pasted: &Paragraph,
        seam: PasteSeam<'_>,
    ) -> Paragraph {
        let look = if seam.rest.says_something() {
            seam.target
        } else {
            pasted
        };
        let mut out = piece.with_look_of(look).with_source_of(seam.source);
        self.style_cascade()
            .recompute_recorded(&mut out, &self.style_defaults);
        out
    }
}
