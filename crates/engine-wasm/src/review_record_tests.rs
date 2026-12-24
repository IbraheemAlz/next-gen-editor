//! What review mode records of a command, and what a decision makes of the
//! record. ONE harness for every command that is recorded: the change is
//! listed and survives save and reopen, Reject gives back the very package
//! the document came from, Accept what the command writes without review
//! mode, and the edit is one undo step.

use super::*;
use crate::story_tab_tests::{apply, engine_with};
use bridge::HeaderFooterArea;
use format_docx::test_fixtures as fixtures;
use std::collections::BTreeMap;

pub(super) type Parts = BTreeMap<String, String>;

pub(super) const A4: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
     <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
     w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>";

/// A paragraph of one run.
pub(super) fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

/// A paragraph whose mark somebody struck.
pub(super) fn struck_mark(text: &str) -> String {
    let mark = "<w:pPr><w:rPr><w:del w:id=\"7\" w:author=\"Reader\" \
                w:date=\"2026-12-24T10:00:00Z\"/></w:rPr></w:pPr>";
    p(text).replacen("<w:p>", &format!("<w:p>{mark}"), 1)
}

/// Three paragraphs, the middle one in several runs.
pub(super) fn letter() -> Vec<u8> {
    let body = format!(
        "{}<w:p w:rsidR=\"00A1\"><w:pPr><w:jc w:val=\"center\"/></w:pPr>\
         <w:r w:rsidRPr=\"00B2\"><w:rPr><w:b/></w:rPr><w:t>Bold</w:t></w:r>\
         <w:r><w:t xml:space=\"preserve\"> and plain text</w:t></w:r></w:p>{}",
        p("The first paragraph."),
        p("The last one.")
    );
    fixtures::settings_docx(&body, A4, "", "")
}

pub(super) fn parts(zip: &[u8]) -> Parts {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).expect("zip");
    (0..archive.len())
        .map(|i| {
            let mut entry = archive.by_index(i).expect("entry");
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("read");
            let text = String::from_utf8_lossy(&bytes).into_owned();
            (entry.name().to_string(), text)
        })
        .collect()
}

pub(super) fn open(source: &[u8]) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    let bytes = source.to_vec();
    let evt = apply(&mut e, Command::LoadDocx { bytes });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

pub(super) fn save(e: &mut Engine) -> Vec<u8> {
    match apply(e, Command::SaveDocx) {
        Event::DocumentSaved { bytes, notes, .. } => {
            assert!(notes.is_empty(), "{notes:?}");
            bytes
        }
        other => panic!("not saved: {other:?}"),
    }
}

