//! Issues #285 / #164 — a link belongs to the part it is in: its address is
//! read from that part's relationships and written back to them, whatever
//! the story — header, footer, footnote, endnote, text box, nested table.

use super::*;
use crate::opc::archive::read_docx;
use engine::{BlockPath, NoteKind};
use std::io::Read;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const WML: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml";

/// The rels part of every story below: `rId3` is a link to `site`. `rId4`
/// is a second row with the same address, `rId5` one of another type.
fn story_rels(site: &str) -> String {
    format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rId5" Type="{R}/image" Target="https://{site}/" TargetMode="External"/><Relationship Id="rId4" Type="{R}/hyperlink" Target="https://{site}/" TargetMode="External"/><Relationship Id="rId3" Type="{R}/hyperlink" Target="https://{site}/" TargetMode="External"/></Relationships>"#
    )
}

/// `see [here] now`, the link as Word writes it (`rId3`).
fn linked() -> String {
    concat!(
        r#"<w:p><w:r><w:t xml:space="preserve">see </w:t></w:r>"#,
        r#"<w:hyperlink r:id="rId3" w:tooltip="a &amp; b" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>here</w:t></w:r></w:hyperlink>"#,
        r#"<w:r><w:t xml:space="preserve"> now</w:t></w:r></w:p>"#,
    )
    .to_string()
}

fn in_table(p: &str) -> String {
    format!("<w:tbl><w:tblPr/><w:tr><w:tc><w:tcPr/>{p}</w:tc></w:tr></w:tbl>")
}

/// A text box whose story is `story`.
fn text_box(story: &str) -> String {
    format!(
        r#"<w:p><w:r><w:t xml:space="preserve">host </w:t></w:r><w:r><w:drawing><wp:anchor distT="0" distB="0" distL="0" distR="0" simplePos="0" relativeHeight="2" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/><wp:positionH relativeFrom="column"><wp:posOffset>0</wp:posOffset></wp:positionH><wp:positionV relativeFrom="paragraph"><wp:posOffset>0</wp:posOffset></wp:positionV><wp:extent cx="1800000" cy="900000"/><wp:effectExtent l="0" t="0" r="0" b="0"/><wp:wrapNone/><wp:docPr id="7" name="Text Box 7"/><wp:cNvGraphicFramePr/><a:graphic><a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp><wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1800000" cy="900000"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx><w:txbxContent>{story}</w:txbxContent></wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r></w:p>"#
    )
}

/// Every story of the package below that holds a link, by its rels part.
const STORIES: [&str; 6] = [
    "word/_rels/document.xml.rels",
    "word/_rels/header1.xml.rels",
    "word/_rels/footer1.xml.rels",
    "word/_rels/footnotes.xml.rels",
    "word/_rels/endnotes.xml.rels",
    "text box",
];

/// A package with a paragraph `p` in the body, a table nested in a table of
/// the header, the footer, a footnote, an endnote and a text box; `rels` says
/// whether the story parts have rels of their own (`https://<part>/`).
pub(super) fn package(p: &str, rels: bool) -> Vec<u8> {
    let root = format!(
        r#"xmlns:w="{W}" xmlns:r="{R}" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape""#
    );
    let part = |tag: &str, inner: String| {
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<w:{tag} {root}>{inner}</w:{tag}>"
        )
    };
    let notes = |tag: &str| {
        part(
            &format!("{tag}s"),
            format!(
                r#"<w:{tag} w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:{tag}><w:{tag} w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:{tag}><w:{tag} w:id="1">{p}</w:{tag}>"#
            ),
        )
    };
    let body = format!(
        r#"{p}<w:p><w:r><w:footnoteReference w:id="1"/></w:r><w:r><w:endnoteReference w:id="1"/></w:r></w:p>{}<w:sectPr><w:headerReference w:type="default" r:id="rId10"/><w:footerReference w:type="default" r:id="rId11"/></w:sectPr>"#,
        text_box(p)
    );
    let main_rels = format!(
        r#"<Relationships xmlns="{REL}">{}<Relationship Id="rId10" Type="{R}/header" Target="header1.xml"/><Relationship Id="rId11" Type="{R}/footer" Target="footer1.xml"/><Relationship Id="rId12" Type="{R}/footnotes" Target="footnotes.xml"/><Relationship Id="rId13" Type="{R}/endnotes" Target="endnotes.xml"/></Relationships>"#,
        if rels {
            format!(
                r#"<Relationship Id="rId3" Type="{R}/hyperlink" Target="https://document/" TargetMode="External"/>"#
            )
        } else {
            String::new()
        }
    );
    let mut types = format!(
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{WML}.document.main+xml"/>"#
    );
    for (name, kind) in [
        ("header1", "header"),
        ("footer1", "footer"),
        ("footnotes", "footnotes"),
        ("endnotes", "endnotes"),
    ] {
        types.push_str(&format!(
            r#"<Override PartName="/word/{name}.xml" ContentType="{WML}.{kind}+xml"/>"#
        ));
    }
    types.push_str("</Types>");
    let mut parts: Vec<(String, String)> = [
        ("[Content_Types].xml", types),
        ("_rels/.rels", DOT_RELS_XML.to_string()),
        (
            "word/document.xml",
            part("document", format!("<w:body>{body}</w:body>")),
        ),
        ("word/_rels/document.xml.rels", main_rels),
        (
            "word/header1.xml",
            part(
                "hdr",
                format!("{}<w:p/>", in_table(&format!("{}<w:p/>", in_table(p)))),
            ),
        ),
        ("word/footer1.xml", part("ftr", p.to_string())),
        ("word/footnotes.xml", notes("footnote")),
        ("word/endnotes.xml", notes("endnote")),
    ]
    .map(|(n, x)| (n.to_string(), x))
    .into();
    if rels {
        for name in ["header1", "footer1", "footnotes", "endnotes"] {
            parts.push((format!("word/_rels/{name}.xml.rels"), story_rels(name)));
        }
    }
    zipped(&parts)
}

