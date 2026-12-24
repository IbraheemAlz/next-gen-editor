//! Issue #836 — the look a table's style gives the TEXT in its cells (a bold
//! white header row), both directions of a copy.
//!
//! What stands in a paragraph of a cell is written inside one `<span>` that
//! says in CSS what the table's style makes of it: every application shows
//! it, and a document without the style keeps it as direct formatting. The
//! paragraph's own style and the text's own formatting win over it, as in the
//! document (ECMA-376 §17.7.2). `data-nge-given="table"` marks it for our own
//! paste: a table that gets the same from its style there drops it again, so
//! nothing inherited turns into direct formatting.

use std::rc::Rc;

use crate::html::push_attr;
use crate::html_run::css_look;
use crate::html_tags::raw_attr;
use crate::{DocumentTree, Paragraph, SpanStyle, Table, TableCellLayer, format_painter};

const GIVEN: &str = "data-nge-given";

/// What the style of a table gives the text in one of its cells: one pointer,
/// for tables in tables hold one per level.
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
    /// `layer` in a cell of `t`; `None` when it says nothing about text.
    pub(crate) fn new(layer: Option<&TableCellLayer>, t: &Table) -> Option<Self> {
        let run = layer.map(|l| &l.run)?;
        (*run != SpanStyle::default()).then(|| {
            let layer = TableCellLayer {
                run: run.clone(),
                ..TableCellLayer::default()
            };
            let named = t.props.table_style_id.is_some();
            CellText(Rc::new(Given { layer, named }))
        })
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

/// Whether the `<span>` with the tag `body` only repeats what the style of
/// the table around it says.
pub(crate) fn is_given(body: &str) -> bool {
    raw_attr(body, GIVEN) == Some("table")
}
