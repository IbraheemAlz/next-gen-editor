//! Issue #894 — the link of a picture itself: read with the address its part
//! gives it, written back into the drawing, never an element around the run.

use super::first_paragraph;
use crate::opc::archive::read_docx;
use crate::save_docx;
use crate::test_fixtures::{
    PICTURE_LINKS, linked_picture_run, linked_pictures_docx, linked_pictures_package,
};
use engine::{Block, DocumentTree, Hyperlink, Paragraph, Revision, RevisionKind};
use std::collections::BTreeMap;
use std::io::{Cursor, Read};

/// The text parts of a package.
fn parts(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    (0..zip.len())
        .filter_map(|i| {
            let mut f = zip.by_index(i).expect("entry");
            let mut s = String::new();
            f.read_to_string(&mut s).ok()?;
            Some((f.name().to_owned(), s))
        })
        .collect()
}

/// The paragraph of each of [`PICTURE_LINKS`].
fn paragraphs(doc: &DocumentTree) -> Vec<Paragraph> {
    let body: Vec<Block> = doc.blocks.iter().cloned().collect();
    let header = &doc.headers["rId7"];
    [&body[..1], &body[1..], &body[2..], &body[3..], header]
        .map(|blocks| first_paragraph(blocks).clone())
        .into()
}

/// `doc` with `edit` applied to each of [`paragraphs`].
fn edited(doc: &DocumentTree, edit: &dyn Fn(&mut Paragraph)) -> DocumentTree {
    let change = |p: &mut Paragraph| {
        edit(p);
        p.dirty = true;
    };
    let mut header = doc.headers["rId7"].clone();
    change(header[0].as_paragraph_mut().expect("paragraph"));
    let mut out = doc.with_updated_header_part("rId7", header);
    let mut body: Vec<Block> = out.blocks.iter().cloned().collect();
    for block in &mut body[..4] {
        match block {
            Block::Paragraph(p) => change(p),
            Block::Table(t) => {
                t.dirty = true;
                let cell = &mut t.rows[0].cells[0];
                change(cell.blocks[0].as_paragraph_mut().expect("paragraph"));
            }
        }
    }
    out.blocks = body.into_iter().collect();
    out
}

fn addresses(doc: &DocumentTree) -> Vec<String> {
    paragraphs(doc)
        .iter()
        .flat_map(Paragraph::links)
        .map(|l| l.address)
        .collect()
}

fn type_behind(p: &mut Paragraph) {
    let end = p.text.len() as u32;
    p.splice_text(end, 0, "!");
}

fn own(p: &mut Paragraph) -> &mut Hyperlink {
    let own = p.hyperlinks.iter_mut().find(|h| h.in_drawing);
    own.expect("the picture's own link")
}

#[test]
fn a_picture_has_the_address_its_part_gives_it() {
    let src = linked_pictures_docx();
    let doc = read_docx(&src).expect("read").document;
    assert_eq!(addresses(&doc), PICTURE_LINKS);
    for p in paragraphs(&doc) {
        assert_eq!(p.links()[0].tooltip.as_deref(), Some("Tips & tricks"));
        assert!(own(&mut p.clone()).in_drawing);
    }
    assert_same_parts(&save_docx(&doc).expect("save"), &src);
}

fn assert_same_parts(saved: &[u8], src: &[u8]) {
    let (saved, src) = (parts(saved), parts(src));
    assert_eq!(saved, src);
}

/// An edit beside the picture keeps its drawing byte for byte, and every
/// relationship.
#[test]
fn an_edit_beside_it_changes_nothing_of_the_link() {
    let src = linked_pictures_docx();
    let doc = read_docx(&src).expect("read").document;
    let saved = save_docx(&edited(&doc, &type_behind)).expect("save");
    let (before, after) = (parts(&src), parts(&saved));
    for (name, xml) in &before {
        if name.ends_with(".rels") || name.starts_with('[') {
            assert_eq!(&after[name], xml, "{name}");
        }
    }
    for (row, float, part) in [
        ("rId10", false, "word/document.xml"),
        ("rId11", true, "word/document.xml"),
        ("rId12", false, "word/document.xml"),
        ("rId13", false, "word/document.xml"),
        ("rId10", false, "word/header1.xml"),
    ] {
        assert!(after[part].contains(&linked_picture_run(row, float)));
        assert!(after[part].contains('!'), "{part} was regenerated");
        assert!(!after[part].contains("<w:hyperlink"), "{part}");
    }
}