fn zipped(parts: &[(String, String)]) -> Vec<u8> {
    let mut buf = Vec::new();
    let mut zip = ZipWriter::new(Cursor::new(&mut buf));
    for (name, xml) in parts {
        zip.start_file(name, SimpleFileOptions::default())
            .expect("start");
        zip.write_all(xml.as_bytes()).expect("write");
    }
    zip.finish().expect("finish");
    buf
}

fn entries(bytes: &[u8]) -> Vec<(String, String)> {
    let mut a = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    (0..a.len())
        .map(|i| {
            let mut f = a.by_index(i).expect("entry");
            let mut s = String::new();
            f.read_to_string(&mut s).expect("text");
            (f.name().to_owned(), s)
        })
        .collect()
}

/// The same parts with the same bytes (a save writes the main part last).
fn assert_same_package(saved: &[u8], src: &[u8]) {
    let (mut saved, mut src) = (entries(saved), entries(src));
    saved.sort();
    src.sort();
    let names = |all: &[(String, String)]| all.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
    assert_eq!(names(&saved), names(&src));
    for ((name, a), (_, b)) in saved.iter().zip(&src) {
        assert_eq!(a, b, "{name}");
    }
}

fn entry(bytes: &[u8], name: &str) -> String {
    entries(bytes)
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no {name}"))
        .1
}

fn first_paragraph(blocks: &[Block]) -> &Paragraph {
    match &blocks[0] {
        Block::Paragraph(p) => p,
        Block::Table(t) => first_paragraph(&t.rows[0].cells[0].blocks),
    }
}

fn text_box_body(doc: &DocumentTree) -> &[Block] {
    &doc.text_box_at(&BlockPath::top(2), 5)
        .expect("the text box")
        .body
}

/// The linked paragraph of each of [`STORIES`].
fn paragraphs(doc: &DocumentTree) -> Vec<Paragraph> {
    let header = &doc.headers["rId10"];
    let footer = &doc.footers["rId11"];
    let body: Vec<Block> = doc.blocks.iter().cloned().collect();
    [
        first_paragraph(&body),
        first_paragraph(header),
        first_paragraph(footer),
        first_paragraph(&doc.footnote_stories[&1].body),
        first_paragraph(&doc.endnote_stories[&1].body),
        first_paragraph(text_box_body(doc)),
    ]
    .map(Paragraph::clone)
    .into()
}

/// `doc` with `edit` applied to the linked paragraph of every story, each
/// story written back the way the engine does.
fn edit_every_story(doc: &DocumentTree, edit: &dyn Fn(&mut Paragraph)) -> DocumentTree {
    fn change(blocks: &mut [Block], edit: &dyn Fn(&mut Paragraph)) {
        match &mut blocks[0] {
            Block::Paragraph(p) => {
                edit(p);
                p.dirty = true;
            }
            Block::Table(t) => {
                t.dirty = true;
                change(&mut t.rows[0].cells[0].blocks, edit);
            }
        }
    }
    let changed = |blocks: &[Block]| {
        let mut b = blocks.to_vec();
        change(&mut b, edit);
        b
    };
    let mut out = doc.with_updated_header_part("rId10", changed(&doc.headers["rId10"]));
    out = out.with_updated_footer_part("rId11", changed(&doc.footers["rId11"]));
    for kind in [NoteKind::Footnote, NoteKind::Endnote] {
        let body = changed(&doc.note_stories(kind)[&1].body);
        out = out.with_updated_note_story(kind, 1, body);
    }
    out = out.with_updated_text_box(&BlockPath::top(2), 5, changed(text_box_body(doc)));
    let mut body: Vec<Block> = out.blocks.iter().cloned().collect();
    change(&mut body, edit);
    out.blocks = body.into_iter().collect();
    out
}

