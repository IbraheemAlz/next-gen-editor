//! Issue #256 — a page break inside a table cell does nothing, as on Word's
//! page: `before`, a page break, `after` stand on one line as `beforeafter`.
//!
//! The stored text keeps the break (U+000C), so it saves back as it was and
//! works again in a paragraph outside a table. What SHOWS a cell paragraph
//! reads its text through this module: the layout
//! (`StyleContext::cell_paragraph`, so the paragraph and table caches key it
//! too), the column widths and the accessibility tree.

use engine::text_input::{COLUMN_BREAK, PAGE_BREAK};

/// `text` as a cell lays it out: every page break is
/// [`layout::INERT_BREAK`], and a column break (issue #871) only ends its
/// line, each at the same byte. `None` when there is none.
pub(crate) fn laid_out(text: &str) -> Option<String> {
    let as_laid = |c: char| match c {
        PAGE_BREAK => layout::INERT_BREAK,
        COLUMN_BREAK => engine::run_content::CARRIAGE_RETURN,
        c => c,
    };
    text.contains([PAGE_BREAK, COLUMN_BREAK])
        .then(|| text.chars().map(as_laid).collect())
}

/// `text` as it reads in a cell: without its page breaks.
pub(crate) fn read(text: &str) -> std::borrow::Cow<'_, str> {
    if text.contains(PAGE_BREAK) {
        std::borrow::Cow::Owned(text.replace(PAGE_BREAK, ""))
    } else {
        std::borrow::Cow::Borrowed(text)
    }
}

/// The accessibility `nodes` of one cell, their own text read by [`read`].
pub(crate) fn read_nodes(nodes: &mut [bridge::A11yNode]) {
    for node in nodes {
        if let bridge::A11yNode::Paragraph(p) = node {
            for run in &mut p.runs {
                if let std::borrow::Cow::Owned(text) = read(&run.text) {
                    run.text = text;
                }
            }
        }
    }
}
