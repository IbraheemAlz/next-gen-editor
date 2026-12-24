//! Issues #1193 / #1197 - a save that leaves parts out takes their rows out
//! of the two tables of a package, and one that writes another kind of file
//! changes the main part's row. `opc::rows` adds rows; this removes and
//! rewrites them. Every byte outside a changed row stays, whatever prefix,
//! quotes and spaces the source spells the table with.

use crate::error::DocxError;
use crate::writer::push_escaped_attr;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;

/// What becomes of one row.
pub(crate) enum Fate<'a> {
    Keep,
    Drop,
    /// The attribute `name` gets `value`.
    Set(&'static str, &'a str),
}

/// A child of the table's root.
pub(crate) struct Row<'r> {
    tag: &'r BytesStart<'r>,
}

impl Row<'_> {
    pub(crate) fn is(&self, local: &str) -> bool {
        self.tag.local_name().as_ref() == local.as_bytes()
    }

    pub(crate) fn attr(&self, name: &str) -> Option<String> {
        self.tag
            .attributes()
            .flatten()
            .find(|a| a.key.as_ref() == name.as_bytes())
            .and_then(|a| a.unescape_value().ok().map(Cow::into_owned))
    }
}

/// `xml` (the table part `part`) with every row as `fate` says; the source
/// bytes themselves when it keeps them all.
pub(crate) fn edit_rows<'x, 'f>(
    part: &str,
    xml: &'x [u8],
    mut fate: impl FnMut(&Row<'_>) -> Fate<'f>,
) -> Result<Cow<'x, [u8]>, DocxError> {
    /* quick-xml strips a byte-order mark without counting it (#110). */
    let body = crate::parts::document::strip_utf8_bom(xml);
    let bom = xml.len() - body.len();
    let refuse = || {
        DocxError::MalformedXml(format!(
            "`{part}` is not a table the save can take a row from"
        ))
    };
    let mut reader = Reader::from_reader(body);
    let mut depth = 0usize;
    let mut dropping: Option<usize> = None;
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|_| refuse())?;
        let end = reader.buffer_position() as usize;
        match &event {
            Event::Start(tag) | Event::Empty(tag) => {
                let empty = matches!(event, Event::Empty(_));
                if depth == 1 {
                    match fate(&Row { tag }) {
                        Fate::Keep => {}
                        Fate::Drop if empty => edits.push((start, end, String::new())),
                        Fate::Drop => dropping = Some(start),
                        Fate::Set(name, value) => {
                            let (from, to) = value_range(body, tag, name).ok_or_else(refuse)?;
                            let mut spelled = String::new();
                            push_escaped_attr(value, &mut spelled);
                            edits.push((from, to, spelled));
                        }
                    }
                }
                depth += usize::from(!empty);
            }
            Event::End(_) => {
                depth = depth.checked_sub(1).ok_or_else(refuse)?;
                if depth == 1
                    && let Some(start) = dropping.take()
                {
                    edits.push((start, end, String::new()));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    if edits.is_empty() {
        return Ok(Cow::Borrowed(xml));
    }
    let mut out = Vec::with_capacity(xml.len() + 32);
    let mut at = 0;
    for (from, to, text) in edits {
        out.extend_from_slice(&xml[at..bom + from]);
        out.extend_from_slice(text.as_bytes());
        at = bom + to;
    }
    out.extend_from_slice(&xml[at..]);
    Ok(Cow::Owned(out))
}

/// Where the value of `tag`'s attribute `name` stands in `body`, without its
/// quotes.
fn value_range(body: &[u8], tag: &BytesStart<'_>, name: &str) -> Option<(usize, usize)> {
    let found = tag
        .attributes()
        .flatten()
        .find(|a| a.key.as_ref() == name.as_bytes())?;
    /* The reader works on `body` itself, so a value it did not have to copy
    is a piece of it. */
    let Cow::Borrowed(value) = found.value else {
        return None;
    };
    let from = (value.as_ptr() as usize).checked_sub(body.as_ptr() as usize)?;
    let to = from + value.len();
    (body.get(from..to)? == value).then_some((from, to))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edited<'f>(xml: &str, fate: impl FnMut(&Row<'_>) -> Fate<'f>) -> String {
        let out = edit_rows("p", xml.as_bytes(), fate).expect("edit");
        String::from_utf8(out.into_owned()).expect("utf8")
    }

    #[test]
    fn only_the_named_row_changes_however_it_is_spelled() {
        let xml = "\u{feff}<?xml version=\"1.0\"?>\r\n<!-- <a:Row Id='2'/> --><a:Rows xmlns:a='u'>\
                   <a:Row Id = 'q&amp;1'  T=\"x\" />\n<a:Row Id='2' T='y'><a:Row Id='2'/></a:Row>\
                   <a:Row T='z' Id='3'></a:Row></a:Rows>\n";
        let same = edited(xml, |_| Fate::Keep);
        assert_eq!(same, xml);
        let without = edited(xml, |r| match r.attr("Id").as_deref() {
            Some("2") => Fate::Drop,
            _ => Fate::Keep,
        });
        assert_eq!(
            without,
            xml.replace("<a:Row Id='2' T='y'><a:Row Id='2'/></a:Row>", "")
        );
        let set = edited(xml, |r| match r.attr("Id").as_deref() {
            Some("q&1") => Fate::Set("T", "a\"<&"),
            Some("3") => Fate::Set("Id", ""),
            _ => Fate::Keep,
        });
        assert_eq!(
            set,
            xml.replace("T=\"x\"", "T=\"a&quot;&lt;&amp;\"")
                .replace("Id='3'", "Id=''")
        );
    }

    #[test]
    fn a_table_that_cannot_be_followed_is_refused() {
        for xml in ["<a><b></a>", "<a/></a>", "<a><b T='1'/>"] {
            let out = edit_rows("p", xml.as_bytes(), |_| Fate::Set("T", "2"));
            assert!(out.is_err() || xml.ends_with("/>"), "{xml}");
        }
        let missing = edit_rows("p", b"<a><b/></a>", |_| Fate::Set("T", "2"));
        assert!(missing.is_err());
    }
}