/// A new address is a new row of the part, named where the drawing named the
/// old one; to a place in the document it is no address outside of it.
#[test]
fn a_new_address_is_named_in_the_drawing() {
    let src = linked_pictures_docx();
    let doc = read_docx(&src).expect("read").document;
    for (address, mode) in [
        ("https://new.example/?x=1&y=2", " TargetMode=\"External\""),
        ("#Place", ""),
    ] {
        let changed = edited(&doc, &|p| own(p).target = address.into());
        let saved = save_docx(&changed).expect("save");
        let after = parts(&saved);
        for part in ["document", "header1"] {
            let rels = &after[&format!("word/_rels/{part}.xml.rels")];
            let row = format!("Target=\"{}\"{mode}/>", address.replace('&', "&amp;"));
            assert_eq!(rels.matches(&row).count(), 1, "{part}: {rels}");
            let id = rels[..rels.find(&row).expect("the row")]
                .rsplit("Id=\"")
                .next()
                .and_then(|rest| rest.split('"').next())
                .expect("an id");
            let xml = &after[&format!("word/{part}.xml")];
            let pictures = xml.matches("<w:drawing>").count();
            let click = format!("<a:hlinkClick r:id=\"{id}\"");
            assert_eq!(xml.matches(&click).count(), 2 * pictures, "{part}: {xml}");
            let click = format!("{click} tooltip=\"Tips &amp; tricks\"/>");
            assert_eq!(xml.matches(&click).count(), pictures, "{part}: {xml}");
        }
        let back = read_docx(&saved).expect("reopen").document;
        assert_eq!(addresses(&back), [address; 5]);
        assert_same_parts(&save_docx(&back).expect("save again"), &saved);
    }
}

/// Only the elements go: the drawing is the one of a picture without a link.
#[test]
fn a_removed_link_leaves_the_drawing() {
    let doc = read_docx(&linked_pictures_docx()).expect("read").document;
    let mut without = doc.clone();
    for (path, at) in [(0u32, 8u32), (1, 0), (2, 3)] {
        let target = engine::RangeTarget {
            path: engine::BlockPath::top(path),
            lo: at,
            hi: at + 3,
            mark: false,
        };
        let scope = without.link_scope(None, &[target]).expect("a picture");
        let (next, _) = without.try_remove_links(&scope, None).expect("a link");
        without = next;
    }
    let saved = save_docx(&without).expect("save");
    let xml = &parts(&saved)["word/document.xml"];
    /* `<a:hlinkClick>` is all that is missing. */
    let plain = |float| linked_picture_run("", float);
    assert_eq!(xml.matches(&plain(false)).count(), 2, "{xml}");
    assert_eq!(xml.matches(&plain(true)).count(), 1, "{xml}");
    let back = read_docx(&saved).expect("reopen").document;
    assert_eq!(addresses(&back), PICTURE_LINKS[3..]);
}

/// A recovery that lost the package has none of its relationships: an
/// untouched picture gets a row for its link too, and none is left naming a
/// row that is not there.
#[test]
fn a_save_without_the_package_declares_the_link() {
    let mut doc = read_docx(&linked_pictures_docx()).expect("read").document;
    doc.source_package = None;
    let saved = save_docx(&doc).expect("save");
    let after = parts(&saved);
    let (xml, rels) = (
        &after["word/document.xml"],
        &after["word/_rels/document.xml.rels"],
    );
    let ids: Vec<&str> = (xml.split("<a:hlinkClick r:id=\"").skip(1))
        .map(|rest| rest.split('"').next().expect("an id"))
        .collect();
    assert_eq!(ids.len(), 8, "{xml}");
    for id in ids {
        assert!(rels.contains(&format!("Id=\"{id}\"")), "{id}: {rels}");
    }
    let back = read_docx(&saved).expect("reopen").document;
    let body: Vec<Block> = back.blocks.iter().cloned().collect();
    for (i, address) in PICTURE_LINKS[..4].iter().enumerate() {
        let links = first_paragraph(&body[i..]).links();
        assert_eq!(links.len(), 1);
        assert_eq!(links[0].address, *address);
    }
}

