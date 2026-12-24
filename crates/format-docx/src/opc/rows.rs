//! Issue #636 — the ONE way a save adds rows to an OPC table part: a
//! `<Relationship>` to a `.rels` part, a `<Default>` / `<Override>` to
//! `[Content_Types].xml`.
//!
//! Both parts ride the passthrough, so a new row is an INSERTION: every
//! source byte stays, the rows go right before the root's end tag. The root
//! is located with the tokenizer, never by searching for a literal
//! `</Relationships>` — a source may legally spell it self-closing
//! (`<Relationships …/>`, a part that declares nothing), prefixed
//! (`<rel:Relationships xmlns:rel="…">`) or with space in the end tag, and
//! the literal search then found nothing and the writer carried on: the
//! package named relationship ids no row declared and carried parts no row
//! reached (a new picture, link, comment or note was lost on reopen, and
//! Word reports such a file as corrupt). A self-closing root is opened up, a
//! new row takes the root's prefix, and a part with no readable root is a
//! typed error — the save is refused, never written with a dangling id.
//!
//! A row the part already has is not added again. "Has" is decided on the
//! PARSED rows, not on their bytes:
//!
//! - a relationship the content names by id ([`NewRel::named`]) is there
//!   only when its ID is — another row that happens to share the target
//!   (a missing picture's `media/image1.png`) does not declare the id the
//!   body spells;
//! - an implicit relationship (comments, notes, settings, … — found by its
//!   type) is there when a row of that type names that target.
//!
//! Issue #1117 — and the ONE way a save takes rows out ([`cut_rows`]): those
//! of a deleted note, each with the white space in front of it. Every other
//! byte stays.

use crate::error::DocxError;
use crate::opc::content_types::parse_content_types;
use crate::opc::relationships::{Relationship, TargetMode, parse_relationships};
use crate::schema::family::same_uri;
use crate::writer::push_escaped_attr;
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;
use std::borrow::Cow;
use std::collections::HashSet;

/// The archive entry name of the content-types part.
pub(crate) const CONTENT_TYPES_PART: &str = "[Content_Types].xml";

/// A relationships part that declares nothing yet — what a part whose rels
/// file does not exist starts from.
pub(crate) const EMPTY_RELS_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
     <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\n\
     </Relationships>";

/// One `<Relationship>` a save needs. `target` is the plain (unescaped)
/// value; `rel_type` is already in the package's namespace family.
#[derive(Debug, Clone)]
pub(crate) struct NewRel<'a> {
    pub id: Cow<'a, str>,
    pub rel_type: Cow<'a, str>,
    pub target: Cow<'a, str>,
    pub external: bool,
    /// The content names this relationship by its id (`r:id`, `r:embed`).
    pub named: bool,
}

/// One content-type row a save needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NewType<'a> {
    /// `<Default Extension>` (matched case-insensitively, as OPC requires).
    Default {
        extension: &'a str,
        content_type: &'a str,
    },
    /// `<Override PartName>`; `part` is the archive entry name (no `/`).
    Override {
        part: Cow<'a, str>,
        content_type: &'a str,
    },
}

/// Relationship ids no row of a scope uses: `rIdN`, counting up from above
/// the highest one in use.
#[derive(Debug, Clone, Default)]
pub(crate) struct RelIds {
    taken: HashSet<String>,
    next: u64,
}

impl RelIds {
    pub(crate) fn new(taken: impl IntoIterator<Item = String>) -> Self {
        let taken: HashSet<String> = taken.into_iter().collect();
        let highest = taken
            .iter()
            .filter_map(|id| id.strip_prefix("rId")?.parse::<u32>().ok())
            .max()
            .unwrap_or(0);
        Self {
            taken,
            next: u64::from(highest) + 1,
        }
    }

    /// `rId7`: what Word calls a relationship, never what the engine does.
    pub(crate) fn is_word_shaped(id: &str) -> bool {
        let number = id.strip_prefix("rId").unwrap_or_default();
        !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
    }

    /// A fresh id (never handed out twice).
    pub(crate) fn mint(&mut self) -> String {
        loop {
            let id = format!("rId{}", self.next);
            self.next += 1;
            if self.taken.insert(id.clone()) {
                return id;
            }
        }
    }
}

