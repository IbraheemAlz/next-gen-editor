//! Issue #136 — a header or a footer whose root says what the document's does
//! not: an edit keeps that root and everything around the text, and a save is
//! never refused for a name only that root knows.

use super::kept_markup_tests::{added, type_at};
use super::own_formatting_tests::{apply, load_font, open, part, save};
use super::*;
use bridge::HeaderFooterArea as Area;
use format_docx::test_fixtures::zip_entries;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEADER: &str = "word/header1.xml";
const FOOTER: &str = "word/footer1.xml";

/// What only the roots of the header and the footer say.
const OWN: &str = concat!(
    " xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"",
    " xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"",
    " xmlns:w16du=\"http://schemas.microsoft.com/office/word/2023/wordml/word16du\"",
    "\n    xmlns:acme = 'urn:acme' mc:Ignorable=\"w14 w16du acme\"",
);

/// A header or a footer another program wrote: names of its own, comments and
/// white space around the root and between the blocks.
fn acme(root: &str) -> String {
    let p = "<w:p w14:paraId=\"0A0B0C0D\" acme:key=\"7\"><w:pPr><w:jc w:val=\"center\"/></w:pPr>\
             <w:ins w:id=\"5\" w:author=\"Rana\" w:date=\"2026-12-24T09:00:00Z\" \
             w16du:dateUtc=\"2026-12-24T06:00:00Z\"><w:r acme:run=\"1\"><w:rPr><w:b/>\
             <w14:glow w14:rad=\"63500\"><w14:srgbClr w14:val=\"FF0000\"/></w14:glow></w:rPr>\
             <w:t>beta two</w:t></w:r></w:ins></w:p>";
    let in_cell = p.replace("0A0B0C0D", "0A0B0C0E");
    let in_cell = in_cell.replace("w:id=\"5\"", "w:id=\"7\"");
    format!(
        "<?xml version='1.0' encoding=\"UTF-8\"?>\r\n<!-- by acme -->\n\
         <w:{root} xmlns:w=\"{W}\" xmlns:r=\"{R}\"{OWN}  >\n  <!-- first -->\n  {p}\n  \
         <w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w=\"5000\"/></w:tblGrid><w:tr acme:row=\"1\">\
         <w:tc><w:tcPr><w:tcW w:w=\"5000\" w:type=\"dxa\"/></w:tcPr>{in_cell}</w:tc></w:tr></w:tbl>\n  \
         <w:p acme:key=\"9\"/>\n  <!-- last -->\n</w:{root}  >\n<!-- end -->\n"
    )
}

pub(super) fn package(body: &str, header: &str, footer: &str) -> Vec<u8> {
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
    let document = format!(
        "{xml}<w:document xmlns:w=\"{W}\" xmlns:r=\"{R}\"><w:body>{body}</w:body></w:document>"
    );
    let ct = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let types = format!(
        "{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{ct}.document.main+xml\"/>\
         <Override PartName=\"/{HEADER}\" ContentType=\"{ct}.header+xml\"/>\
         <Override PartName=\"/{FOOTER}\" ContentType=\"{ct}.footer+xml\"/></Types>"
    );
    let rels = |rows: &str| {
        format!(
            "{xml}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{rows}</Relationships>"
        )
    };
    let row = |id: &str, kind: &str, target: &str| {
        format!("<Relationship Id=\"{id}\" Type=\"{R}/{kind}\" Target=\"{target}\"/>")
    };
    let root_rels = rels(&row("rId1", "officeDocument", "word/document.xml"));
    let parts = row("rId2", "header", "header1.xml") + &row("rId3", "footer", "footer1.xml");
    let doc_rels = rels(&parts);
    zip_entries(vec![
        ("[Content_Types].xml", types.as_bytes()),
        ("_rels/.rels", root_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        (HEADER, header.as_bytes()),
        (FOOTER, footer.as_bytes()),
    ])
}

/// A section with the header and the footer, and what else it says.
pub(super) fn section(more: &str) -> String {
    format!(
        "<w:sectPr><w:headerReference w:type=\"default\" r:id=\"rId2\"/>\
         <w:footerReference w:type=\"default\" r:id=\"rId3\"/>{more}\
         <w:pgSz w:w=\"11906\" w:h=\"16838\"/><w:pgMar w:top=\"1440\" w:right=\"1440\" \
         w:bottom=\"1440\" w:left=\"1440\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>"
    )
}

fn one_section(header: &str, footer: &str) -> Vec<u8> {
    let body = format!("<w:p><w:r><w:t>plain</w:t></w:r></w:p>{}", section(""));
    package(&body, header, footer)
}

pub(super) fn enter(e: &mut Engine, page: u32, area: Area) {
    let slot = None;
    apply(e, Command::EnterHeaderFooter { page, area, slot });
}

/// In the first paragraph of the story, or in the one of its table's cell.
fn at(cell: bool, offset: u32) -> BridgeLogicalPos {
    let mut steps = vec![BridgePathStep::Block {
        idx: u32::from(cell),
    }];
    if cell {
        steps.push(BridgePathStep::Cell { row: 0, col: 0 });
        steps.push(BridgePathStep::Block { idx: 0 });
    }
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset,
    }
}

