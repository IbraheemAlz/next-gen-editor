//! Issue #273 — a content control and the wrappers around it or in it keep
//! their order when the paragraph is written anew, and nest whatever an edit
//! left there.

use super::tests::{build_docx_with_styles, document_xml_of};
use super::{LinkIds, WriteNote, emit_styled_runs_with_objects, write_docx_with_notes};
use crate::opc::archive::{DocxArchive, read_docx};
use engine::{
    Block, BlockPath, DocumentTree, Field, Hyperlink, LogicalPos, MarkerRole, Paragraph, Revision,
    RevisionKind, SourceMarker, SourceMarkup,
};

const STYLES_XML: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"/>"#;

const CLOSE: &str = "</w:sdtContent></w:sdt>";

fn sdt(id: u32) -> String {
    format!(r#"<w:sdt><w:sdtPr><w:id w:val="{id}"/></w:sdtPr><w:sdtContent>"#)
}

fn run(text: &str) -> String {
    format!(r#"<w:r><w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

fn char_run(kind: &str) -> String {
    format!(r#"<w:r><w:fldChar w:fldCharType="{kind}"/></w:r>"#)
}

/// A paragraph spelled with letters: `[` `]` a control, `(` `)` a link, `{` `}`
/// inserted text, `<` `>` a simple field, `«` `»` a field of runs, `|` a
/// bookmark's start, `!` its end; every other letter is a run.
fn paragraph(line: &str) -> String {
    let (mut out, mut id) = (String::new(), 10);
    for ch in line.chars() {
        id += 1;
        out.push_str(&match ch {
            '[' => sdt(id),
            ']' => CLOSE.to_owned(),
            '(' => r##"<w:hyperlink w:anchor="there">"##.to_owned(),
            ')' => "</w:hyperlink>".to_owned(),
            '{' => format!(r#"<w:ins w:id="{id}" w:author="A" w:date="2026-01-01T00:00:00Z">"#),
            '}' => "</w:ins>".to_owned(),
            '<' => r#"<w:fldSimple w:instr=" TITLE ">"#.to_owned(),
            '>' => "</w:fldSimple>".to_owned(),
            '«' => format!(
                r#"{}<w:r><w:instrText xml:space="preserve"> TITLE </w:instrText></w:r>{}"#,
                char_run("begin"),
                char_run("separate")
            ),
            '»' => char_run("end"),
            '|' => r#"<w:bookmarkStart w:id="1" w:name="b"/>"#.to_owned(),
            '!' => r#"<w:bookmarkEnd w:id="1"/>"#.to_owned(),
            _ => run(&ch.to_string()),
        });
    }
    format!("<w:p>{out}</w:p>")
}

fn open(body: &str) -> (String, DocxArchive) {
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let archive = read_docx(&build_docx_with_styles(STYLES_XML, &xml)).expect("read");
    (xml, archive)
}

fn at(offset: usize) -> LogicalPos {
    LogicalPos::new(BlockPath::top(0), offset as u32)
}

/// The saved part and what the save had to say.
fn saved(archive: &DocxArchive, doc: &DocumentTree) -> (String, Vec<WriteNote>) {
    let (bytes, notes) = write_docx_with_notes(archive, doc).expect("write");
    crate::check_document_xml_well_formed(&bytes).expect("well-formed");
    (document_xml_of(&bytes), notes)
}

/// Typed at the end of the line, a letter changes nothing in front of it.
#[test]
fn an_edit_beside_it_keeps_the_order_of_the_source() {
    for line in [
        /* The same words. */
        "([ab])z",
        "[(ab)]z",
        "{[ab]}z",
        "[{ab}]z",
        "<[ab]>z",
        "[<ab>]z",
        "«[ab]»z",
        "[«ab»]z",
        "([{ab}])z",
        "[({ab})]z",
        "({[ab]})z",
        "[([ab])]z",
        "([[ab]])z",
        "[[(ab)]]z",
        /* One end shared. */
        "([ab]c)z",
        "(a[bc])z",
        "[(ab)c]z",
        "[a(bc)]z",
        "{[ab]c}z",
        "{a[bc]}z",
        "([a][b])z",
        "([a]b[c])z",
        "([a[b]])z",
        "a(b)[(c)d](e)z",
        "{[a]}{[b]}z",
        "«[a]b»z",
        "«a[b]»z",
        /* Nothing in it. */
        "(ab[])z",
        "([]ab)z",
        "(a)[](b)z",
        "(a)([]b)z",
        "[(ab)[]]z",
        "a[[]]z",
        /* A bookmark on this side and on that. */
        "([|ab!])z",
        "(|[ab]!)z",
        "|([ab])!z",
        "(a[|!])z",
    ] {
        let (xml, archive) = open(&paragraph(line));
        let doc = &archive.document;
        assert_eq!(saved(&archive, doc).0, xml, "{line}: nothing edited");
        let len = doc.paragraph_text(0).expect("a paragraph").len();
        let (out, notes) = saved(&archive, &doc.insert_text(at(len), "!"));
        assert_eq!(out, xml.replacen(">z<", ">z!<", 1), "{line}");
        assert_eq!(notes, [], "{line}");
    }
}

/// Issue #1095: a sorted row is a tracked copy, its simple fields with it. A
/// change holds runs and no `<w:fldSimple>` (ECMA-376 Part 1 §17.13.5.18); the
/// element may hold a change.
#[test]
fn a_simple_field_in_inserted_text_is_written_as_runs() {
    for (line, simple) in [
        ("{a<b>c}z", 0),
        ("{<ab>}z", 0),
        ("{<ab>c}z", 0),
        ("<a{b}c>z", 1),
        ("{a}<b>z", 1),
    ] {
        let (_, archive) = open(&paragraph(line));
        let doc = &archive.document;
        let len = doc.paragraph_text(0).expect("a paragraph").len();
        let (out, _) = saved(&archive, &doc.insert_text(at(len), "!"));
        assert_eq!(
            out.matches("<w:fldSimple ").count(),
            simple,
            "{line}: {out}"
        );
        let begins = out.matches(r#"w:fldCharType="begin""#).count();
        assert_eq!(begins, 1 - simple, "{line}: {out}");
        assert!(out.contains("TITLE"), "{line}: {out}");
    }
}

/// The line in the letters [`paragraph`] reads, a deletion as `-…-`.
fn read_back(xml: &str) -> String {
    let body = &xml[xml.find("<w:body>").expect("a body")..];
    let mut out = String::new();
    let mut rest = body;
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let end = rest.find('>').expect("a tag");
        match &rest[..end.min(rest.len())] {
            "<w:sdtContent" => out.push('['),
            "</w:sdtContent" => out.push(']'),
            t if t.starts_with("<w:hyperlink") => out.push('('),
            "</w:hyperlink" => out.push(')'),
            t if t.starts_with("<w:ins ") => out.push('{'),
            "</w:ins" => out.push('}'),
            t if t.starts_with("<w:del ") => out.push('-'),
            "</w:del" => out.push('-'),
            _ => {}
        }
        rest = &rest[end + 1..];
    }
    out
}

/// What an edit does to the wrappers beside a control does not move its ends.
#[test]
fn a_control_nests_with_the_wrappers_an_edit_leaves() {
    let after = |line: &str, edit: &dyn Fn(&DocumentTree) -> DocumentTree| {
        let (_, archive) = open(&paragraph(line));
        let (out, notes) = saved(&archive, &edit(&archive.document));
        assert_eq!(notes, [], "{line}: {out}");
        read_back(&out)
    };
    let (author, date) = (|| "B".to_owned(), || "2026-01-02T00:00:00Z".to_owned());
    /* Text another reviewer types at the end of a control in inserted text. */
    let typed = after("{[ab]}z", &|d| {
        d.tracked_insert_text(at(2), "c", author(), date())
    });
    assert_eq!(typed, "[{ab}{c}]z");
    /* The insertion accepted, the control has nothing around it any more. */
    let accepted = after("{[ab]}z", &|d| d.resolve_all_revisions(true));
    assert_eq!(accepted, "[ab]z");
    /* A deletion that reaches over an end of the control is cut there. */
    let delete = |from, to| {
        move |d: &DocumentTree| d.tracked_delete_range(at(from), at(to), author(), date())
    };
    assert_eq!(after("([ab]c)z", &delete(0, 2)), "([-ab-]c)z");
    assert_eq!(after("([ab]c)z", &delete(1, 3)), "([a-b-]-c-)z");
    assert_eq!(after("a[bc]d", &delete(0, 2)), "-a-[-b-c]d");
    assert_eq!(after("a[bc]d[ef]g", &delete(2, 5)), "a[b-c-]-d-[-e-f]g");
    assert_eq!(after("a[bc]d", &delete(0, 4)), "-a[bc]d-");
}

/// Only what no order can nest is written wider than it was.
#[test]
fn a_control_that_ends_in_a_link_is_widened() {
    let (_, archive) = open(&paragraph("[abcd]efz"));
    let mut doc = archive.document.clone();
    let Some(Block::Paragraph(mut p)) = doc.blocks.get(0).cloned() else {
        panic!("a paragraph");
    };
    p.hyperlinks = vec![Hyperlink {
        start: 2,
        end: 6,
        target: "#there".into(),
        attrs: Vec::new(),
        in_drawing: false,
    }];
    (p.dirty, p.source_xml) = (true, None);
    doc.blocks.set(0, Block::Paragraph(p));
    let (out, notes) = saved(&archive, &doc);
    assert_eq!(read_back(&out), "[ab(cdef)]z");
    assert!(
        matches!(notes[..], [WriteNote::InlineWrapperWidened { .. }]),
        "{notes:?}"
    );
}

struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: u32) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32 % sides
    }

    /// Up to `n` ranges in `[from, to)`, one inside the other or apart.
    fn nested(&mut self, from: u32, to: u32, n: u32, out: &mut Vec<(u32, u32)>) {
        if n == 0 {
            return;
        }
        let (a, b) = (self.roll(to - from + 1), self.roll(to - from + 1));
        let (a, b) = (from + a.min(b), from + a.max(b));
        out.push((a, b));
        let parts = [(a, b), (b, to)];
        let (from, to) = parts[self.roll(2) as usize];
        self.nested(from, to, n - 1, out);
    }
}

/// Whatever stands beside a control, the XML is well-formed, and a control no
/// wrapper crosses holds the text it held.
#[test]
fn any_mix_of_wrappers_and_controls_is_well_formed() {
    const LEN: u32 = 6;
    let mut dice = Dice(0x2026_1224);
    let (mut exact, mut crossed) = (0, 0);
    for round in 0..6000 {
        let ranges = |dice: &mut Dice, n: u32| {
            let mut out = Vec::new();
            let n = dice.roll(n + 1);
            dice.nested(0, LEN, n, &mut out);
            out
        };
        let mut p = Paragraph {
            text: "abcdef".into(),
            dirty: true,
            ..Paragraph::default()
        };
        /* Links lie beside each other. */
        let mut from = 0;
        while from < LEN && dice.roll(3) > 0 {
            let start = from + dice.roll(LEN - from);
            let end = start + 1 + dice.roll(LEN - start);
            p.hyperlinks.push(Hyperlink {
                start,
                end,
                target: "#there".into(),
                attrs: Vec::new(),
                in_drawing: false,
            });
            from = end;
        }
        for (start, end) in ranges(&mut dice, 2) {
            let kind = [RevisionKind::Insert, RevisionKind::Delete][dice.roll(2) as usize];
            p.revisions.push(Revision {
                start,
                end,
                kind,
                author: "A".into(),
                date: String::new(),
                id: None,
                prev_attrs: None,
                move_name: None,
            });
        }
        p.revisions.retain(|r| r.start < r.end);
        if dice.roll(3) == 0 {
            p.fields = ranges(&mut dice, 1)
                .into_iter()
                .filter(|(s, e)| s < e)
                .map(|(start, end)| Field {
                    start,
                    end,
                    instruction: "TITLE".into(),
                    span: None,
                    source: None,
                })
                .collect();
        }
        let mut controls = ranges(&mut dice, 4);
        controls.sort_by_key(|&(s, e)| (s, std::cmp::Reverse(e)));
        p.source_markup = Some(Box::new(SourceMarkup {
            text_len: LEN,
            markers: markers(&controls, &mut dice),
            ..SourceMarkup::default()
        }));

        let mut out = String::new();
        emit_styled_runs_with_objects(&p, &mut out, &LinkIds::new());
        let held = held_by_controls(&out).unwrap_or_else(|e| panic!("{round}: {e}\n{out}"));
        /* A tracked change is cut where it reaches over a control's end. */
        let links = p.hyperlinks.iter().map(|h| (h.start, h.end));
        let fields = p.fields.iter().map(|f| (f.start, f.end));
        let wrappers: Vec<(u32, u32)> = links.chain(fields).collect();
        let crosses = |&(s, e): &(u32, u32)| {
            let one = |&(a, b): &(u32, u32)| a < s && s < b && b < e || s < a && a < e && e < b;
            wrappers.iter().any(one)
        };
        if controls.iter().any(crosses) {
            crossed += 1;
            continue;
        }
        /* A field ends in front of a change or a link that began in it and
        ends with it: no order fits a control between them. */
        let ends_first = |f: &Field| {
            let link = |h: &Hyperlink| f.start < h.start && h.end == f.end;
            !p.revisions.is_empty() || p.hyperlinks.iter().any(link)
        };
        if p.fields.iter().any(ends_first) {
            continue;
        }
        exact += 1;
        for (i, &(s, e)) in controls.iter().enumerate() {
            let text = &p.text[s as usize..e as usize];
            assert_eq!(held[&(i as u32)], text, "{round}: {controls:?}\n{out}");
        }
    }
    assert!(exact > 2000 && crossed > 500, "{exact} {crossed}");
}

/// The markers of the nested ranges `controls` (outer first), their slots at
/// random.
fn markers(controls: &[(u32, u32)], dice: &mut Dice) -> Vec<SourceMarker> {
    let mut out = Vec::new();
    let mut stack: Vec<(u32, u32)> = Vec::new();
    let close = |out: &mut Vec<SourceMarker>, (id, at): (u32, u32), dice: &mut Dice| {
        out.push(SourceMarker {
            at,
            xml: CLOSE.into(),
            role: MarkerRole::Close { id },
            closes_after: dice.roll(3) as u8,
            ..SourceMarker::default()
        });
    };
    for (i, &(s, e)) in controls.iter().enumerate() {
        while let Some(&(id, end)) = stack.last()
            && end <= s
            && !(end == s && s == e && dice.roll(2) == 0)
        {
            stack.pop();
            close(&mut out, (id, end), dice);
        }
        out.push(SourceMarker {
            at: s,
            xml: sdt(i as u32).into(),
            role: MarkerRole::Open {
                id: i as u32,
                close_xml: CLOSE.into(),
            },
            opens_before: dice.roll(3) as u8,
            ..SourceMarker::default()
        });
        stack.push((i as u32, e));
    }
    while let Some(top) = stack.pop() {
        close(&mut out, top, dice);
    }
    out
}

/// The text in each control of `xml` by id, or why it is not well-formed.
fn held_by_controls(xml: &str) -> Result<std::collections::HashMap<u32, String>, String> {
    let (mut text, mut open, mut held) = (String::new(), Vec::new(), Default::default());
    let mut controls: Vec<(u32, usize)> = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find('<') {
        if matches!(open.last(), Some(&("w:t" | "w:delText"))) {
            text.push_str(&rest[..i]);
        }
        let end = i + rest[i..].find('>').ok_or("a tag without an end")?;
        let tag = &rest[i + 1..end];
        rest = &rest[end + 1..];
        let name = tag.trim_matches('/').split(' ').next().unwrap_or_default();
        if tag.starts_with('/') {
            if open.pop() != Some(name) {
                return Err(format!("</{name}> closes another element"));
            }
            if name == "w:sdt" {
                let (id, from) = controls.pop().ok_or("no control")?;
                let held: &mut std::collections::HashMap<u32, String> = &mut held;
                held.insert(id, text[from..].to_owned());
            }
        } else if !tag.ends_with('/') {
            open.push(name);
        } else if let Some(id) = tag.strip_prefix("w:id w:val=\"")
            && open.last() == Some(&"w:sdtPr")
        {
            let id = id.split('"').next().and_then(|n| n.parse().ok());
            controls.push((id.ok_or("an id")?, text.len()));
        }
    }
    match open.is_empty() {
        true => Ok(held),
        false => Err(format!("open at the end: {open:?}")),
    }
}