fn addresses(doc: &DocumentTree) -> Vec<Vec<(String, String)>> {
    paragraphs(doc)
        .iter()
        .map(|p| {
            p.hyperlinks
                .iter()
                .map(|h| {
                    (
                        p.text[h.start as usize..h.end as usize].to_string(),
                        h.target.clone(),
                    )
                })
                .collect()
        })
        .collect()
}

/// `here` → the address its own part's rels hold, story by story.
fn expected() -> Vec<Vec<(String, String)>> {
    STORIES
        .iter()
        .map(|s| {
            let host = match *s {
                /* A text box belongs to the part it is anchored in. */
                "text box" => "document",
                s => s
                    .trim_start_matches("word/_rels/")
                    .trim_end_matches(".xml.rels"),
            };
            vec![("here".to_string(), format!("https://{host}/"))]
        })
        .collect()
}

/// Issue #164 — every story's link is read with its address, a text box's
/// too (it used to keep the relationship id as if that were the address).
#[test]
fn a_link_is_read_with_the_address_its_own_part_gives_it() {
    let src = package(&linked(), true);
    let doc = read_docx(&src).expect("read").document;
    assert_eq!(addresses(&doc), expected());
    assert_same_package(&save_docx(&doc).expect("save"), &src);
}

/// Issue #285 — an edited story writes its link back as the source wrote it:
/// the same `r:id`, tooltip and history, and not one byte of any rels part
/// changes. A regenerated note used to lose the link, a header the one in its
/// nested table, a text box its own.
#[test]
fn an_edited_story_keeps_its_link_and_its_relationship() {
    let src = package(&linked(), true);
    let doc = read_docx(&src).expect("read").document;
    let edited = edit_every_story(&doc, &|p| {
        p.text.push('!');
        p.spans.last_mut().expect("a span").end += 1;
    });
    let saved = save_docx(&edited).expect("save");
    for (name, xml) in entries(&src) {
        if name.ends_with(".rels") || name == "[Content_Types].xml" {
            assert_eq!(entry(&saved, &name), xml, "{name}");
        }
    }
    for part in ["document", "header1", "footer1", "footnotes", "endnotes"] {
        let xml = entry(&saved, &format!("word/{part}.xml"));
        let link = r#"<w:hyperlink r:id="rId3" w:tooltip="a &amp; b" w:history="1">"#;
        let count = if part == "document" { 2 } else { 1 };
        assert_eq!(xml.matches(link).count(), count, "{part}: {xml}");
        assert!(xml.contains("now!"), "{part} was regenerated: {xml}");
    }
    let back = read_docx(&saved).expect("reopen").document;
    assert_eq!(addresses(&back), expected());
}