/// An id nothing declares is no link, and stays in the file as it came.
#[test]
fn an_id_without_a_row_is_no_link() {
    let run = linked_picture_run("rId99", false);
    let body = format!("<w:p>{run}</w:p>");
    let doc = read_docx(&linked_pictures_package(&body))
        .expect("read")
        .document;
    let mut out = doc.clone();
    let p = out.blocks[0].as_paragraph_mut().expect("paragraph");
    assert_eq!(p.hyperlinks, []);
    type_behind(p);
    p.dirty = true;
    let saved = save_docx(&out).expect("save");
    assert!(parts(&saved)["word/document.xml"].contains(&run));
}

/// The link of an object is no element of the paragraph: a tracked change and
/// a field around it stay whole.
#[test]
fn nothing_around_the_picture_is_cut() {
    let run = linked_picture_run("rId10", false);
    let field = |kind: &str| format!("<w:r><w:fldChar w:fldCharType=\"{kind}\"/></w:r>");
    let body = format!(
        "<w:p><w:r><w:t>ab</w:t></w:r>{}<w:r><w:instrText> QUOTE x </w:instrText></w:r>{}{run}\
         <w:r><w:t>cd</w:t></w:r>{}</w:p>",
        field("begin"),
        field("separate"),
        field("end"),
    );
    let mut doc = read_docx(&linked_pictures_package(&body))
        .expect("read")
        .document;
    let p = doc.blocks[0].as_paragraph_mut().expect("paragraph");
    assert_eq!(p.text, "ab\u{FFFC}cd");
    p.revisions.push(Revision {
        id: Some(3),
        kind: RevisionKind::Insert,
        start: 0,
        end: 7,
        author: "A".into(),
        date: "2026-12-24T00:00:00Z".into(),
        prev_attrs: None,
        move_name: None,
    });
    p.dirty = true;
    let xml = &parts(&save_docx(&doc).expect("save"))["word/document.xml"];
    assert_eq!(xml.matches("<w:ins ").count(), 1, "{xml}");
    assert!(xml.contains(&run), "{xml}");
}

/// A picture in a link that has one of its own too, as Word writes a linked
/// picture beside linked text: one link, the one around it.
#[test]
fn a_link_around_the_picture_wins() {
    let run = linked_picture_run("rId11", false);
    let body = format!(
        "<w:p><w:hyperlink r:id=\"rId10\"><w:r><w:t xml:space=\"preserve\">see </w:t></w:r>{run}\
         </w:hyperlink></w:p>"
    );
    let doc = read_docx(&linked_pictures_package(&body))
        .expect("read")
        .document;
    let p = doc.blocks[0].as_paragraph().expect("paragraph");
    let links = p.links();
    assert_eq!(links.len(), 1);
    assert_eq!((links[0].start, links[0].end), (0, 7));
    assert_eq!(links[0].address, PICTURE_LINKS[0]);

    /* An edit of the text keeps both, one of the address leaves one. */
    let mut typed = doc.clone();
    let p = typed.blocks[0].as_paragraph_mut().expect("paragraph");
    type_behind(p);
    p.dirty = true;
    let xml = &parts(&save_docx(&typed).expect("save"))["word/document.xml"];
    assert!(xml.contains(&run) && xml.contains("<w:hyperlink r:id=\"rId10\">"));
    let caret = engine::LogicalPos::new(engine::BlockPath::top(0), 2);
    let scope = doc.link_scope(Some(&caret), &[]).expect("the link");
    let edit = engine::LinkEdit {
        address: Some("https://new.example/"),
        ..Default::default()
    };
    let (changed, _) = doc.try_set_link(&scope, edit, None).expect("a change");
    let saved = save_docx(&changed).expect("save");
    let xml = &parts(&saved)["word/document.xml"];
    assert!(xml.contains(&linked_picture_run("", false)), "{xml}");
    let back = read_docx(&saved).expect("reopen").document;
    let links = back.blocks[0].as_paragraph().expect("paragraph").links();
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].address, "https://new.example/");
}
