//! Form fields (issue #1083, [MS-DOC] 2.9.78 `FFData`): a box to tick, a list
//! to choose from, a place to type in. What such a field is stands in the Data
//! stream, named by a character of its instruction. It becomes the
//! `<w:ffData>` a `.docx` has for it, and with that what the `.docx` reader
//! makes of a form field: a box and a list are objects of the text, a place to
//! type in is a field around its text.

use engine::form_field::FormField;
use engine::html::escape_attr_into;
use engine::text_input::{REPLACEMENT, is_xml_char};
use engine::{FieldInstruction, FieldSource, MAX_FONT_SIZE_PT, MIN_FONT_SIZE_PT};

use crate::le::{u16_at, u32_at};

/// A form field: what it is, spelled as `<w:ffData>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Form {
    data: String,
    /// A place to type in, whose text stands in the document.
    is_text: bool,
}

/// The kinds of `iType` (2.9.79 `FFDataBits`) by the field's keyword.
const KINDS: [&str; 3] = ["FORMTEXT", "FORMCHECKBOX", "FORMDROPDOWN"];
/// The state of a field nobody has changed: what it is at first.
const UNTOUCHED: u16 = 25;

/// Which kind of form field the instruction `code` makes. That of one is
/// short, and any character of an instruction may ask.
fn kind(code: &str) -> Option<u16> {
    if code.len() > 256 {
        return None;
    }
    let keyword = FieldInstruction::parse(code).keyword;
    KINDS.iter().position(|k| *k == keyword).map(|i| i as u16)
}

/// `true` for a field that is nothing without its data: a box or a list.
pub(crate) fn needs_data(code: &str) -> bool {
    kind(code).is_some_and(|k| k > 0)
}

/// The bytes at `at` of the Data stream that belong to a form field with the
/// instruction `code` (2.9.158 `NilPICFAndBinData`: their length, the length of
/// the header, the header).
pub(crate) fn bytes<'a>(data: &'a [u8], at: u32, code: &str) -> Option<&'a [u8]> {
    kind(code)?;
    let whole = data.get(at as usize..)?;
    let whole = whole.get(..u32_at(whole, 0)? as usize)?;
    whole.get(usize::from(u16_at(whole, 4)?)..)
}

struct Rest<'a>(&'a [u8]);

impl Rest<'_> {
    fn word(&mut self) -> Option<u16> {
        let v = u16_at(self.0, 0)?;
        self.0 = &self.0[2..];
        Some(v)
    }

    /// As many characters as the word in front of them says, in one line and
    /// without those no XML can hold.
    fn counted(&mut self) -> Option<String> {
        let (text, rest) = {
            let len = 2 * usize::from(self.word()?);
            (self.0.get(..len)?, &self.0[len..])
        };
        let units = text
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]));
        self.0 = rest;
        let clean = |c: char| match c {
            c if c < ' ' => ' ',
            c if is_xml_char(c) => c,
            _ => REPLACEMENT,
        };
        let chars = char::decode_utf16(units).map(|c| clean(c.unwrap_or(REPLACEMENT)));
        Some(chars.collect())
    }

    /// An `Xstz` (2.9.355): the same with a zero behind it.
    fn text(&mut self) -> Option<String> {
        let text = self.counted()?;
        self.word()?;
        Some(text)
    }
}

/// `<w:name w:val="value"/>` into `out`.
fn element(out: &mut String, name: &str, value: &str) {
    out.push_str(&format!("<w:{name} w:val=\""));
    escape_attr_into(value, out);
    out.push_str("\"/>");
}

