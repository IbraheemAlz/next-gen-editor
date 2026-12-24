//! The look a style gives the TEXT it does not belong to by itself, both
//! directions of a copy: a table's style (issue #836: a bold white header
//! row) and a paragraph's (issue #1085: a grey quotation).
//!
//! What stands in the paragraph is written inside one `<span>` per style that
//! says in CSS what the style makes of it: every application shows it, and a
//! document without the style keeps it as direct formatting. The text's own
//! formatting wins over the paragraph's style, and that over the table's, as
//! in the document (ECMA-376 §17.7.2). `data-nge-given="table"` / `"style"`
//! marks it for our own paste: what gets the same from its style there drops
//! it again, so nothing inherited turns into direct formatting.

use std::rc::Rc;

use crate::html::push_attr;
use crate::html_run::css_look;
use crate::html_tags::raw_attr;
use crate::{DocumentTree, Paragraph, SpanStyle, Table, TableCellLayer, format_painter};

const GIVEN: &str = "data-nge-given";

/// What the style of a table gives one of its cells: one pointer, for tables
/// in tables hold one per level.
#[derive(Clone, Debug)]
pub struct CellText(Rc<Given>);

#[derive(Debug)]
struct Given {
    layer: TableCellLayer,
    /// The table names the style, so a document that knows it gives the same.
    /// Another document's DEFAULT table style is another style.
    named: bool,
}

impl CellText {
    /// `layer` in a cell of `t`; `None` when it says nothing.
    pub(crate) fn new(layer: Option<&TableCellLayer>, t: &Table) -> Option<Self> {
        layer.filter(|l| !l.is_empty()).map(|layer| {
            CellText(Rc::new(Given {
                layer: layer.clone(),
                named: t.props.table_style_id.is_some(),
            }))
        })
    }

    pub(crate) fn layer(&self) -> &TableCellLayer {
        &self.0.layer
    }

    /// What it changes in the look of the text of `p`, a paragraph of `doc`.
    fn adds(&self, p: &Paragraph, doc: &DocumentTree) -> SpanStyle {
        let (defaults, style) = (&doc.style_run_defaults, p.style_id.as_deref());
        let cascade = doc.style_cascade();
        let shown = cascade.in_table_cell(Some(&self.0.layer));
        format_painter::beyond(shown.run(defaults, style), &cascade.run(defaults, style))
    }
}

/// Write `inside`, what stands in `p`, a paragraph of `doc` in a cell whose
/// table gives its text `given`. `ours`: our own paste may read it.
pub fn push_in_cell(
    given: Option<&CellText>,
    p: &Paragraph,
    doc: Option<&DocumentTree>,
    ours: bool,
    out: &mut String,
    inside: impl FnOnce(&mut String),
) {
    let css = given
        .zip(doc)
        .map(|(given, doc)| css_look(&given.adds(p, doc), &p.text, doc.theme.as_deref()))
        .unwrap_or_default();
    if css.is_empty() {
        return inside(out);
    }
    out.push_str("<span");
    if ours && given.is_some_and(|g| g.0.named) {
        push_attr(out, GIVEN, "table");
    }
    push_attr(out, "style", &css);
    out.push('>');
    inside(out);
    out.push_str("</span>");
}

/// Issue #1085 — [`push_in_cell`] for what the paragraph's own style gives its
/// text and a paragraph of the default style has not. `heading`: it stands in
/// an element every program shows in bold.
pub(crate) fn push_in_style(
    cell: Option<&CellText>,
    p: &Paragraph,
    doc: Option<&DocumentTree>,
    heading: bool,
    out: &mut String,
    inside: impl FnOnce(&mut String),
) {
    let css = doc.map(|doc| {
        let cascade = doc.style_cascade();
        let plain = cascade.run(&doc.style_run_defaults, None);
        let shown = cascade
            .in_table_cell(cell.map(CellText::layer))
            .run(&doc.style_run_defaults, p.style_id.as_deref());
        let bold = shown.bold == Some(true);
        let mut css = String::new();
        if p.style_id.is_some() && p.style_id.as_deref() != cascade.default_style().map(|s| &*s.id)
        {
            let look = format_painter::beyond(shown, &plain);
            css = css_look(&look, &p.text, doc.theme.as_deref());
        }
        if heading && !bold && !css.contains("font-weight") {
            css.push_str("font-weight:normal;");
        }
        css
    });
    let Some(css) = css.filter(|css| !css.is_empty()) else {
        return inside(out);
    };
    out.push_str("<span");
    push_attr(out, GIVEN, "style");
    push_attr(out, "style", &css);
    out.push('>');
    inside(out);
    out.push_str("</span>");
}

/// The style whose look the `<span>` with the tag `body` repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GivenBy {
    /// Of the table around it.
    Table,
    /// Of the paragraph it is in.
    Style,
}

pub(crate) fn given_by(body: &str) -> Option<GivenBy> {
    match raw_attr(body, GIVEN)? {
        "table" => Some(GivenBy::Table),
        "style" => Some(GivenBy::Style),
        _ => None,
    }
}
