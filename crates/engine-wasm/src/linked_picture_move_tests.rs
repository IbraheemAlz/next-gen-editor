//! Issue #1236 — a picture that is only linked is cut and pasted in its
//! document with its link: the part it then stands in says where the file is.
//! What others get of a copy never holds the address, and no other document
//! takes one from the clipboard.

use super::review_record_tests::{assert_same_package, caret, done, open, parts, save, track};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{PictureNotPasted, PictureSkipReason};
use format_docx::test_fixtures::{EXTERNAL_PICTURES, external_pictures_docx};

const BODY: &str = "document.xml";
const HEADER: &str = "header1.xml";
/// "Before ", the picture, " after".
const IN_LINE: u32 = 0;
/// The picture, and "Beside".
const FLOATING: u32 = 1;
/// One whose file is in the document as well.
const IN_FILE_TOO: u32 = 2;
const GROUP: u32 = 4;
const VML: u32 = 5;
const PHOTO: &str = "Linked picture: My photo.png";

struct Copy {
    html: String,
    own: String,
}

/// A copy of `[from, to)` of a paragraph. No address is in what others get;
/// the page keeps one beside it.
fn copy(e: &mut Engine, block: u32, (from, to): (u32, u32)) -> Copy {
    let caret = bpos_top(block, to);
    let range = BridgeLogicalRange {
        start: bpos_top(block, from),
        end: caret.clone(),
    };
    done(apply(e, Command::SetSelection { range, caret }));
    let include_docx = Some(false);
    let Event::ClipboardPayload {
        plain,
        html,
        own_html,
        ..
    } = apply(e, Command::GetSelectionAsClipboard { include_docx })
    else {
        panic!("a copy");
    };
    let own = own_html.expect("the page keeps what stays behind");
    assert_eq!(addresses(&format!("{plain}{html}")), 0, "{html}");
    assert!(addresses(&own) > 0);
    Copy { html, own }
}

/// How many of the addresses the packages in `html` say; its text says none.
fn addresses(html: &str) -> usize {
    for address in &EXTERNAL_PICTURES[..2] {
        assert!(!html.contains(address.split('?').next().unwrap()), "{html}");
    }
    let packed = html.split("data-nge-object=\"").skip(1);
    let packed = packed.filter_map(|rest| engine::base64::decode(rest.split('"').next()?));
    let packed = packed.filter(|bytes| !bytes.is_empty());
    let said: String = packed.flat_map(|zip| parts(&zip).into_values()).collect();
    let is_in = |address: &&&str| said.contains(&target(address));
    EXTERNAL_PICTURES.iter().filter(is_in).count()
}

/// The address as a relationship says it.
fn target(address: &str) -> String {
    format!("Target=\"{}\"", address.replace('&', "&amp;"))
}

fn cut(e: &mut Engine, block: u32, at: (u32, u32)) -> Copy {
    let copy = copy(e, block, at);
    let (forward, by_word) = (false, false);
    done(apply(e, Command::DeleteAtCaret { forward, by_word }));
    copy
}