impl Form {
    /// The form field with the instruction `code` and the data `bytes`; `None`
    /// when they do not belong together or the data is cut off.
    pub(crate) fn read(bytes: &[u8], code: &str) -> Option<Form> {
        if u32_at(bytes, 0)? != u32::MAX {
            return None;
        }
        let mut rest = Rest(bytes.get(4..)?);
        let bits = rest.word()?;
        let kind = kind(code).filter(|k| *k == bits & 3)?;
        let bit = |n: u32| bits >> n & 1 != 0;
        let state = Some(bits >> 2 & 0x1F).filter(|s| *s != UNTOUCHED);
        let (longest, half_points) = (rest.word()?, rest.word()?);
        let mut data = String::from("<w:ffData>");
        let named = |out: &mut String, name: &str, value: &str| {
            if !value.is_empty() {
                element(out, name, value);
            }
        };
        named(&mut data, "name", &rest.text()?);
        /* The text it has at first, or the state. */
        let (usual, first) = match kind {
            0 => (rest.text()?, 0),
            _ => (String::new(), rest.word()?),
        };
        let format = rest.text()?;
        data.push_str(match bit(9) {
            true => "<w:enabled w:val=\"0\"/>",
            false => "<w:enabled/>",
        });
        data.push_str(match bit(14) {
            true => "<w:calcOnExit/>",
            false => "<w:calcOnExit w:val=\"0\"/>",
        });
        /* The key F1 and the status line; whose words they are: the field's,
        or an AutoText entry's of that name. */
        for (name, own) in [("helpText", bit(7)), ("statusText", bit(8))] {
            let text = rest.text()?;
            if !text.is_empty() {
                let whose = if own { "text" } else { "autoText" };
                data.push_str(&format!("<w:{name} w:type=\"{whose}\" w:val=\""));
                escape_attr_into(&text, &mut data);
                data.push_str("\"/>");
            }
        }
        /* The macros it runs are not in the document that comes out. */
        let (_, _) = (rest.text()?, rest.text()?);
        match kind {
            0 => {
                data.push_str("<w:textInput>");
                let types = ["number", "date", "currentDate", "currentTime", "calculated"];
                let kind = usize::from(bits >> 11 & 7);
                if let Some(kind) = kind.checked_sub(1).and_then(|i| types.get(i)) {
                    element(&mut data, "type", kind);
                }
                named(&mut data, "default", &usual);
                if longest > 0 {
                    element(&mut data, "maxLength", &longest.to_string());
                }
                named(&mut data, "format", &format);
                data.push_str("</w:textInput>");
            }
            1 => {
                data.push_str("<w:checkBox>");
                match bit(10) && half_points > 0 {
                    true => {
                        let bounds = [MIN_FONT_SIZE_PT, MAX_FONT_SIZE_PT].map(|p| p as u16 * 2);
                        let size = half_points.clamp(bounds[0], bounds[1]);
                        element(&mut data, "size", &size.to_string());
                    }
                    false => data.push_str("<w:sizeAuto/>"),
                }
                element(&mut data, "default", if first == 1 { "1" } else { "0" });
                if let Some(state) = state {
                    element(&mut data, "checked", if state == 1 { "1" } else { "0" });
                }
                data.push_str("</w:checkBox>");
            }
            _ => {
                data.push_str("<w:ddList>");
                if let Some(state) = state {
                    element(&mut data, "result", &state.to_string());
                }
                element(&mut data, "default", &first.to_string());
                /* An `STTB` (2.2.4): marked as one of wide characters, the
                count, nothing beside the strings. */
                if rest.word()? != u16::MAX {
                    return None;
                }
                let (count, _) = (rest.word()?, rest.word()?);
                for entry in (0..count).map_while(|_| rest.counted()) {
                    element(&mut data, "listEntry", &entry);
                }
                data.push_str("</w:ddList>");
            }
        }
        data.push_str("</w:ffData>");
        Some(Form {
            data,
            is_text: kind == 0,
        })
    }

    /// How long it is as `<w:ffData>`: an entry of a list takes two bytes in
    /// the file at least, and more here.
    pub(crate) fn len(&self) -> usize {
        self.data.len()
    }

    /// `true` for a place to type in.
    pub(crate) fn is_text(&self) -> bool {
        self.is_text
    }

    /// The runs in front of the text of the field with the instruction `code`,
    /// and the one behind it.
    pub(crate) fn source(&self, code: &str, locked: bool) -> FieldSource {
        let lock = if locked { " w:fldLock=\"1\"" } else { "" };
        let mut open = format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"{lock}>{}</w:fldChar></w:r>\
             <w:r><w:instrText xml:space=\"preserve\"> ",
            self.data
        );
        escape_attr_into(code, &mut open);
        open.push_str(" </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>");
        FieldSource {
            instruction: code.to_owned(),
            open: open.into_bytes(),
            close: b"<w:r><w:fldChar w:fldCharType=\"end\"/></w:r>".to_vec(),
            locked,
            by_hand: false,
        }
    }

    /// The box or the list with the instruction `code`, and its runs.
    pub(crate) fn object(&self, code: &str, locked: bool) -> Option<(FormField, Vec<u8>)> {
        let FieldSource {
            mut open, close, ..
        } = self.source(code, locked);
        open.extend(close);
        Some((FormField::parse(&open)?, open))
    }
}

/// The runs `xml` of a form field with the formatting `rpr`, which each of them
/// says for itself.
pub(crate) fn formatted(xml: &[u8], rpr: &str) -> Vec<u8> {
    let runs = String::from_utf8_lossy(xml);
    runs.replace("<w:r>", &format!("<w:r>{rpr}")).into_bytes()
}
