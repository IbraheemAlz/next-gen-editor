//! Issue #858 — a formula across the HTML clipboard and in an HTML export:
//! `<span role="math">` around its linear text ([`MathFormula::linear_text`]),
//! which any application can read.
//!
//! Our own clipboard adds the formula itself, as the OMML bytes the object
//! holds ([`PAYLOAD`], base64: a browser that sanitizes the clipboard writes
//! `<` and `>` back into an attribute unescaped), so a paste — into this
//! document or another one — brings the formula and not its text. Reading
//! OMML is `format-docx`'s business: the paste hands its reader in
//! ([`FormulaReader`], [`crate::html::HtmlTarget::with_formula_reader`]);
//! without one, or for a payload it refuses, the text stands.

use crate::InlineObject;
use crate::html::{escape_text_into, push_attr};
use crate::math::MathFormula;

/// Reads ONE `<m:oMath>` / `<m:oMathPara>` element into the object that
/// holds it; `None` for anything else.
pub type FormulaReader = fn(&str) -> Option<InlineObject>;

pub(crate) const PAYLOAD: &str = "data-nge-omml";

/// The most OMML a copy carries per formula (as the pictures' budget: a
/// clipboard is no place for megabytes); past it the text travels alone.
const MAX_PAYLOAD_BYTES: usize = 1 << 20;

/// `<span role="math">`: the formula's linear text, a line per line.
/// `source`: its OMML, for our own clipboard.
pub fn formula_html(formula: &MathFormula, source: Option<&[u8]>, out: &mut String) {
    out.push_str("<span role=\"math\"");
    if let Some(xml) = source.filter(|xml| xml.len() <= MAX_PAYLOAD_BYTES) {
        push_attr(out, PAYLOAD, &crate::base64::encode(xml));
    }
    out.push('>');
    for (i, line) in formula.linear_text().split('\n').enumerate() {
        if i > 0 {
            out.push_str("<br/>");
        }
        escape_text_into(line, out);
    }
    out.push_str("</span>");
}

/// The formula a pasted `<span>` carries, when `value` — its [`PAYLOAD`]
/// attribute — is one.
pub(crate) fn pasted_formula(value: &str, reader: FormulaReader) -> Option<InlineObject> {
    if value.len() > MAX_PAYLOAD_BYTES * 2 {
        return None;
    }
    let bytes = crate::base64::decode(value)?;
    reader(std::str::from_utf8(&bytes).ok()?)
}