pub(super) fn track(e: &mut Engine, enabled: bool) {
    let evt = apply(e, Command::ToggleTrackChanges { enabled });
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

/// Every part of `a` and `b`, compared; the first difference in full.
#[track_caller]
pub(super) fn assert_same_package(a: &Parts, b: &Parts, what: &str) {
    let names = |p: &Parts| p.keys().cloned().collect::<Vec<_>>();
    assert_eq!(names(a), names(b), "{what}: the parts");
    for (name, bytes) in a {
        let other = &b[name];
        if bytes == other {
            continue;
        }
        let at = bytes
            .char_indices()
            .zip(other.chars())
            .find(|((_, x), y)| x != y)
            .map_or(bytes.len().min(other.len()), |((i, _), _)| i);
        let show = |s: &str| -> String {
            let from = (0..=at.saturating_sub(200))
                .rev()
                .find(|i| s.is_char_boundary(*i));
            s[from.unwrap_or(0)..].chars().take(700).collect()
        };
        panic!(
            "{what}: {name}\n  was {}\n  is  {}",
            show(bytes),
            show(other)
        );
    }
}

/// `xml` without the hidden bookmarks a cross-reference or a list of contents
/// puts around the text it repeats: nobody sees them, no record can say them,
/// and Word leaves them too.
fn without_reference_marks(mut xml: String) -> String {
    while let Some(i) = xml
        .find(" w:name=\"_Ref")
        .or_else(|| xml.find(" w:name=\"_Toc"))
    {
        let start = xml[..i].rfind('<').expect("a start tag");
        let end = i + xml[i..].find("/>").expect("an end") + "/>".len();
        let id = xml[start..end].split("w:id=\"").nth(1).expect("an id");
        let id = id.split('"').next().expect("an id").to_owned();
        xml.replace_range(start..end, "");
        xml = xml.replacen(&format!("<w:bookmarkEnd w:id=\"{id}\"/>"), "", 1);
    }
    xml
}

/// `xml` without what a save spells anew for an unchanged document: the cut an
/// insertion left between two halves of a run, the root's bindings and
/// `xml:space`; and [`without_reference_marks`].
fn plain_spelling(xml: &str) -> String {
    const END: &str = "</w:r>";
    let root = ["<w:document ", "<w:hdr ", "<w:ftr "];
    let body = root
        .iter()
        .find_map(|root| xml.find(root))
        .map_or(0, |i| i + xml[i..].find('>').expect("a root start tag") + 1);
    let mut out = xml[body..].replace(" xml:space=\"preserve\"", "");
    out = without_reference_marks(out);
    let mut from = 0;
    while let Some(i) = out[from..].find(END).map(|i| from + i) {
        from = i + END.len();
        let start = out[..i].rfind("<w:r>").max(out[..i].rfind("<w:r "));
        let Some(start) = start else { continue };
        let tag = start + out[start..i].find('>').expect("a start tag") + 1;
        let head = match out[tag..i].starts_with("<w:rPr>") {
            true => tag + out[tag..i].find("</w:rPr>").expect("an end tag") + "</w:rPr>".len(),
            false => tag,
        };
        if out[from..].starts_with(&out[start..head])
            && !out[from + (head - start)..].starts_with("<w:rPr>")
        {
            out.replace_range(i..from + (head - start), "");
            from = start;
        }
    }
    out.replace("</w:t><w:t>", "")
}

/// `parts` without the style definitions that came after `before` and that
/// nothing names: a rejected list leaves "List Paragraph" behind, unseen.
pub(super) fn without_unused_styles(mut parts: Parts, before: &Parts) -> Parts {
    const STYLES: &str = "word/styles.xml";
    let unused = |parts: &Parts| {
        let definitions = parts.get(STYLES)?.split_inclusive("</w:style>");
        let mut definitions = definitions.filter_map(|s| Some(&s[s.find("<w:style ")?..]));
        let unused = definitions.find(|style| {
            let id = style
                .split("w:styleId=\"")
                .nth(1)
                .and_then(|s| s.split('"').next());
            let named = format!("w:val=\"{}\"", id.expect("an id"));
            /* The two halves of a linked style name each other. */
            let link = format!("<w:link {named}");
            let count = |xml: &str| xml.matches(&named).count() - xml.matches(&link).count();
            /* The default style speaks for every paragraph that names none. */
            let shows = style.contains("w:default=")
                && (style.contains("<w:pPr") || style.contains("<w:rPr"));
            !before.get(STYLES).is_some_and(|b| b.contains(style))
                && !shows
                && parts.values().map(|xml| count(xml)).sum::<usize>() == count(style)
        });
        unused.map(str::to_owned)
    };
    while let Some(style) = unused(&parts) {
        let styles = parts.get_mut(STYLES).expect("the part it was found in");
        *styles = styles.replacen(&style, "", 1);
    }
    parts
}

/// The main part and every header and footer read the same in `a` and `b`.
#[track_caller]
pub(super) fn assert_reads_the_same(a: &Parts, b: &Parts, what: &str) {
    for (name, xml) in a {
        let read = ["word/document", "word/header", "word/footer", "word/styles"];
        if read.iter().any(|r| name.starts_with(r)) {
            assert_eq!(plain_spelling(xml), plain_spelling(&b[name]), "{what}");
        }
    }
}

fn records(e: &Engine) -> usize {
    e.undo.stored().revision_entries().len()
}

fn run(e: &mut Engine, edit: &dyn Fn(&mut Engine)) {
    edit(e);
    if e.story_active() {
        apply(e, Command::ExitHeaderFooter);
    }
}

/// The whole life of one recorded edit.
#[track_caller]
pub(super) fn check(source: &[u8], edit: &dyn Fn(&mut Engine)) {
    check_rejected(source, edit, assert_same_package);
}

/// [`check`] of an edit that is `as_before` once it is rejected.
#[track_caller]
pub(super) fn check_rejected(
    source: &[u8],
    edit: &dyn Fn(&mut Engine),
    as_before: fn(&Parts, &Parts, &str),
) {
    let mut plain = open(source);
    let before = parts(&save(&mut plain));
    run(&mut plain, edit);
    let untracked = parts(&save(&mut plain));
    let untracked_text = plain.undo.stored().to_plain_text();
    assert_ne!(before, untracked, "the edit changes the document");

    let mut e = open(source);
    track(&mut e, true);
    let steps = e.undo.revision();
    run(&mut e, edit);
    assert_ne!(e.undo.revision(), steps, "the edit is a step");
    track(&mut e, false);
    let made = records(&e);
    assert!(made > 0, "the edit is recorded");
    let recorded = save(&mut e);
    let recorded_parts = parts(&recorded);
    assert_ne!(before, recorded_parts);

    let decide = |e: &mut Engine, accept: bool| {
        let cmd = match accept {
            true => Command::AcceptAllRevisions,
            false => Command::RejectAllRevisions,
        };
        let evt = apply(e, cmd);
        assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
        assert_eq!(records(e), 0, "nothing is left to decide");
    };
    let undo = |e: &mut Engine| apply(e, Command::Undo);

    decide(&mut e, false);
    let rejected = without_unused_styles(parts(&save(&mut e)), &before);
    as_before(&before, &rejected, "rejected");
    undo(&mut e);
    assert_eq!(records(&e), made);
    decide(&mut e, true);
    assert_eq!(e.undo.stored().to_plain_text(), untracked_text, "accepted");
    let kept = parts(&save(&mut e));
    assert_same_package(&untracked, &kept, "accepted");
    undo(&mut e);
    undo(&mut e);
    let undone = parts(&save(&mut e));
    assert_same_package(&before, &undone, "undone in one step");
    assert!(!e.undo.can_undo(), "one step");

    let mut again = open(&recorded);
    assert_eq!(records(&again), made, "reopened with its changes");
    let resaved = parts(&save(&mut again));
    assert_same_package(&recorded_parts, &resaved, "saved again");
    decide(&mut again, false);
    let rejected = without_unused_styles(parts(&save(&mut again)), &before);
    assert_reads_the_same(&before, &rejected, "reopened and rejected");
    undo(&mut again);
    decide(&mut again, true);
    let kept = parts(&save(&mut again));
    assert_reads_the_same(&untracked, &kept, "reopened and accepted");
    assert_eq!(again.undo.stored().to_plain_text(), untracked_text);
}

/// The caret at `offset` of top-level paragraph `block`.
pub(super) fn caret(e: &mut Engine, block: u32, offset: u32) -> BridgeLogicalPos {
    let at = bpos_top(block, offset);
    apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at.clone(),
        },
    );
    at
}

