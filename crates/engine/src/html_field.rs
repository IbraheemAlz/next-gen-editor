//! Issue #1002 — fields across the HTML clipboard: a page number, a date, a
//! reference is still one where it is pasted. The result it shows is the
//! content of its element, and all that a program without fields sees.
//!
//! Word spells a field in two ways, and both are read: a declaration on the
//! `<span>` around the result (`mso-field-code: " PAGE "`), or conditional
//! comments around it (`<!--[if supportFields]>`: begin, code and separator,
//! and the end behind the result), its way for a result of several paragraphs.
//! We write the first for a field inside a paragraph, with an attribute of our
//! own beside it, and the second for a table of contents.

use crate::html::push_attr;
use crate::html_css::value_of;
use crate::html_tags::{Markup, attr, decode_entities, markup_at};
use crate::text_input::sanitize_input_text_lossy;
use crate::{Field, FieldSpan};

/// The instruction of the field whose result an element holds.
const FIELD: &str = "data-nge-field";

/// Issue #1205 — how Word declares that a field is locked.
const LOCK: &str = "mso-field-lock";

/// The longest field code a paste takes.
const MAX_CODE: usize = 2048;

/// The fields a paste may bring (ECMA-376 §17.16.5): what they show is this
/// document's, or what the user filled in. Pasted markup is untrusted, so
/// not one that reads another file, runs something or asks
/// (`INCLUDETEXT`, `DDEAUTO`, `MACROBUTTON`, `FILLIN`); a link is an `<a>`,
/// and a check box or a list of a form an object (`html_object`).
const PASTED: [&str; 55] = [
    "=",
    "ADVANCE",
    "AUTHOR",
    "AUTONUM",
    "AUTONUMLGL",
    "AUTONUMOUT",
    "BIBLIOGRAPHY",
    "CITATION",
    "COMMENTS",
    "COMPARE",
    "CREATEDATE",
    "DATE",
    "DOCPROPERTY",
    "EDITTIME",
    "EQ",
    "FILENAME",
    "FILESIZE",
    "FORMTEXT",
    "IF",
    "INDEX",
    "KEYWORDS",
    "LASTSAVEDBY",
    "LISTNUM",
    "MERGEFIELD",
    "MERGEREC",
    "MERGESEQ",
    "NOTEREF",
    "NUMCHARS",
    "NUMPAGES",
    "NUMWORDS",
    "PAGE",
    "PAGEREF",
    "PRINTDATE",
    "QUOTE",
    "REF",
    "REVNUM",
    "SAVEDATE",
    "SECTION",
    "SECTIONPAGES",
    "SEQ",
    "SET",
    "STYLEREF",
    "SUBJECT",
    "SYMBOL",
    "TA",
    "TC",
    "TEMPLATE",
    "TIME",
    "TITLE",
    "TOA",
    "TOC",
    "USERADDRESS",
    "USERINITIALS",
    "USERNAME",
    "XE",
];

/// Whether a paste may bring a field with the instruction `code`.
pub fn may_be_pasted(code: &str) -> bool {
    let word = code.split_ascii_whitespace().next().unwrap_or_default();
    let word = if word.starts_with('=') { "=" } else { word };
    code.len() <= MAX_CODE && PASTED.iter().any(|kind| kind.eq_ignore_ascii_case(word))
}

/* ---- writing ----------------------------------------------------------- */

/// The attributes of the `<span>` around the result of `field`; `None`: a
/// paste would not take it, so the result is text.
pub(crate) fn attributes(field: &Field) -> Option<String> {
    let code = field.instruction.trim();
    if !field.is_local() || !may_be_pasted(code) {
        return None;
    }
    let mut word = String::from("mso-field-code:\" ");
    for c in code.chars() {
        if matches!(c, '"' | '\\') {
            word.push('\\');
        }
        word.push(c);
    }
    word.push_str(" \"");
    word.push_str(&lock(field));
    let mut out = String::new();
    push_attr(&mut out, FIELD, code);
    push_attr(&mut out, "style", &word);
    Some(out)
}

/// What the declarations of `field` say of its lock, behind another one.
fn lock(field: &Field) -> String {
    match field.is_locked() {
        true => format!(";{LOCK}:yes"),
        false => String::new(),
    }
}