#[test]
fn an_edited_header_or_footer_keeps_everything_around_the_edit() {
    let (header, footer) = (acme("hdr"), acme("ftr"));
    let file = one_section(&header, &footer);
    let mut e = open(file.clone());
    let untouched = save(&mut e);
    assert_eq!(part(&untouched, HEADER), header);
    assert_eq!(part(&untouched, FOOTER), footer);
    for (area, name, source, other) in [
        (Area::Header, HEADER, &header, (FOOTER, &footer)),
        (Area::Footer, FOOTER, &footer, (HEADER, &header)),
    ] {
        for cell in [false, true] {
            for offset in [0, 4, 8] {
                let what = format!("{name}, cell {cell}, at {offset}");
                let mut e = open(file.clone());
                enter(&mut e, 0, area);
                type_at(&mut e, at(cell, offset), "X");
                let saved = save(&mut e);
                let out = part(&saved, name);
                let more = added(source, &out).unwrap_or_else(|| panic!("{what}:\n{out}"));
                assert!(more.contains('X'), "{what}: {more}");
                assert_eq!(part(&saved, other.0), *other.1, "{what}");
                let mut again = open(saved);
                let stories = |e: &Engine| {
                    let doc = e.undo.current();
                    (doc.headers.clone(), doc.footers.clone())
                };
                let text = |e: &Engine| format!("{:?}", stories(e)).matches("Xbeta").count();
                assert_eq!(text(&again), text(&e), "{what}: reopened");
                assert_eq!(part(&save(&mut again), name), out, "{what}: saved again");
            }
        }
    }
}

/// Every change a tracked change is cut into keeps what only this root binds.
#[test]
fn a_change_cut_in_two_in_a_header_keeps_its_attributes() {
    let mut e = open(one_section(&acme("hdr"), &acme("ftr")));
    enter(&mut e, 0, Area::Header);
    let (start, end) = (at(false, 4), at(false, 5));
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    apply(&mut e, Command::SetSelection { range, caret });
    let author = "Rana".to_string();
    let revisions = e.undo.current().revision_entries().len();
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: " ".into(),
        },
    );
    assert_eq!(e.undo.current().revision_entries().len(), revisions);
    let out = part(&save(&mut e), HEADER);
    let kept = format!(
        "w:author=\"{author}\" w:date=\"2026-12-24T09:00:00Z\" w16du:dateUtc=\"2026-12-24T06:00:00Z\">"
    );
    assert!(out.matches(&kept).count() >= 2, "{out}");
}

/// A part with nothing in it yet.
#[test]
fn a_root_that_closes_itself_is_opened_for_the_text() {
    let empty = format!("<?xml version=\"1.0\"?>\n<w:hdr xmlns:w=\"{W}\"{OWN} />\n");
    let mut e = open(one_section(&empty, &acme("ftr")));
    assert_eq!(part(&save(&mut e), HEADER), empty);
    enter(&mut e, 0, Area::Header);
    type_at(&mut e, at(false, 0), "X");
    let out = part(&save(&mut e), HEADER);
    let start = format!("<?xml version=\"1.0\"?>\n<w:hdr xmlns:w=\"{W}\"{OWN}><w:p>");
    assert!(out.starts_with(&start), "{out}");
    assert!(out.ends_with("X</w:t></w:r></w:p></w:hdr>\n"), "{out}");
}