/// `xml` (the `.rels` part `part`) with every relationship of `rows` it does
/// not have yet; the source bytes themselves when it has them all.
pub(crate) fn add_relationships<'x>(
    part: &str,
    xml: &'x [u8],
    rows: &[NewRel<'_>],
) -> Result<Cow<'x, [u8]>, DocxError> {
    if rows.is_empty() {
        return Ok(Cow::Borrowed(xml));
    }
    let table = Table::locate(part, xml, b"Relationships")?;
    let mut have = parse_relationships(xml)?.items;
    let mut out = String::new();
    for row in rows {
        let mode = if row.external {
            TargetMode::External
        } else {
            TargetMode::Internal
        };
        let same = |r: &Relationship| {
            r.target == row.target && r.target_mode == mode && same_uri(&r.rel_type, &row.rel_type)
        };
        match have.iter().find(|r| r.id == row.id) {
            Some(r) if same(r) => continue,
            /* An implicit row's id is only a proposal: with the row itself
            already there under another id, nothing is missing. */
            _ if !row.named && have.iter().any(same) => continue,
            Some(_) => {
                return Err(DocxError::MalformedXml(format!(
                    "`{part}` already uses a relationship id the save needs for another target"
                )));
            }
            None => {}
        }
        table.open_row("Relationship", &mut out);
        push_attr("Id", &row.id, &mut out);
        push_attr("Type", &row.rel_type, &mut out);
        push_attr("Target", &row.target, &mut out);
        if row.external {
            push_attr("TargetMode", "External", &mut out);
        }
        out.push_str("/>\n");
        have.push(Relationship {
            id: row.id.clone().into_owned(),
            rel_type: row.rel_type.clone().into_owned(),
            target: row.target.clone().into_owned(),
            target_mode: mode,
        });
    }
    Ok(table.with_rows(xml, &out))
}

/// `xml` (`[Content_Types].xml`) with every content type of `rows` it does
/// not declare yet; the source bytes themselves when it declares them all.
pub(crate) fn add_content_types<'x>(
    xml: &'x [u8],
    rows: &[NewType<'_>],
) -> Result<Cow<'x, [u8]>, DocxError> {
    if rows.is_empty() {
        return Ok(Cow::Borrowed(xml));
    }
    let table = Table::locate(CONTENT_TYPES_PART, xml, b"Types")?;
    let have = parse_content_types(xml)?;
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        if rows[..i].contains(row) {
            continue;
        }
        match row {
            NewType::Default {
                extension,
                content_type,
            } => {
                if have
                    .defaults
                    .iter()
                    .any(|d| d.extension.eq_ignore_ascii_case(extension))
                {
                    continue;
                }
                table.open_row("Default", &mut out);
                push_attr("Extension", extension, &mut out);
                push_attr("ContentType", content_type, &mut out);
                out.push_str("/>");
            }
            NewType::Override { part, content_type } => {
                let part_name = format!("/{part}");
                if have
                    .overrides
                    .iter()
                    .any(|o| o.part_name.eq_ignore_ascii_case(&part_name))
                {
                    continue;
                }
                table.open_row("Override", &mut out);
                push_attr("PartName", &part_name, &mut out);
                push_attr("ContentType", content_type, &mut out);
                out.push_str("/>\n");
            }
        }
    }
    Ok(table.with_rows(xml, &out))
}

/// The relationships part `xml` without the rows whose id is in `gone`.
pub(crate) fn cut_relationships<'x>(
    part: &str,
    xml: &'x [u8],
    gone: &HashSet<String>,
) -> Result<Cow<'x, [u8]>, DocxError> {
    cut_rows(part, xml, &|row| {
        row.local_name().as_ref() == b"Relationship"
            && value_of(row, b"Id").is_some_and(|id| gone.contains(&id))
    })
}

/// `[Content_Types].xml` without the rows of the parts in `gone`, and without
/// the rows of the extensions in `unused` (lower case).
pub(crate) fn cut_content_types<'x>(
    xml: &'x [u8],
    gone: &HashSet<String>,
    unused: &HashSet<String>,
) -> Result<Cow<'x, [u8]>, DocxError> {
    let gone: HashSet<String> = gone.iter().map(|part| part.to_ascii_lowercase()).collect();
    cut_rows(
        CONTENT_TYPES_PART,
        xml,
        &|row| match row.local_name().as_ref() {
            b"Override" => value_of(row, b"PartName").is_some_and(|name| {
                let name = name.to_ascii_lowercase();
                gone.contains(name.strip_prefix('/').unwrap_or(&name))
            }),
            b"Default" => value_of(row, b"Extension")
                .is_some_and(|extension| unused.contains(&extension.to_ascii_lowercase())),
            _ => false,
        },
    )
}