/// What a paste of `html` leaves out.
fn paste(e: &mut Engine, block: u32, at: u32, html: &str) -> Vec<PictureNotPasted> {
    caret(e, block, at);
    let evt = apply(
        e,
        Command::PasteHtml {
            html: html.into(),
            media: Vec::new(),
        },
    );
    let Event::SelectionChanged {
        pictures_not_pasted,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    e.check_invariants_for_fuzzing().expect("invariants");
    pictures_not_pasted
}

fn into_header(e: &mut Engine) {
    let area = bridge::HeaderFooterArea::Header;
    let (page, slot) = (0, None);
    done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
}

fn undo(e: &mut Engine) {
    done(apply(e, Command::Undo));
}

/// The ids under which `part` of a save links to the picture at `address`, and
/// how many places in it name one of them.
fn links(
    package: &std::collections::BTreeMap<String, String>,
    part: &str,
    address: &str,
) -> (usize, usize) {
    let rels = &package[&format!("word/_rels/{part}.rels")];
    let target = target(address);
    let rows = rels.split("<Relationship ").filter(|r| r.contains(&target));
    let ids: Vec<&str> = rows
        .map(|row| {
            assert!(row.contains("TargetMode=\"External\""), "{row}");
            row.split("Id=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap()
        })
        .collect();
    let xml = &package[&format!("word/{part}")];
    assert!(!xml.contains("=\"/word/"), "{xml}");
    let named = |id: &&str| xml.matches(&format!("=\"{id}\"")).count();
    (ids.len(), ids.iter().map(named).sum())
}

/// The words of the first linked picture of a story.
fn shown(blocks: &engine::Vector<engine::Block>, block: usize) -> Option<String> {
    let p = blocks[block].as_paragraph().expect("text");
    p.inline_objects.iter().find_map(|o| o.external_picture())
}

fn reopened(bytes: &[u8]) -> DocumentTree {
    format_docx::read_docx(bytes).expect("reads").document
}

#[test]
fn it_moves_to_another_paragraph_with_its_link() {
    let mut e = open(&external_pictures_docx());
    let before = parts(&save(&mut e));
    let own = cut(&mut e, IN_LINE, (7, 10)).own;
    assert_eq!(shown(&e.undo.current().blocks, 0), None);
    assert_eq!(paste(&mut e, FLOATING, 9, &own), []);
    let [disk, web, _] = EXTERNAL_PICTURES;
    for doc in [e.undo.stored().clone(), reopened(&save(&mut e))] {
        let p = doc.blocks[1].as_paragraph().expect("text");
        let said: Vec<_> = p
            .inline_objects
            .iter()
            .map(|o| o.external_picture())
            .collect();
        assert_eq!(
            said,
            [Some("Linked picture: logo.png".into()), Some(PHOTO.into())]
        );
    }
    let after = parts(&save(&mut e));
    for address in [disk, web] {
        assert_eq!(links(&after, BODY, address), links(&before, BODY, address));
    }
    undo(&mut e);
    undo(&mut e);
    assert_eq!(parts(&save(&mut e)), before);
}

/// Every part has ids of its own: "rId10" is one file in the body and another
/// one in the header.
#[test]
fn another_part_gets_a_row_for_it() {
    let [disk, _, head] = EXTERNAL_PICTURES;
    let mut e = open(&external_pictures_docx());
    let own = cut(&mut e, IN_LINE, (7, 10)).own;
    into_header(&mut e);
    let theirs = copy(&mut e, 0, (0, 3)).own;
    assert_eq!(paste(&mut e, 0, 3, &own), []);
    done(apply(&mut e, Command::ExitHeaderFooter));
    assert_eq!(paste(&mut e, IN_LINE, 7, &theirs), []);
    let bytes = save(&mut e);
    let after = parts(&bytes);
    assert_eq!(links(&after, HEADER, head), (1, 1));
    assert_eq!(links(&after, HEADER, disk), (1, 1));
    assert_eq!(links(&after, BODY, head), (1, 1));
    let doc = reopened(&bytes);
    let header = doc.headers.values().next().expect("a header");
    let objects = &header[0].as_paragraph().expect("text").inline_objects;
    let said: Vec<_> = objects.iter().map(|o| o.external_picture()).collect();
    let header_png = Some("Linked picture: header.png".to_string());
    assert_eq!(said, [header_png.clone(), Some(PHOTO.into())]);
    assert_eq!(shown(&doc.blocks, 0), header_png);
}

/// Pasted twice, and what was pasted is copied again before a save.
#[test]
fn a_copy_of_a_copy_keeps_it_too() {
    let mut e = open(&external_pictures_docx());
    let [disk, ..] = EXTERNAL_PICTURES;
    let (rows, named) = links(&parts(&save(&mut e)), BODY, disk);
    let own = copy(&mut e, IN_LINE, (7, 10)).own;
    assert_eq!(paste(&mut e, IN_LINE, 0, &own), []);
    let again = copy(&mut e, IN_LINE, (0, 3)).own;
    into_header(&mut e);
    assert_eq!(paste(&mut e, 0, 3, &again), []);
    let after = parts(&save(&mut e));
    assert_eq!(links(&after, BODY, disk), (rows, named + 1));
    assert_eq!(links(&after, HEADER, disk), (1, 1));
}

/// The other ways a picture is linked: beside its own file, in a group, in
/// VML, floating.
#[test]
fn every_linked_picture_keeps_its_link() {
    let [disk, web, _] = EXTERNAL_PICTURES;
    for (block, address) in [
        (IN_FILE_TOO, disk),
        (GROUP, web),
        (VML, web),
        (FLOATING, web),
    ] {
        let mut e = open(&external_pictures_docx());
        let (rows, named) = links(&parts(&save(&mut e)), BODY, address);
        let own = copy(&mut e, block, (0, 3)).own;
        assert_eq!(paste(&mut e, IN_LINE, 0, &own), []);
        let bytes = save(&mut e);
        let after = links(&parts(&bytes), BODY, address);
        assert_eq!(after, (rows, named + 1), "paragraph {block}");
        let doc = reopened(&bytes);
        let look = |block: usize| {
            let object = &doc.blocks[block]
                .as_paragraph()
                .expect("text")
                .inline_objects[0];
            (object.external_picture(), object.anchor.is_some())
        };
        assert_eq!(look(0), look(block as usize), "paragraph {block}");
    }
}

/// In review mode the picture that was cut is still there, struck. Accepted the
/// file is the one of a move without it, rejected the one there was: the header
/// has no row for the picture any more.
#[test]
fn review_mode_records_the_move() {
    let source = external_pictures_docx();
    for in_header in [false, true] {
        let edit = |e: &mut Engine| {
            let own = cut(e, IN_LINE, (7, 10)).own;
            if in_header {
                into_header(e);
                assert_eq!(paste(e, 0, 3, &own), []);
                done(apply(e, Command::ExitHeaderFooter));
            } else {
                assert_eq!(paste(e, FLOATING, 9, &own), []);
            }
        };
        let mut plain = open(&source);
        let before = parts(&save(&mut plain));
        edit(&mut plain);
        let moved = parts(&save(&mut plain));

        let mut e = open(&source);
        track(&mut e, true);
        edit(&mut e);
        track(&mut e, false);
        let place = if in_header { HEADER } else { BODY };
        let [disk, ..] = EXTERNAL_PICTURES;
        let (_, there) = links(&before, place, disk);
        let (_, now) = links(&parts(&save(&mut e)), place, disk);
        assert_eq!(now, there + 1, "{place}");
        done(apply(&mut e, Command::RejectAllRevisions));
        assert_same_package(&before, &parts(&save(&mut e)), "rejected");
        undo(&mut e);
        done(apply(&mut e, Command::AcceptAllRevisions));
        assert_same_package(&moved, &parts(&save(&mut e)), "accepted");
    }
}

/// The page keeps a copy also while another document is opened: that one has
/// no such link, and a page from elsewhere could have written this one.
#[test]
fn another_document_gets_its_words_and_no_address() {
    let mut e = open(&external_pictures_docx());
    let all = copy(&mut e, IN_LINE, (0, 16));
    let mut other = engine_with(DocumentTree::from_text(""));
    for html in [&all.html, &all.own] {
        let one = PictureNotPasted {
            reason: PictureSkipReason::LinkedFile,
            count: 1,
        };
        assert_eq!(paste(&mut other, 0, 0, html), [one]);
        let doc = other.undo.current().clone();
        let p = doc.blocks[0].as_paragraph().expect("text");
        assert_eq!(p.text, format!("Before {PHOTO} after"));
        assert!(p.inline_objects.is_empty());
        let saved = parts(&save(&mut other));
        assert!(saved.values().all(|xml| !xml.contains("writer")));
        undo(&mut other);
    }
}
