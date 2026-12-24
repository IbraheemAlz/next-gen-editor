//! `TC` fields (ECMA-376 §17.16.5): entries for a table of contents that are
//! marked in the text, `{ TC "Appendix A" \f C \l 2 }`. Such a field shows
//! nothing, so the model keeps it as source markup ([`MarkerRole::Content`])
//! and this module reads its code from there.

use crate::content_control::Head;
use crate::{FieldInstruction, MarkerRole, Paragraph};

/// The list an entry is in when its field names none, and the one a table of
/// contents asks for with a bare `\f`: what Word's dialog calls "C".
pub(crate) const CONTENTS_LIST: &str = "C";

/// One marked entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TcField {
    /// The byte of the paragraph it stands at.
    pub at: u32,
    pub text: String,
    /// 1-based (`\l`).
    pub level: u8,
    /// Its list (`\f`).
    pub list: String,
    /// `\n`: listed without a page number.
    pub without_page: bool,
}

impl TcField {
    fn parse(code: &str, at: u32) -> Option<Self> {
        let ins = FieldInstruction::parse(code);
        if ins.keyword != "TC" {
            return None;
        }
        let text = ins.args.first()?.trim().to_owned();
        let level = ins.switch_arg("l").and_then(|l| l.trim().parse().ok());
        (!text.is_empty()).then(|| Self {
            at,
            text,
            level: level.unwrap_or(1u8).clamp(1, 9),
            list: ins.switch_arg("f").unwrap_or(CONTENTS_LIST).to_owned(),
            without_page: ins.has_switch("n"),
        })
    }
}

/// The code of the outermost field in `xml`: a field inside it counts with
/// its result, as it does for Word.
fn code_of(xml: &[u8]) -> String {
    let h = Head::of_field(xml);
    /* One entry per open field: whether its code is being read. */
    let mut in_code: Vec<bool> = Vec::new();
    let mut out = String::new();
    for i in 0..h.nodes.len() {
        match h.name(i) {
            b"fldChar" => match h.attr(i, b"fldCharType").as_deref().map(str::trim) {
                Some("begin") => in_code.push(true),
                Some("separate") => {
                    if let Some(top) = in_code.last_mut() {
                        *top = false;
                    }
                }
                Some("end") => {
                    in_code.pop();
                }
                _ => {}
            },
            b"instrText" if in_code == [true] => out.push_str(&h.text(i)),
            b"t" if matches!(in_code.as_slice(), [true, inner @ ..]
                if !inner.is_empty() && !inner.contains(&true)) =>
            {
                out.push_str(&h.text(i));
            }
            _ => {}
        }
    }
    out
}

impl Paragraph {
    /// The entries marked in it, in order.
    pub(crate) fn tc_fields(&self) -> Vec<TcField> {
        let markers = self.source_markup.iter().flat_map(|m| &m.markers);
        let mut out: Vec<TcField> = markers
            .filter(|m| m.role == MarkerRole::Content)
            .filter(|m| m.xml.windows(9).any(|w| w == b"instrText"))
            .filter_map(|m| TcField::parse(&code_of(&m.xml), m.at))
            .collect();
        /* One that carries a result is a field like any other. */
        let shown = self.fields.iter().filter(|f| f.is_local());
        out.extend(shown.filter_map(|f| TcField::parse(&f.instruction, f.start)));
        crate::sort::by_key(&mut out, |f| f.at);
        out
    }
}