#[track_caller]
pub(super) fn done(evt: Event) {
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
}

#[test]
fn a_note_is_recorded_with_its_reference() {
    for endnote in [false, true] {
        check(&letter(), &|e| {
            let at = caret(e, 1, 8);
            done(apply(
                e,
                match endnote {
                    true => Command::InsertEndnote { at: Some(at) },
                    false => Command::InsertFootnote { at: Some(at) },
                },
            ));
        });
    }
    /* A document that has notes: their part keeps its bytes. It has no
    styles: the part Footnote Text brought stays (#1069). */
    let source = include_bytes!("../../format-docx/tests/fixtures/footnotes_endnotes.docx");
    let add = |e: &mut Engine| {
        let at = caret(e, 0, 2);
        done(apply(e, Command::InsertFootnote { at: Some(at) }));
    };
    check_rejected(source, &add, |was, is, what| {
        let names_parts = |name: &str| name.ends_with(".rels") || name.starts_with("[Content");
        for (name, bytes) in was.iter().filter(|(name, _)| !names_parts(name)) {
            assert_eq!(bytes, &is[name], "{what}: {name}");
        }
    });
}

#[test]
fn a_text_box_is_recorded() {
    check(&letter(), &|e| {
        let at = caret(e, 0, 4);
        let (width_emu, height_emu) = (1_828_800, 914_400);
        done(apply(
            e,
            Command::InsertTextBox {
                at: Some(at),
                width_emu,
                height_emu,
            },
        ));
    });
}

#[test]
fn a_field_is_recorded_in_the_body_and_in_a_header() {
    for kind in [bridge::FieldKind::Page, bridge::FieldKind::Author] {
        check(&letter(), &|e| {
            let at = caret(e, 1, 2);
            done(apply(e, Command::InsertField { at: Some(at), kind }));
        });
    }
    let source = fixtures::page_margins_docx(1440, 1440, 2, 0);
    check(&source, &|e| {
        let area = HeaderFooterArea::Header;
        let (page, slot) = (0, None);
        done(apply(e, Command::EnterHeaderFooter { page, area, slot }));
        let at = caret(e, 1, 3);
        let kind = bridge::FieldKind::Page;
        done(apply(e, Command::InsertField { at: Some(at), kind }));
    });
}

/// A page break is two paragraph marks and a break (issue #1041): the run it
/// cut stays in two halves when they go, as for an Enter taken back.
#[test]
fn a_page_break_is_recorded() {
    let edit = |e: &mut Engine| {
        let at = caret(e, 1, 9);
        done(apply(e, Command::InsertPageBreak { at: Some(at) }));
    };
    check_rejected(&letter(), &edit, assert_reads_the_same);
}

#[test]
fn a_new_paragraph_is_recorded() {
    let id = "<w:p xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
              w14:paraId=\"1A2B3C4D\"><w:r><w:t>With an id.</w:t></w:r></w:p>";
    let known = fixtures::settings_docx(&format!("{id}{}", p("last")), A4, "", "");
    let places = [(0, 9), (1, 0), (1, 2), (1, 4), (1, 9), (1, 19), (2, 0)];
    let places = places.map(|(block, offset)| (letter(), block, offset));
    let known = [0, 4, 11].map(|offset| (known.clone(), 0, offset));
    for (source, block, offset) in places.into_iter().chain(known) {
        check(&source, &|e| {
            caret(e, block, offset);
            done(apply(e, Command::SplitParagraph { at: None }));
        });
    }
}