fn value_of(row: &BytesStart<'_>, key: &[u8]) -> Option<String> {
    let mut attributes = row.attributes().flatten();
    let found = attributes.find(|a| a.key.as_ref() == key)?;
    Some(found.unescape_value().ok()?.into_owned())
}

/// `xml` without the children of its root that are `gone`.
fn cut_rows<'x>(
    part: &str,
    xml: &'x [u8],
    gone: &dyn Fn(&BytesStart<'_>) -> bool,
) -> Result<Cow<'x, [u8]>, DocxError> {
    let refuse = |_| DocxError::MalformedXml(format!("`{part}` cannot be read to its end"));
    let body = crate::parts::document::strip_utf8_bom(xml);
    let bom = xml.len() - body.len();
    let mut reader = Reader::from_reader(body);
    let mut depth = 0usize;
    let mut out: Vec<u8> = Vec::new();
    let mut kept_to = 0usize;
    /* Where the row being cut starts. */
    let mut cutting: Option<usize> = None;
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(refuse)?;
        let end = reader.buffer_position() as usize;
        let mut closed = false;
        match &event {
            Event::Start(e) => {
                if depth == 1 && gone(e) {
                    cutting = Some(start);
                }
                depth += 1;
            }
            Event::Empty(e) if depth == 1 && gone(e) => {
                cutting = Some(start);
                closed = true;
            }
            Event::End(_) => {
                depth = depth.saturating_sub(1);
                closed = depth == 1;
            }
            Event::Eof => break,
            _ => {}
        }
        if closed && let Some(from) = cutting.take() {
            let from = bom + from;
            out.extend_from_slice(xml[kept_to..from].trim_ascii_end());
            kept_to = bom + end;
        }
    }
    if kept_to == 0 {
        return Ok(Cow::Borrowed(xml));
    }
    out.extend_from_slice(&xml[kept_to..]);
    Ok(Cow::Owned(out))
}

fn push_attr(name: &str, value: &str, out: &mut String) {
    out.push(' ');
    out.push_str(name);
    out.push_str("=\"");
    push_escaped_attr(value, out);
    out.push('"');
}

/// Where a table part's rows go.
struct Table {
    /// The root's namespace prefix with its colon (`rel:`), or empty.
    prefix: String,
    root: Root,
}

enum Root {
    /// `<Root …>` … `</Root>`: the byte the end tag starts at.
    Open { end_tag: usize },
    /// `<Root …/>`: where its `/>` starts and ends, and the end tag an
    /// opened-up root needs.
    SelfClosing {
        slash: usize,
        end: usize,
        end_tag: String,
    },
}