/// The comment that starts or ends a field over several paragraphs in the
/// paragraph of `field`, and where in it it stands; `None`: `field` is
/// another one.
pub(crate) fn comment(field: &Field) -> Option<(u32, String)> {
    let element = |what: &str| format!("<span style='mso-element:field-{what}'></span>");
    let (at, inside) = match field.span? {
        FieldSpan::Head => {
            let code = field.instruction.trim();
            if !may_be_pasted(code) {
                return None;
            }
            let mut text = String::new();
            /* No comment ends in it. */
            crate::html::escape_attr_into(code, &mut text);
            let text = text.replace("--", "-&#45;");
            let begin = element(&format!("begin{}", lock(field)));
            let inside = format!("{begin}{text} {}", element("separator"));
            (field.start, inside)
        }
        FieldSpan::Tail => (field.end, element("end")),
    };
    Some((at, format!("<!--[if supportFields]>{inside}<![endif]-->")))
}

/* ---- reading ----------------------------------------------------------- */

/// `value` as a field code, when a paste may bring it.
fn pasted_code(value: &str) -> Option<String> {
    let clean = sanitize_input_text_lossy(value);
    let code: String = clean
        .trim()
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .collect();
    may_be_pasted(&code).then_some(code)
}

/// The code of the field whose result the element of the tag `body` holds.
pub(crate) fn declared_code(body: &str, css: &str) -> Option<String> {
    if let Some(own) = attr(body, FIELD) {
        return pasted_code(&own);
    }
    let value = value_of(css, "mso-field-code")?;
    let quote = value.chars().next().filter(|c| matches!(c, '"' | '\''));
    let inside = match quote {
        Some(q) => value[1..].strip_suffix(q).unwrap_or(&value[1..]),
        None => value,
    };
    let mut code = String::with_capacity(inside.len());
    let mut chars = inside.chars();
    while let Some(c) = chars.next() {
        code.push(if c == '\\' {
            chars.next().unwrap_or(c)
        } else {
            c
        });
    }
    pasted_code(&code)
}

/// Whether the declarations `css` lock their field.
pub(crate) fn declared_lock(css: &str) -> bool {
    value_of(css, LOCK).is_some_and(|v| v.eq_ignore_ascii_case("yes"))
}

/// A piece of what stands in Word's `<!--[if supportFields]>`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FieldPart {
    Begin { locked: bool },
    Code(String),
    Separator,
    End,
}

/// The parts of a field in the conditional comment `body`; `None`: it is
/// another comment.
pub(crate) fn field_parts(body: &str) -> Option<Vec<FieldPart>> {
    let condition = body.trim_start().strip_prefix("[if")?;
    let (condition, content) = condition.split_once("]>")?;
    if !condition.trim().eq_ignore_ascii_case("supportFields") {
        return None;
    }
    let content = &content[..content.rfind("<![endif]").unwrap_or(content.len())];
    let mut parts = Vec::new();
    let mut from = 0;
    let push_text = |raw: &str, parts: &mut Vec<FieldPart>| {
        if !raw.is_empty() {
            parts.push(FieldPart::Code(decode_entities(raw).into_owned()));
        }
    };
    while let Some(lt) = content[from..].find('<').map(|rel| from + rel) {
        push_text(&content[from..lt], &mut parts);
        from = match markup_at(content, lt) {
            Some(Markup::Tag(tag)) => {
                let css = attr(tag.body, "style").unwrap_or_default();
                let part = match value_of(&css, "mso-element").filter(|_| !tag.end) {
                    Some("field-begin") => Some(FieldPart::Begin {
                        locked: declared_lock(&css),
                    }),
                    Some("field-separator") => Some(FieldPart::Separator),
                    Some("field-end") => Some(FieldPart::End),
                    _ => None,
                };
                parts.extend(part);
                tag.after
            }
            Some(Markup::Comment(_, after) | Markup::Declaration(after)) => after,
            Some(Markup::Cut) => return Some(parts),
            None => lt + 1,
        };
    }
    push_text(&content[from..], &mut parts);
    Some(parts)
}

/// A field Word's comments have begun.
#[derive(Debug, Default)]
pub(crate) struct OpenField {
    code: String,
    /// Where its result begins: the paragraph, by its number, and the place
    /// in its text.
    pub(crate) result: Option<(u32, usize)>,
    /// The block that paragraph has become, when the result goes on behind it.
    pub(crate) head: Option<usize>,
    /// There is a field in its code.
    pub(crate) nested: bool,
    pub(crate) locked: bool,
}

impl OpenField {
    pub(crate) fn begun(locked: bool) -> Self {
        OpenField {
            locked,
            ..OpenField::default()
        }
    }

    pub(crate) fn push_code(&mut self, text: &str) {
        if self.code.len() <= MAX_CODE {
            self.code.push_str(text);
        }
    }

    /// Its instruction, when a paste may bring it.
    pub(crate) fn code(&self) -> Option<String> {
        pasted_code(&self.code).filter(|_| !self.nested)
    }
}
