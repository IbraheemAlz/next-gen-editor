//! Issue #217 — what a command sets is the paragraph's own only where its
//! style does not give it.
//!
//! A paragraph says what differs from its style, so that an edited style still
//! reaches it. A value set to what the style has is the style's again, as an
//! edge of a border is (`direct_borders`): an indent stepped out and back, or
//! the sides of an indent the ruler sends along unchanged, leave nothing
//! behind.

use crate::{BlockPath, DocumentTree, Indent, ParaProperties, Paragraph, mutate_format_in_top};

impl DocumentTree {
    /// Run `f` (the index in `paths`, the paragraph) on the paragraphs at
    /// `paths` and keep what it CHANGED ([`mutate_format_in_top`]); a value it
    /// set to the style's is left to the style. `None` when no paragraph
    /// changed: the command answers without an undo step.
    pub(crate) fn try_format_paragraphs(
        &self,
        paths: &[BlockPath],
        mut f: impl FnMut(usize, &mut Paragraph),
    ) -> Option<Self> {
        let mut blocks = self.blocks.clone();
        mutate_format_in_top(&mut blocks, paths, |i, para| {
            let said = para.direct_overrides.clone();
            f(i, para);
            if para.direct_overrides != said {
                self.leave_to_style(&paths[i], para, &said);
            }
        })
        .then(|| self.with_blocks(blocks))
    }

    /// Take out of `para`'s own properties what a command set (`said` is what
    /// it said itself before) and what is under it gives anyway: its style, in
    /// a cell over the table's. Nothing it shows changes. A direction is always
    /// said; tab stops, borders and "no colour" have the rule in their own
    /// setters.
    fn leave_to_style(&self, path: &BlockPath, para: &mut Paragraph, said: &ParaProperties) {
        let cascade = self.style_cascade();
        let under = |cascade: crate::StyleCascade<'_>| {
            cascade.para(&self.style_defaults, para.style_id.as_deref())
        };
        let layer = self.table_layer_at(path);
        let shown = under(cascade.in_table_cell(layer.as_ref()));
        /* `props` holds the cascade without the table's layer. */
        let plain = match &layer {
            Some(_) => under(cascade),
            None => shown.clone(),
        };
        let indent = para.indent_beneath(shown.indent);
        let (own, props) = (&mut para.direct_overrides, &mut para.props);
        macro_rules! leave {
            ($($field:ident),+) => {$(
                if own.$field != said.$field && own.$field == shown.$field {
                    own.$field = None;
                    props.$field = plain.$field;
                }
            )+};
        }
        leave!(alignment, line_height);
        if own.shading_pattern.is_none() && shown.shading_pattern.is_none() {
            leave!(shading);
        }
        if own.indent != said.indent {
            own.indent = own.indent.left_to(&indent, &said.indent);
            props.indent = own.indent.over(plain.indent);
        }
        macro_rules! leave_gap {
            ($twips:ident, $zero:ident) => {
                let gap = |p: &ParaProperties| (p.spacing.$twips, p.spacing_zero.$zero);
                if gap(own) != gap(said)
                    && own.spacing.$twips == shown.spacing.$twips
                    && own.auto_spacing.$zero.is_none()
                {
                    (own.spacing.$twips, own.spacing_zero.$zero) = (0, false);
                    (props.spacing.$twips, props.spacing_zero.$zero) = gap(&plain);
                }
            };
        }
        leave_gap!(before_twips, before);
        leave_gap!(after_twips, after);
    }
}

impl Indent {
    /// `self` without the parts that are not what was `said` before and only
    /// repeat what shows `beneath`.
    fn left_to(self, beneath: &Indent, said: &Indent) -> Indent {
        let mut out = self;
        let start = |i: &Indent| (i.start_twips, i.zero.start);
        if start(&self) != start(said) && self.start_twips == beneath.start_twips {
            (out.start_twips, out.zero.start) = (0, false);
        }
        let end = |i: &Indent| (i.end_twips, i.zero.end);
        if end(&self) != end(said) && self.end_twips == beneath.end_twips {
            (out.end_twips, out.zero.end) = (0, false);
        }
        let first = |i: &Indent| (i.first_line_twips, i.hanging_twips);
        if (first(&self), self.zero.first_line) != (first(said), said.zero.first_line)
            && first(&self) == first(beneath)
        {
            (out.first_line_twips, out.hanging_twips) = (0, 0);
            out.zero.first_line = false;
        }
        out
    }
}