impl Table {
    /// The root element of `xml`, which must be a `local` in whatever prefix.
    fn locate(part: &str, xml: &[u8], local: &[u8]) -> Result<Self, DocxError> {
        let refuse = || {
            DocxError::MalformedXml(format!(
                "`{part}` has no complete <{}> root element, so the save cannot add a row to it",
                String::from_utf8_lossy(local)
            ))
        };
        /* quick-xml strips a byte-order mark without counting it (#110). */
        let body = crate::parts::document::strip_utf8_bom(xml);
        let bom = xml.len() - body.len();
        let mut reader = Reader::from_reader(body);
        let mut depth = 0usize;
        let mut prefix: Option<String> = None;
        loop {
            let start = reader.buffer_position() as usize;
            let event = reader.read_event().map_err(|_| refuse())?;
            let end = reader.buffer_position() as usize;
            let self_closing = matches!(event, Event::Empty(_));
            match event {
                Event::Start(e) | Event::Empty(e) if depth == 0 => {
                    if e.local_name().as_ref() != local {
                        return Err(refuse());
                    }
                    let name = e.name();
                    let qname = std::str::from_utf8(name.as_ref())?;
                    let p = qname[..qname.len() - local.len()].to_string();
                    if self_closing {
                        let tag = &body[start..end - 2];
                        return Ok(Self {
                            prefix: p,
                            root: Root::SelfClosing {
                                slash: bom + start + tag.trim_ascii_end().len(),
                                end: bom + end,
                                end_tag: format!("</{qname}>"),
                            },
                        });
                    }
                    prefix = Some(p);
                    depth = 1;
                }
                Event::Start(_) => depth += 1,
                Event::End(_) => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Ok(Self {
                            prefix: prefix.ok_or_else(refuse)?,
                            root: Root::Open {
                                end_tag: bom + start,
                            },
                        });
                    }
                }
                Event::Eof => return Err(refuse()),
                _ => {}
            }
        }
    }

    fn open_row(&self, local: &str, out: &mut String) {
        out.push('<');
        out.push_str(&self.prefix);
        out.push_str(local);
    }

    /// `xml` with `rows` as the root's last children.
    fn with_rows<'x>(&self, xml: &'x [u8], rows: &str) -> Cow<'x, [u8]> {
        if rows.is_empty() {
            return Cow::Borrowed(xml);
        }
        let mut out = Vec::with_capacity(xml.len() + rows.len() + 32);
        match &self.root {
            Root::Open { end_tag } => {
                out.extend_from_slice(&xml[..*end_tag]);
                out.extend_from_slice(rows.as_bytes());
                out.extend_from_slice(&xml[*end_tag..]);
            }
            Root::SelfClosing {
                slash,
                end,
                end_tag,
            } => {
                out.extend_from_slice(&xml[..*slash]);
                out.push(b'>');
                out.extend_from_slice(rows.as_bytes());
                out.extend_from_slice(end_tag.as_bytes());
                out.extend_from_slice(&xml[*end..]);
            }
        }
        Cow::Owned(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rel<'a>(id: &'a str, rel_type: &'a str, target: &'a str, named: bool) -> NewRel<'a> {
        NewRel {
            id: id.into(),
            rel_type: rel_type.into(),
            target: target.into(),
            external: false,
            named,
        }
    }

    fn add(xml: &str, rows: &[NewRel<'_>]) -> String {
        String::from_utf8(
            add_relationships("p.rels", xml.as_bytes(), rows)
                .expect("add")
                .into_owned(),
        )
        .expect("utf8")
    }

    #[test]
    fn a_row_goes_before_the_roots_real_end_tag_in_its_spelling() {
        let row = [rel("rId1", "t", "a&\"b", true)];
        let r = "Relationship Id=\"rId1\" Type=\"t\" Target=\"a&amp;&quot;b\"/>\n";
        for (xml, want) in [
            (
                "<Relationships xmlns=\"u\"></Relationships>".to_string(),
                format!("<Relationships xmlns=\"u\"><{r}</Relationships>"),
            ),
            (
                "<Relationships xmlns=\"u\" />".to_string(),
                format!("<Relationships xmlns=\"u\"><{r}</Relationships>"),
            ),
            (
                "\u{feff}<?xml version=\"1.0\"?><p:Relationships xmlns:p=\"u\"/>\n<!-- x -->".into(),
                format!(
                    "\u{feff}<?xml version=\"1.0\"?><p:Relationships xmlns:p=\"u\"><p:{r}</p:Relationships>\n<!-- x -->"
                ),
            ),
            (
                "\u{feff}<p:Relationships xmlns:p=\"u\"><!--</p:Relationships>--></p:Relationships >"
                    .into(),
                format!(
                    "\u{feff}<p:Relationships xmlns:p=\"u\"><!--</p:Relationships>--><p:{r}</p:Relationships >"
                ),
            ),
        ] {
            assert_eq!(add(&xml, &row), want);
        }
    }

    #[test]
    fn a_row_the_part_has_is_not_added_twice() {
        let xml = "<R:Relationships xmlns:R='u'><R:Relationship Id='rId9' Type='t' \
                   Target='c&#46;xml'/></R:Relationships>";
        /* An implicit relationship is found by type + target. */
        let rows = [rel("rId10", "t", "c.xml", false)];
        assert!(matches!(
            add_relationships("p", xml.as_bytes(), &rows),
            Ok(Cow::Borrowed(_))
        ));
        /* A named one by its id: the same target under another id is not it. */
        assert_eq!(
            add(xml, &[rel("rId10", "t", "c.xml", true)])
                .matches("Id=")
                .count(),
            2
        );
        assert_eq!(add(xml, &[rel("rId9", "t", "c.xml", true)]), xml);
        /* Another type is another relationship. */
        assert_eq!(
            add(xml, &[rel("rId10", "u", "c.xml", false)])
                .matches("Id=")
                .count(),
            2
        );
        assert!(add_relationships("p", xml.as_bytes(), &[rel("rId9", "t", "d", true)]).is_err());
        /* Twice in one batch is once. */
        let twice = [rel("a", "t", "d", true), rel("a", "t", "d", true)];
        assert_eq!(add(xml, &twice).matches("Id=").count(), 2);
    }

    #[test]
    fn content_types_are_added_once_case_insensitively() {
        let xml = "<Types xmlns=\"x\"><Default Extension=\"PNG\" ContentType=\"image/png\"/>\
                   <Override PartName=\"/Word/Comments.xml\" ContentType=\"c\"/></Types>";
        let have = [
            NewType::Default {
                extension: "png",
                content_type: "image/png",
            },
            NewType::Override {
                part: "word/comments.xml".into(),
                content_type: "c",
            },
        ];
        assert!(matches!(
            add_content_types(xml.as_bytes(), &have),
            Ok(Cow::Borrowed(_))
        ));
        let new = [NewType::Default {
            extension: "jpeg",
            content_type: "image/jpeg",
        }];
        let new = [new[0].clone(), new[0].clone()];
        let out = add_content_types(xml.as_bytes(), &new).expect("add");
        assert_eq!(
            std::str::from_utf8(&out).expect("utf8"),
            xml.replace(
                "</Types>",
                "<Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/></Types>"
            )
        );
    }

    #[test]
    fn a_row_is_cut_with_the_white_space_in_front_of_it_and_nothing_else() {
        let gone = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<HashSet<_>>();
        let xml = "\u{feff}<?xml version=\"1.0\"?>\n<r:Relationships xmlns:r=\"u\">\n  \
                   <r:Relationship Id=\"rId1\" Target=\"a\"/>\n  \
                   <r:Relationship Id='rId2' Target='b'><!-- x --></r:Relationship>\n  \
                   <r:Relationship Id=\"rId3\" Target=\"rId1\"/>\n</r:Relationships>\n";
        let cut = |ids: &[&str]| {
            let out = cut_relationships("p.rels", xml.as_bytes(), &gone(ids)).expect("cut");
            String::from_utf8(out.into_owned()).expect("utf8")
        };
        let first = "\n  <r:Relationship Id=\"rId1\" Target=\"a\"/>";
        let second = "\n  <r:Relationship Id='rId2' Target='b'><!-- x --></r:Relationship>";
        assert_eq!(cut(&["rId1"]), xml.replace(first, ""));
        assert_eq!(cut(&["rId2"]), xml.replace(second, ""));
        assert_eq!(
            cut(&["rId2", "rId1"]),
            xml.replace(first, "").replace(second, "")
        );
        for none in [&[][..], &["rId9"], &["a"]] {
            let same = cut_relationships("p.rels", xml.as_bytes(), &gone(none));
            assert!(matches!(same, Ok(Cow::Borrowed(_))));
        }

        let xml = "<Types xmlns=\"x\"><Default Extension=\"PNG\" ContentType=\"image/png\"/>\
                   <Default Extension=\"xml\" ContentType=\"b\"/>\
                   <Override PartName=\"/word/Charts/chart1.xml\" ContentType=\"c\"/>\
                   <Override PartName=\"/word/document.xml\" ContentType=\"d\"/></Types>";
        let (parts, unused) = (gone(&["word/charts/chart1.xml"]), gone(&["png"]));
        let out = cut_content_types(xml.as_bytes(), &parts, &unused).expect("cut");
        assert_eq!(
            std::str::from_utf8(&out).expect("utf8"),
            "<Types xmlns=\"x\"><Default Extension=\"xml\" ContentType=\"b\"/>\
             <Override PartName=\"/word/document.xml\" ContentType=\"d\"/></Types>"
        );
        let broken = "<Relationships><Relationship Id=\"rId1\"/><a></b></Relationships>";
        assert!(cut_relationships("p.rels", broken.as_bytes(), &gone(&["rId1"])).is_err());
    }

    #[test]
    fn a_root_that_is_not_the_table_or_never_ends_is_refused() {
        let row = [rel("rId1", "t", "a", true)];
        for xml in [
            "",
            "<Types/>",
            "<Relationships>",
            "<Relationships><a></Relationships>",
        ] {
            assert!(
                matches!(
                    add_relationships("p.rels", xml.as_bytes(), &row),
                    Err(DocxError::MalformedXml(d)) if d.contains("p.rels")
                ),
                "{xml:?}"
            );
            assert!(matches!(
                add_relationships("p.rels", xml.as_bytes(), &[]),
                Ok(Cow::Borrowed(_))
            ));
        }
    }

    #[test]
    fn ids_count_up_from_the_highest_and_never_repeat() {
        let mut ids = RelIds::new(["rId7".into(), "ngeHf1".into(), "rId2".into()]);
        assert_eq!((ids.mint(), ids.mint()), ("rId8".into(), "rId9".into()));
        assert_eq!(RelIds::new([]).mint(), "rId1");
        let mut top = RelIds::new(["rId4294967295".into(), "rId4294967296".into()]);
        assert_eq!(top.mint(), "rId4294967297");
    }
}