/// A save without the source package (a recovery that lost it) has none of
/// its relationships: an untouched link gets a row of its own, in the body, a
/// table, a text box and a note, and none is left naming a row that is not
/// there.
#[test]
fn a_save_without_the_package_declares_every_link_it_writes() {
    let p = format!("{}{}", linked(), in_table(&linked()));
    let mut doc = read_docx(&package(&p, true)).expect("read").document;
    doc.source_package = None;
    let saved = save_docx(&doc).expect("save");
    for (part, links) in [("document", 4), ("footnotes", 2), ("endnotes", 2)] {
        let xml = entry(&saved, &format!("word/{part}.xml"));
        let rels = entry(&saved, &format!("word/_rels/{part}.xml.rels"));
        let ids: Vec<&str> = xml
            .split("<w:hyperlink r:id=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().expect("an id"))
            .collect();
        assert_eq!(ids.len(), links, "{part}: {xml}");
        for id in ids {
            assert!(
                rels.contains(&format!("Id=\"{id}\"")),
                "{part} {id}: {rels}"
            );
        }
    }
    let back = read_docx(&saved).expect("reopen").document;
    let body: Vec<Block> = back.blocks.iter().cloned().collect();
    for blocks in [&body[..1], &body[1..], &back.footnote_stories[&1].body] {
        let p = first_paragraph(blocks);
        assert_eq!(p.hyperlinks.len(), 1);
        assert!(p.hyperlinks[0].target.starts_with("https://"));
    }
}

/// Neither does an element that is kept as bytes: a subdocument or an imported
/// file goes with the package that holds it.
#[test]
fn a_save_without_the_package_names_no_part_that_is_gone() {
    let sub = r#"<w:p><w:r><w:t>one</w:t></w:r><w:subDoc r:id="rId4"/></w:p>"#;
    let p = format!(r#"{sub}<w:altChunk r:id="rId4"/>{sub}"#);
    let mut doc = read_docx(&package(&p, true)).expect("read").document;
    for lost in [false, true] {
        if lost {
            doc.source_package = None;
        }
        let xml = entry(&save_docx(&doc).expect("save"), "word/document.xml");
        assert_eq!(xml.contains("rId4"), !lost, "{xml}");
        assert_eq!(xml.matches("one</w:t>").count(), 4, "{xml}");
    }
}

/// "Link to Previous" off: the section's own header starts as a copy of the
/// inherited one. Its markup names rows of the original's rels (links,
/// pictures, charts), so the new part has every one of them; a link added to
/// the copy is one row more.
#[test]
fn a_copied_header_has_the_relationships_its_markup_names() {
    let doc = read_docx(&package(&linked(), true)).expect("read").document;
    let save = |doc: &DocumentTree, rid: &str| {
        let mut doc = doc.clone();
        doc.body_section.header_refs.default = Some(rid.to_owned());
        save_docx(&doc).expect("save")
    };
    let (copied, first) = doc.with_copied_part(true, "rId10");
    let saved = save(&copied, &first);
    for part in ["header1", "header2"] {
        let rels = entry(&saved, &format!("word/_rels/{part}.xml.rels"));
        assert_eq!(rels, story_rels("header1"), "{part}");
    }
    let back = read_docx(&saved).expect("reopen").document;
    let shown = back.body_section.header_refs.default.as_deref();
    let p = first_paragraph(&back.headers[shown.expect("a header")]);
    assert_eq!(p.hyperlinks[0].target, "https://header1/");

    /* A copy of the copy, with a link of its own. */
    let (again, second) = copied.with_copied_part(true, &first);
    let mut blocks = again.headers[&second].clone();
    blocks.push(Block::Paragraph(Paragraph {
        text: "mine".into(),
        hyperlinks: vec![Hyperlink {
            start: 0,
            end: 4,
            target: "https://mine.example/".into(),
            ..Default::default()
        }],
        dirty: true,
        ..Default::default()
    }));
    let again = again.with_updated_header_part(&second, blocks);
    let rels = entry(&save(&again, &second), "word/_rels/header2.xml.rels");
    for part in [r#"Id="rId3""#, "https://header1/", "https://mine.example/"] {
        assert!(rels.contains(part), "{part}: {rels}");
    }
}

/// A link added in a story whose part has no rels part gets one, with one
/// row per address, and the main part's rels gain only the body's.
#[test]
fn a_new_link_gets_a_row_in_the_part_it_is_in() {
    let plain = r#"<w:p><w:r><w:t>see here now</w:t></w:r></w:p>"#;
    let src = package(plain, false);
    let doc = read_docx(&src).expect("read").document;
    let site = "https://new.example/a?b=1&c=\"2\"";
    let edited = edit_every_story(&doc, &|p| {
        for (start, end, target) in [
            (0, 3, site),
            (4, 8, site),
            (9, 12, "https://other.example/"),
        ] {
            p.hyperlinks.push(Hyperlink {
                start,
                end,
                target: target.into(),
                ..Default::default()
            });
        }
    });
    let saved = save_docx(&edited).expect("save");
    for name in &STORIES[..5] {
        let rels = entry(&saved, name);
        assert_eq!(
            rels.matches("https://new.example/a?b=1&amp;c=&quot;2&quot;")
                .count(),
            1,
            "{name}: {rels}"
        );
        assert_eq!(rels.matches("/hyperlink\"").count(), 2, "{name}: {rels}");
    }
    let back = read_docx(&saved).expect("reopen").document;
    let want = vec![
        ("see".to_string(), site.to_string()),
        ("here".to_string(), site.to_string()),
        ("now".to_string(), "https://other.example/".to_string()),
    ];
    assert_eq!(addresses(&back), vec![want; STORIES.len()]);
    /* A second save of the reopened package adds nothing. */
    assert_same_package(&save_docx(&back).expect("save again"), &saved);
}

/// An added row leaves every byte of the part's rels alone, and an address
/// the part already names is not named twice: the row of the link type is
/// taken, never the picture's.
#[test]
fn a_link_reuses_the_row_that_names_its_address() {
    let src = package(&linked(), true);
    let doc = read_docx(&src).expect("read").document;
    let edited = doc.with_updated_note_story(NoteKind::Footnote, 1, {
        let mut body = doc.footnote_stories[&1].body.clone();
        let p = body[0].as_paragraph_mut().expect("paragraph");
        p.dirty = true;
        for (start, end, target) in [(0, 3, "https://footnotes/"), (9, 12, "https://new/")] {
            p.hyperlinks.push(Hyperlink {
                start,
                end,
                target: target.into(),
                ..Default::default()
            });
        }
        p.hyperlinks.sort_by_key(|h| h.start);
        body
    });
    let saved = save_docx(&edited).expect("save");
    let name = "word/_rels/footnotes.xml.rels";
    let (before, after) = (entry(&src, name), entry(&saved, name));
    let cut = before.len() - "</Relationships>".len();
    assert_eq!(after[..cut], before[..cut], "only added to");
    assert_eq!(after[cut..].matches("<Relationship ").count(), 1, "{after}");
    let xml = entry(&saved, "word/footnotes.xml");
    assert!(xml.contains(r#"<w:hyperlink r:id="rId4">"#), "{xml}");
    assert!(xml.contains(r#"<w:hyperlink r:id="rId3" "#), "{xml}");
    assert!(xml.contains(r#"<w:hyperlink r:id="ngeL1">"#), "{xml}");
}

/// A paragraph made in the editor and never marked edited is written from
/// the model too, so its link needs a row.
#[test]
fn a_document_made_here_keeps_its_links() {
    let mut doc = DocumentTree::from_text("see here now");
    let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
    p.hyperlinks.push(Hyperlink {
        start: 4,
        end: 8,
        target: "https://example.com/".into(),
        ..Default::default()
    });
    assert!(!p.dirty);
    let back = read_docx(&save_docx(&doc).expect("save"))
        .expect("reopen")
        .document;
    let p = back.blocks[0].as_paragraph().expect("paragraph");
    assert_eq!(p.hyperlinks.len(), 1);
    assert_eq!(p.hyperlinks[0].target, "https://example.com/");
    assert_eq!((p.hyperlinks[0].start, p.hyperlinks[0].end), (4, 8));
}

/// A tracked change that covers a link, or ends or begins inside one, is
/// written as one wrapper on each side of the link's ends: a link never
/// stands inside an `<w:ins>`, and the part stays well-formed.
#[test]
fn a_tracked_change_across_a_link_is_cut_at_its_ends() {
    use engine::RevisionKind::{Delete, Insert, MoveFrom};
    /* "see here now", the link over 4..8. */
    for (kind, start, end) in [
        (Insert, 0, 12),
        (Delete, 2, 6),
        (Delete, 6, 12),
        (Insert, 4, 8),
        (MoveFrom, 5, 7),
        (Delete, 4, 10),
    ] {
        let what = format!("{kind:?} {start}..{end}");
        let mut doc = DocumentTree::from_text("see here now");
        let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
        p.hyperlinks.push(Hyperlink {
            start: 4,
            end: 8,
            target: "https://example.com/".into(),
            ..Default::default()
        });
        p.revisions.push(Revision {
            id: Some(3),
            kind,
            start,
            end,
            author: "A".into(),
            date: "2026-12-24T00:00:00Z".into(),
            prev_attrs: None,
            move_name: None,
        });
        p.dirty = true;
        let saved = save_docx(&doc).unwrap_or_else(|e| panic!("{what}: {e}"));
        let xml = entry(&saved, "word/document.xml");
        let mut depth = 0i32;
        for tag in xml.split('<').skip(1) {
            if ["w:ins ", "w:del ", "w:moveFrom "]
                .iter()
                .any(|t| tag.starts_with(t))
            {
                depth += 1;
            } else if ["/w:ins>", "/w:del>", "/w:moveFrom>"]
                .iter()
                .any(|t| tag.starts_with(t))
            {
                depth -= 1;
            } else if tag.starts_with("w:hyperlink ") {
                assert_eq!(depth, 0, "{what}: a link inside a change: {xml}");
            }
        }
        let back = read_docx(&saved)
            .unwrap_or_else(|e| panic!("{what}: {e}"))
            .document;
        let p = back.blocks[0].as_paragraph().expect("paragraph");
        assert_eq!(p.text, "see here now", "{what}");
        assert_eq!(
            p.hyperlinks
                .iter()
                .map(|h| (h.start, h.end))
                .collect::<Vec<_>>(),
            [(4, 8)],
            "{what}"
        );
        let covered: Vec<u32> = (0..12)
            .filter(|&i| p.revisions.iter().any(|r| r.start <= i && i < r.end))
            .collect();
        assert_eq!(covered, (start..end).collect::<Vec<_>>(), "{what}");
        assert!(p.revisions.iter().all(|r| r.kind == kind), "{what}");
    }
}

/* ---- links made and changed in the editor (issue #846) --------------- */

/// A package with `body` and `styles` (`rId9` is `https://example.com/`).
fn editable(body: &str, styles: &str) -> Vec<u8> {
    let parts = [
        (
            "[Content_Types].xml",
            format!(
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="{WML}.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="{WML}.styles+xml"/></Types>"#
            ),
        ),
        ("_rels/.rels", DOT_RELS_XML.to_string()),
        (
            "word/_rels/document.xml.rels",
            format!(
                r#"<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/styles" Target="styles.xml"/><Relationship Id="rId9" Type="{R}/hyperlink" Target="https://example.com/" TargetMode="External"/></Relationships>"#
            ),
        ),
        (
            "word/document.xml",
            format!(
                r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}<w:sectPr/></w:body></w:document>"#
            ),
        ),
        (
            "word/styles.xml",
            format!(r#"<w:styles xmlns:w="{W}">{STYLES}{styles}</w:styles>"#),
        ),
    ];
    let mut buf = Vec::new();
    let mut zip = ZipWriter::new(Cursor::new(&mut buf));
    for (name, xml) in &parts {
        zip.start_file(*name, SimpleFileOptions::default())
            .expect("start");
        zip.write_all(xml.as_bytes()).expect("write");
    }
    zip.finish().expect("finish");
    buf
}

const STYLES: &str = concat!(
    r#"<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>"#,
    r#"<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:semiHidden/></w:style>"#,
);

/// Word's own spelling of the style.
const WORDS_STYLE: &str = r#"<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:rPr><w:color w:val="0563C1" w:themeColor="hyperlink"/><w:u w:val="single"/></w:rPr></w:style>"#;

fn run(rpr: &str, text: &str) -> String {
    let rpr = if rpr.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{rpr}</w:rPr>")
    };
    format!(r#"<w:r>{rpr}<w:t xml:space="preserve">{text}</w:t></w:r>"#)
}

const LOOK: &str = r#"<w:rStyle w:val="Hyperlink"/>"#;

fn open(body: &str, styles: &str) -> DocumentTree {
    read_docx(&editable(body, styles)).expect("read").document
}

fn at(block: u32, offset: u32) -> engine::LogicalPos {
    engine::LogicalPos::new(BlockPath::top(block), offset)
}

/// The link edit of a dialog over `from..to` of block 0 (`from == to`: the
/// caret).
fn set_link(
    doc: &DocumentTree,
    (from, to): (u32, u32),
    address: &str,
    review: Option<engine::ReviewStamp<'_>>,
) -> DocumentTree {
    let caret = at(0, from);
    let targets = doc.range_targets(&caret, &at(0, to));
    let scope = doc
        .link_scope((from == to).then_some(&caret), &targets)
        .expect("a scope");
    let edit = engine::LinkEdit {
        address: Some(address),
        ..Default::default()
    };
    let changed = doc.try_set_link(&scope, edit, review);
    changed.expect("a change").0
}

/// The body of the saved main part, and the document read back.
fn saved_body(doc: &DocumentTree) -> (String, DocumentTree) {
    let bytes = save_docx(doc).expect("save");
    let xml = entry(&bytes, "word/document.xml");
    let body = xml.split("<w:body>").nth(1).expect("a body");
    let body = body.split("<w:sectPr").next().expect("its content");
    (
        body.to_string(),
        read_docx(&bytes).expect("reopen").document,
    )
}

/// The first link of a document brings Word's `Hyperlink` style into
/// `styles.xml`, every other byte of the part kept, and the run says no more
/// than that it is in it: `<w:b/>` is the text's own.
#[test]
fn a_new_link_is_written_as_word_writes_it() {
    let src = editable(
        &format!(
            "<w:p>{}{}</w:p>",
            run("", "see "),
            run("<w:b/>", "here now")
        ),
        "",
    );
    let doc = read_docx(&src).expect("read").document;
    let doc = set_link(&doc, (4, 8), "https://a.example/?q=1&r=2", None);
    let saved = save_docx(&doc).expect("save");

    let (before, after) = (
        entry(&src, "word/styles.xml"),
        entry(&saved, "word/styles.xml"),
    );
    let head = before.strip_suffix("</w:styles>").expect("the end");
    assert_eq!(after, format!("{head}{WORDS_STYLE}</w:styles>"));

    let (body, back) = saved_body(&doc);
    assert_eq!(
        body,
        format!(
            r#"<w:p>{}<w:hyperlink w:history="1" r:id="rId10">{}</w:hyperlink>{}</w:p>"#,
            run("", "see "),
            run(&format!("{LOOK}<w:b/>"), "here"),
            run("<w:b/>", " now"),
        )
    );
    assert_eq!(back.link_style(), doc.link_style());
    assert_eq!(back.char_styles, doc.char_styles);
    let (was, is) = (
        doc.blocks[0].as_paragraph().expect("paragraph"),
        back.blocks[0].as_paragraph().expect("paragraph"),
    );
    assert_eq!(is.spans, was.spans, "shown the same after a reopen");
    assert_eq!(is.links()[0].address, "https://a.example/?q=1&r=2");
}

/// A document whose link style has another id and another look uses that,
/// and its `styles.xml` is not touched.
#[test]
fn a_new_link_is_in_the_documents_own_link_style() {
    let own = r#"<w:style w:type="character" w:styleId="a7"><w:name w:val="hyperlink"/><w:rPr><w:color w:val="CC0000"/><w:u w:val="dotted"/></w:rPr></w:style>"#;
    let src = editable(&format!("<w:p>{}</w:p>", run("", "here")), own);
    let doc = read_docx(&src).expect("read").document;
    let doc = set_link(&doc, (0, 4), "#place", None);
    let saved = save_docx(&doc).expect("save");
    let styles = "word/styles.xml";
    assert_eq!(entry(&saved, styles), entry(&src, styles));
    let (body, back) = saved_body(&doc);
    assert_eq!(
        body,
        format!(
            r#"<w:p><w:hyperlink w:history="1" w:anchor="place">{}</w:hyperlink></w:p>"#,
            run(r#"<w:rStyle w:val="a7"/>"#, "here"),
        )
    );
    let p = back.blocks[0].as_paragraph().expect("paragraph");
    let shown = back.resolve_text_style(None, Some(&p.style_at(0)));
    assert_eq!(shown.color, Some([0xCC, 0, 0, 0xFF]));
}

/// `see [here] now` with a link whose run repeats the look, as some
/// producers write it.
fn spelled_out() -> String {
    format!(
        r#"<w:p>{}<w:hyperlink r:id="rId9" w:tooltip="Tip" w:docLocation="x">{}</w:hyperlink>{}</w:p>"#,
        run("", "see "),
        run(
            &format!(
                r#"{LOOK}<w:color w:val="0563C1" w:themeColor="hyperlink"/><w:sz w:val="28"/>"#
            ),
            "here"
        ),
        run("", " now"),
    )
}

/// Changing a link's address rewrites the link and its row, not the runs in
/// it; text typed beside it is plain and is only added.
#[test]
fn a_changed_link_keeps_its_runs() {
    let src = spelled_out();
    let doc = open(&src, WORDS_STYLE);
    let changed = set_link(&doc, (5, 5), "https://b.example/", None);
    let (body, back) = saved_body(&changed);
    let want = src.replace(
        r#"r:id="rId9" w:tooltip="Tip" w:docLocation="x""#,
        r#"r:id="rId10" w:tooltip="Tip""#,
    );
    assert_eq!(body, want);
    let p = back.blocks[0].as_paragraph().expect("paragraph");
    assert_eq!(p.links()[0].address, "https://b.example/");

    let typed = doc.insert_text(at(0, 8), "X").insert_text(at(0, 4), "Y");
    let (body, _) = saved_body(&typed);
    let size = r#"<w:sz w:val="28"/>"#;
    let want = src
        .replace("see </w:t></w:r>", "see Y</w:t></w:r>")
        .replace(
            "</w:hyperlink>",
            &format!("</w:hyperlink>{}", run(size, "X")),
        );
    assert_eq!(body, want);

    /* A run that is regenerated keeps what its source spelled. */
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let (body, _) = saved_body(&doc.apply_style(at(0, 4), at(0, 8), bold));
    assert_eq!(body, src.replace(LOOK, &format!("{LOOK}<w:b/>")));
}

/// A removed link leaves its text without the style, and what the style gave.
#[test]
fn a_removed_link_leaves_plain_runs() {
    let src = format!(
        r#"<w:p>{}<w:hyperlink r:id="rId9">{}{}</w:hyperlink></w:p>"#,
        run("", "see "),
        run(LOOK, "he"),
        run(&format!("{LOOK}<w:i/>"), "re"),
    );
    let doc = open(&src, WORDS_STYLE);
    let scope = doc.link_scope(Some(&at(0, 5)), &[]).expect("a scope");
    let (removed, _) = doc.try_remove_links(&scope, None).expect("a change");
    let (body, _) = saved_body(&removed);
    let runs = [run("", "see "), run("", "he"), run("<w:i/>", "re")].concat();
    assert_eq!(body, format!("<w:p>{runs}</w:p>"));
}

/// A `HYPERLINK` field that is edited is saved as a `<w:hyperlink>`, one that
/// is removed as its text: no half of a field stays behind.
#[test]
fn an_edited_hyperlink_field_leaves_no_field_behind() {
    let field = |inner: &str| {
        format!(
            r#"<w:p>{}<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> HYPERLINK "https://example.com/" \o "Tip" </w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r>{inner}<w:r><w:fldChar w:fldCharType="end"/></w:r>{}</w:p>"#,
            run("", "see "),
            run("", " now"),
        )
    };
    let doc = open(&field(&run(LOOK, "here")), WORDS_STYLE);
    let p = doc.blocks[0].as_paragraph().expect("paragraph");
    assert_eq!(p.links()[0].address, "https://example.com/");

    let (body, back) = saved_body(&set_link(&doc, (5, 5), "https://b.example/", None));
    assert_eq!(
        body,
        format!(
            r#"<w:p>{}<w:hyperlink w:history="1" w:tooltip="Tip" r:id="rId10">{}</w:hyperlink>{}</w:p>"#,
            run("", "see "),
            run(LOOK, "here"),
            run("", " now"),
        )
    );
    let p = back.blocks[0].as_paragraph().expect("paragraph");
    assert_eq!(p.links()[0].tooltip.as_deref(), Some("Tip"));

    let scope = doc.link_scope(Some(&at(0, 5)), &[]).expect("a scope");
    let (removed, _) = doc.try_remove_links(&scope, None).expect("a change");
    let (body, _) = saved_body(&removed);
    let runs = [run("", "see "), run("", "here"), run("", " now")].concat();
    assert_eq!(body, format!("<w:p>{runs}</w:p>"));
}

/// A link to a heading: the heading gets a bookmark of its own, the link
/// names it, and both are found after a reopen.
#[test]
fn a_link_to_a_heading_is_an_anchor_and_a_bookmark() {
    let body = format!(
        "<w:p>{}</w:p><w:p>{}</w:p>",
        run("", "here"),
        run("", "Scope")
    );
    let doc = open(&body, WORDS_STYLE);
    let (doc, name) = doc
        .with_place_bookmark(&BlockPath::top(1))
        .expect("a place");
    let doc = set_link(&doc, (0, 4), &format!("#{name}"), None);
    let (body, back) = saved_body(&doc);
    let link = format!(r#"<w:hyperlink w:history="1" w:anchor="{name}">"#);
    assert!(body.contains(&link), "{body}");
    assert!(body.contains(&format!(r#" w:name="{name}"/>"#)), "{body}");
    assert_eq!(
        back.anchor_place(&name).map(|(_, b)| b.start),
        Some(at(1, 0))
    );
    let (again, same) = back
        .with_place_bookmark(&BlockPath::top(1))
        .expect("a place");
    assert_eq!(same, name, "the next link uses it");
    let (body, _) = saved_body(&again);
    assert_eq!(body.matches("<w:bookmarkStart ").count(), 1, "{body}");
}

/// Review mode: the old text is a deletion, the new run an insertion, in its
/// link. Word writes the same.
#[test]
fn a_recorded_link_edit_is_a_deletion_and_an_insertion() {
    let stamp = engine::ReviewStamp {
        author: "R",
        date: "2026-12-24T00:00:00Z",
    };
    let doc = open(&format!("<w:p>{}</w:p>", run("", "see here")), WORDS_STYLE);
    let doc = set_link(&doc, (4, 8), "https://b.example/", Some(stamp));
    let (body, back) = saved_body(&doc);
    let change = |tag: &str, id: u32, inner: &str| {
        format!(
            r#"<w:{tag} w:id="{id}" w:author="R" w:date="2026-12-24T00:00:00Z">{inner}</w:{tag}>"#
        )
    };
    assert_eq!(
        body,
        format!(
            r#"<w:p>{}{}<w:hyperlink w:history="1" r:id="rId10">{}</w:hyperlink></w:p>"#,
            run("", "see "),
            change("del", 1, &run("", "here").replace("w:t", "w:delText")),
            change("ins", 2, &run(LOOK, "here")),
        )
    );
    let rejected = back.resolve_all_revisions(false);
    let p = rejected.blocks[0].as_paragraph().expect("paragraph");
    assert_eq!((p.text.as_str(), p.links().len()), ("see here", 0));
}

/// Issue #1005: a relationship id is a value: `a&amp;b` in a part and in its
/// rels both say `a&b`. Written back bare, it made the part no XML, and the
/// save gate refused every save.
#[test]
fn a_relationship_id_is_written_as_a_value() {
    let mut parts = entries(&package(&linked(), true));
    for (_, xml) in &mut parts {
        *xml = xml.replace("rId3", "a&amp;b");
    }
    let doc = read_docx(&zipped(&parts)).expect("read").document;
    assert_eq!(addresses(&doc), expected());
    let edited = |keep: bool| {
        edit_every_story(&doc, &|p| {
            p.text.push('!');
            p.spans.last_mut().expect("a span").end += 1;
            if !keep {
                p.hyperlinks[0].attrs.clear();
            }
        })
    };
    let saved = save_docx(&edited(true)).expect("save");
    for (name, xml) in &parts {
        if name.ends_with(".rels") {
            assert_eq!(&entry(&saved, name), xml, "{name}");
        }
    }
    let link = r#"<w:hyperlink r:id="a&amp;b" w:tooltip="a &amp; b" w:history="1">"#;
    for part in ["document", "header1", "footer1", "footnotes", "endnotes"] {
        let xml = entry(&saved, &format!("word/{part}.xml"));
        assert!(xml.contains(link), "{part}: {xml}");
    }
    /* A link made here to the same address takes the row it finds. */
    let saved = save_docx(&edited(false)).expect("save");
    let xml = entry(&saved, "word/document.xml");
    assert!(xml.contains(r#"<w:hyperlink r:id="a&amp;b">"#), "{xml}");

    let mut picture = String::new();
    emit_pic_graphic("a&b", 1, 1, (&Default::default(), None), &mut picture);
    let embed = r#"<a:blip r:embed="a&amp;b"/>"#;
    assert!(picture.contains(embed), "{picture}");
}

/// Issue #894 — the link an object has itself.
#[path = "writer_object_link_tests.rs"]
mod object_links;