/// "Link to Previous" off: the section's own header is a copy of the part it
/// showed until then, and what its blocks use is bound as it is there.
#[test]
fn a_copied_header_has_the_root_of_the_one_it_is_a_copy_of() {
    let header = acme("hdr");
    let body = format!(
        "<w:p><w:pPr>{}</w:pPr><w:r><w:t>One</w:t></w:r></w:p>\
         <w:p><w:r><w:t>Two</w:t></w:r></w:p><w:sectPr/>",
        section("")
    );
    let (start, _) = header.split_once("\n  <!-- first").expect("a comment");
    let (_, end) = header.split_once("last -->\n").expect("a comment");
    for (page, source, copy) in [(1, "beta two", "betaX two"), (0, "betaX two", "beta two")] {
        let mut e = open(package(&body, &header, &acme("ftr")));
        enter(&mut e, 1, Area::Header);
        apply(&mut e, Command::SetHeaderFooterLink { linked: false });
        enter(&mut e, page, Area::Header);
        type_at(&mut e, at(false, 4), "X");
        let saved = save(&mut e);
        let want = header.replacen("beta two", source, 1);
        assert_eq!(part(&saved, HEADER), want, "typed on page {page}");
        let out = part(&saved, "word/header2.xml");
        assert!(out.starts_with(start) && out.ends_with(end), "{out}");
        assert!(out.contains(copy), "{out}");
        assert!(
            out.contains("acme:row=\"1\"") && out.contains("w14:glow"),
            "{out}"
        );
    }
}

/// A restored session whose package was lost has the tree alone.
#[test]
fn a_header_is_saved_without_the_package_it_came_from() {
    let snapshot = |e: &mut Engine| {
        let evt = apply(
            e,
            Command::Snapshot {
                seq: Some(1),
                detach_package: Some(true),
                known_package_hash: None,
                detach_parts: None,
            },
        );
        let Event::Snapshot { bytes, .. } = evt else {
            panic!("{evt:?}");
        };
        bytes
    };
    let mut e = open(one_section(&acme("hdr"), &acme("ftr")));
    let bytes = snapshot(&mut e);
    for typed in [false, true] {
        let mut back = assemble_engine(None, None);
        let evt = apply(
            &mut back,
            Command::Recover {
                snapshot: bytes.clone(),
                log_tail: vec![],
                renderer_downgrade: None,
                package: None,
            },
        );
        assert!(matches!(evt, Event::Recovered { .. }), "{evt:?}");
        load_font(&mut back);
        if typed {
            enter(&mut back, 0, Area::Header);
            type_at(&mut back, at(false, 4), "X");
        }
        let saved = save(&mut back);
        let doc = open(saved.clone()).undo.current().clone();
        let part_of = |rid: &String| {
            let rels = part(&saved, "word/_rels/document.xml.rels");
            let row = rels
                .split("<Relationship ")
                .find(|r| r.contains(&format!("\"{rid}\"")));
            let target = row
                .and_then(|r| r.split("Target=\"").nth(1))
                .expect("a row");
            part(
                &saved,
                &format!("word/{}", target.split('"').next().unwrap_or_default()),
            )
        };
        for rid in doc.headers.keys().chain(doc.footers.keys()) {
            let xml = part_of(rid);
            for own in [
                "xmlns:acme=\"urn:acme\"",
                "acme:key=\"7\"",
                "w14:paraId=",
                "acme:row=",
            ] {
                assert!(xml.contains(own), "typed {typed}, {own}: {xml}");
            }
            let ignored = xml.split("mc:Ignorable=\"").nth(1).expect("a list");
            assert!(ignored.starts_with("w14 w16du acme\""), "{xml}");
        }
        assert_eq!((doc.headers.len(), doc.footers.len()), (1, 1));
    }
}
