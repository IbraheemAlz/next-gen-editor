//! Issue #319 — the notes of a document count in the order a reader meets
//! them, each page from its header through its text to its footer, and a note
//! stands once, with its first reference. Not measured in Word, which offers no
//! note in a header or a footer.

use super::note_container_tests::{
    add_footnote, band, endnote_ref, footnote_ref, marks_in, note_story, para,
};
use super::story_tab_tests::apply;
use super::tests::test_engine_with_doc;
use super::*;
use engine::NoteKind::{Endnote, Footnote};

/// `"<text>"` and a reference to each of these notes: footnote `n`, or endnote
/// `n - 100`.
fn line(text: &str, notes: &[u32]) -> engine::Paragraph {
    let mut whole = text.to_owned();
    let mut refs = Vec::new();
    for note in notes {
        let kind = match note.checked_sub(100) {
            Some(id) => endnote_ref(id),
            None => footnote_ref(*note),
        };
        refs.push((whole.len() as u32, kind));
        whole.push('\u{FFFC}');
    }
    para(&whole, &refs)
}

/// A page for each of `pages`, referring to its notes.
fn document(pages: &[&[u32]]) -> DocumentTree {
    let mut d = DocumentTree::new();
    let last = pages.len() - 1;
    let page = |(i, notes): (usize, &&[u32])| {
        let mut p = line("Text", notes);
        if i < last {
            p.text.push('\u{000C}');
        }
        engine::Block::Paragraph(p)
    };
    d.blocks = pages.iter().enumerate().map(page).collect();
    for id in 1..=30 {
        add_footnote(&mut d, id, "Note.");
        let endnote = note_story(Endnote, id as i32, "Endnote.");
        d.endnote_stories.insert(id as i32, endnote);
    }
    d
}

/// A header or footer part that refers to `notes`.
fn part(d: &mut DocumentTree, header: bool, rid: &str, notes: &[u32]) -> Option<String> {
    let blocks = vec![engine::Block::Paragraph(line("Band", notes))];
    let parts = if header {
        &mut d.headers
    } else {
        &mut d.footers
    };
    parts.insert(rid.to_owned(), blocks);
    Some(rid.to_owned())
}

type Page = (Vec<(u32, String)>, Vec<String>);

/// Per page the notes at its foot, and the marks in its header, its text and
/// its footer.
fn shown(e: &Engine) -> Vec<Page> {
    let (pages, _, _, info) = e.build_pages(1.0, false, None).expect("layout");
    assert!(info.degradations.is_empty(), "{:?}", info.degradations);
    let marks = |page: &PageBox| {
        let of_band = |b: &Option<layout::HeaderFooterBox>| {
            b.as_ref().map(|b| marks_in(&b.blocks)).unwrap_or_default()
        };
        let text = [of_band(&page.header), marks_in(&page.blocks)].concat();
        [text, of_band(&page.footer)].concat()
    };
    pages.iter().map(|p| (band(p), marks(p))).collect()
}

fn page(notes: &[(u32, &str)], marks: &[&str]) -> Page {
    let notes = notes.iter().map(|(id, mark)| (*id, mark.to_string()));
    let marks = marks.iter().map(|m| m.to_string());
    (notes.collect(), marks.collect())
}

fn fingerprint(e: &Engine) -> u64 {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    layout::geometry_fingerprint(&pages)
}

#[test]
fn a_footers_note_counts_behind_the_text_of_its_page() {
    let mut d = document(&[&[1], &[2]]);
    d.body_section.footer_refs.default = part(&mut d, false, "rF", &[3]);
    let e = test_engine_with_doc(d);
    assert_eq!(
        shown(&e),
        [
            page(&[(1, "1"), (3, "2")], &["1", "2"]),
            page(&[(2, "3")], &["3", "2"]),
        ]
    );
    assert_eq!(fingerprint(&e), PINNED_FOOTER, "{:#x}", fingerprint(&e));
}

/// Issue #1288 — all of these moved with the numbers of the notes.
const PINNED_FOOTER: u64 = 0x319e3f502efa78ae;

/// The parts count on the first page that shows them: the first page's own,
/// the even pages' and the other pages'.
#[test]
fn each_header_counts_on_the_first_page_that_shows_it() {
    let mut d = document(&[&[1], &[2], &[3], &[]]);
    d.body_section.header_refs = engine::HeaderFooterRefs {
        first: part(&mut d, true, "rF", &[4]),
        default: part(&mut d, true, "rD", &[5]),
        even: part(&mut d, true, "rE", &[6]),
    };
    d.body_section.title_pg = true;
    d.settings.even_and_odd_headers = true;
    let e = test_engine_with_doc(d);
    assert_eq!(
        shown(&e),
        [
            page(&[(4, "1"), (1, "2")], &["1", "2"]),
            page(&[(6, "3"), (2, "4")], &["3", "4"]),
            page(&[(5, "5"), (3, "6")], &["5", "6"]),
            page(&[], &["3"]),
        ]
    );
    assert_eq!(fingerprint(&e), PINNED_ROLES, "{:#x}", fingerprint(&e));
}

const PINNED_ROLES: u64 = 0x2eef580e3c71de44;

/// Whatever refers to a note shows its one number, and it stands once: with
/// the header that names it first, or on the page of the first reference.
#[test]
fn a_note_referred_to_twice_stands_once() {
    let mut d = document(&[&[2, 1], &[1, 3]]);
    d.body_section.header_refs.default = part(&mut d, true, "rH", &[1]);
    let e = test_engine_with_doc(d);
    assert_eq!(
        shown(&e),
        [
            page(&[(1, "1"), (2, "2")], &["1", "2", "1"]),
            page(&[(3, "3")], &["1", "1", "3"]),
        ]
    );
    assert_eq!(fingerprint(&e), PINNED_BOTH, "{:#x}", fingerprint(&e));

    let e = test_engine_with_doc(document(&[&[1, 2], &[1, 3]]));
    assert_eq!(
        shown(&e),
        [
            page(&[(1, "1"), (2, "2")], &["1", "2"]),
            page(&[(3, "3")], &["1", "3"]),
        ]
    );
    assert_eq!(fingerprint(&e), PINNED_AGAIN, "{:#x}", fingerprint(&e));
}

const PINNED_BOTH: u64 = 0x5da5cdb959b9fa0b;
const PINNED_AGAIN: u64 = 0xd0a3430ff48e84e9;

/// A page two sections share has the header and the footer of the one at its
/// top, as in Word; the second section's begin on the next page.
#[test]
fn a_shared_page_has_the_notes_of_its_first_section() {
    let mut d = document(&[&[1], &[2], &[3]]);
    let mut first = d.body_section.clone();
    first.header_refs.default = part(&mut d, true, "rA", &[4]);
    first.footer_refs.default = part(&mut d, false, "rB", &[5]);
    d.body_section.header_refs.default = part(&mut d, true, "rC", &[6]);
    d.body_section.footer_refs.default = part(&mut d, false, "rD", &[7]);
    d.body_section.section_type = engine::SectionType::Continuous;
    let mut end = line("Text", &[1]);
    end.section_end = Some(Box::new(first));
    d.blocks.set(0, engine::Block::Paragraph(end));
    let e = test_engine_with_doc(d);
    assert_eq!(
        shown(&e),
        [
            page(
                &[(4, "1"), (1, "2"), (2, "3"), (5, "4")],
                &["1", "2", "3", "4"]
            ),
            page(&[(6, "5"), (3, "6"), (7, "7")], &["5", "6", "7"]),
        ]
    );
    assert_eq!(fingerprint(&e), PINNED_SHARED, "{:#x}", fingerprint(&e));
}

const PINNED_SHARED: u64 = 0x10f98453d087cf08;

/// Endnotes stand in the order of their numbers.
#[test]
fn endnotes_stand_in_the_order_they_count() {
    let mut d = document(&[&[101], &[103]]);
    d.body_section.footer_refs.default = part(&mut d, false, "rF", &[102]);
    let e = test_engine_with_doc(d);
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let notes = pages.iter().flat_map(|p| &p.endnotes.entries);
    let notes: Vec<_> = notes.map(|n| (n.id, n.marker.as_str())).collect();
    assert_eq!(notes, [(1, "i"), (2, "ii"), (3, "iii")]);
}

/// Numbered anew on each page, a header's note counts on the page it is on.
#[test]
fn numbered_anew_on_each_page_the_bands_count_with_it() {
    let mut d = document(&[&[1], &[2], &[3]]);
    d.body_section.header_refs.default = part(&mut d, true, "rH", &[4]);
    d.body_section.footer_refs.default = part(&mut d, false, "rF", &[5]);
    d.footnote_props.num_restart = Some(engine::NoteNumRestart::EachPage);
    let e = test_engine_with_doc(d);
    assert_eq!(
        shown(&e),
        [
            page(&[(4, "1"), (1, "2"), (5, "3")], &["1", "2", "3"]),
            page(&[(2, "1")], &["1", "1", "3"]),
            page(&[(3, "1")], &["1", "1", "3"]),
        ]
    );
}

/// What the screen reader, a copy and the web export say is what the pages
/// show. A header no page shows leads to no note.
#[test]
fn everything_beside_the_page_says_its_numbers() {
    let mut d = document(&[&[1, 101], &[2]]);
    d.body_section.footer_refs.default = part(&mut d, false, "rF", &[3, 102]);
    d.body_section.header_refs.first = part(&mut d, true, "rH", &[4]);
    let mut e = test_engine_with_doc(d);
    e.ensure_layout_snapshot(e.scale(), false, None)
        .expect("layout");

    fn told(nodes: &[A11yNode], out: &mut Vec<String>) {
        for node in nodes {
            match node {
                A11yNode::Paragraph(p) => {
                    let refs = p
                        .runs
                        .iter()
                        .filter_map(|r| Some((r.note_ref.as_ref()?, r)));
                    out.extend(refs.map(|(note, r)| format!("{} says {}", note.id, r.text)));
                }
                A11yNode::Story(s) => told(&s.nodes, out),
                A11yNode::Note(n) => out.push(format!("{} is {}", n.id, n.marker)),
                _ => {}
            }
        }
    }
    let mut mirror = Vec::new();
    told(&e.build_a11y_nodes(), &mut mirror);
    assert_eq!(
        mirror,
        [
            "footnote-1 says 1",
            "endnote-1 says i",
            "footnote-1 is 1",
            "footnote-2 says 3",
            "footnote-2 is 3",
            "footnote-3 says 2",
            "endnote-2 says ii",
            "footnote-3 is 2",
            "endnote-1 is i",
            "endnote-2 is ii",
        ]
    );

    apply(&mut e, Command::SelectAll);
    let copy = Command::GetSelectionAsClipboard {
        include_docx: Some(false),
    };
    let Event::ClipboardPayload { plain, .. } = apply(&mut e, copy) else {
        panic!("not copied");
    };
    assert_eq!(plain.replace('\u{000C}', ""), "Text[1][i]\nText[3]");

    let format = bridge::DocFormat::Html;
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocument { format }) else {
        panic!("not exported");
    };
    let html = String::from_utf8(bytes).expect("text");
    let places = ["footnote-1", "footnote-3", "footnote-2"]
        .map(|id| html.find(&format!("id=\"{id}\"><sup>")).expect(id));
    assert!(places.is_sorted(), "{html}");
}

/// The bands are laid out with the numbers of the last pages first. Whatever
/// was edited in between, the pages are those of the document as it is.
#[test]
fn an_edit_ends_where_a_fresh_layout_does() {
    let mut d = document(&[&[1], &[2, 101], &[3]]);
    d.body_section.header_refs.default = part(&mut d, true, "rH", &[4]);
    d.body_section.footer_refs.default = part(&mut d, false, "rF", &[5, 102]);
    for restart in [None, Some(engine::NoteNumRestart::EachPage)] {
        let mut d = d.clone();
        d.footnote_props.num_restart = restart;
        let mut e = test_engine_with_doc(d);
        let place = |block| bpos_top(block, 2);
        let edits: [&dyn Fn(&mut Engine); 7] = [
            &|_| {},
            &|e| drop(e.do_insert_note(bpos_top(0, 1), Footnote)),
            &|e| drop(e.do_exit_header_footer()),
            &|e| drop(e.do_insert_note(bpos_top(1, 1), Endnote)),
            &|e| drop(e.do_exit_header_footer()),
            &|e| drop(e.do_insert_text_interactive(place(0), "\u{000C}more ".into())),
            &|e| drop(e.do_undo()),
        ];
        for (i, edit) in edits.iter().enumerate() {
            edit(&mut e);
            let fresh = test_engine_with_doc(e.undo.current().clone());
            assert_eq!(shown(&e), shown(&fresh), "{restart:?}, edit {i}");
            assert_eq!(fingerprint(&e), fingerprint(&fresh), "{restart:?}, {i}");
        }
    }
}

/// How many layouts `f` takes.
fn layouts(e: &mut Engine, f: impl FnOnce(&mut Engine)) -> usize {
    let count = || note_numbers::LAYOUTS.with(std::cell::Cell::get);
    let before = count();
    f(e);
    e.ensure_layout_snapshot(e.scale(), false, None)
        .expect("layout");
    count() - before
}

/// Issue #236 — the last pages' numbers are the first guess: typing costs one
/// layout, only an edit that moves a number costs a second.
#[test]
fn typing_costs_one_layout() {
    let mut d = document(&[&[1, 2], &[3], &[4, 5]]);
    d.body_section.footer_refs.default = part(&mut d, false, "rF", &[6]);
    for restart in [None, Some(engine::NoteNumRestart::EachPage)] {
        let mut d = d.clone();
        d.footnote_props.num_restart = restart;
        let mut e = test_engine_with_doc(d);
        let forget = |e: &mut Engine| {
            e.invalidate_layout_snapshot();
            e.layout_cache.get_mut().note_numbers = None;
        };
        assert_eq!(layouts(&mut e, forget), 2, "{restart:?}: with no guess");
        for letter in ["a", "b", "c"] {
            let place = bpos_top(1, 1);
            let typed = |e: &mut Engine| drop(e.do_insert_text_interactive(place, letter.into()));
            assert_eq!(layouts(&mut e, typed), 1, "{restart:?}: {letter}");
        }
        let note = |e: &mut Engine| drop(e.do_insert_note(bpos_top(0, 1), Footnote));
        assert_eq!(layouts(&mut e, note), 2, "{restart:?}: a new note");
        /* Numbered through, the others stand in the order they had. */
        let without = if restart.is_some() { 2 } else { 1 };
        assert_eq!(layouts(&mut e, |e| drop(e.do_undo())), without);
        assert_eq!(layouts(&mut e, |e| e.invalidate_layout_snapshot()), 1);
        /* The file for print is made of the same pages. */
        let export = |e: &mut Engine| {
            e.build_pages(1.0, false, None).expect("layout");
        };
        assert_eq!(layouts(&mut e, export), 1);
    }
}

/// Issue #237 — pages laid out on the way down a document number their notes.
/// That is no edit; the mirror hears of these notes, and of no others.
#[test]
fn the_mirror_follows_the_pages_laid_out_later() {
    let ids: Vec<[u32; 1]> = (1..=30).map(|id| [id]).collect();
    let pages: Vec<&[u32]> = ids.iter().map(|id| &id[..]).collect();
    let mut d = document(&pages);
    d.footnote_props.num_restart = Some(engine::NoteNumRestart::EachPage);
    let mut e = test_engine_with_doc(d);
    let page = e.undo.current().body_section.geometry.height;
    let reach = |e: &Engine, pages: f32| {
        e.ensure_layout_snapshot(1.0, false, Some(pages * page))
            .expect("layout");
        let snapshot = e.layout_snapshot.borrow();
        let laid_out = &snapshot.as_ref().expect("a layout").pages;
        let notes = laid_out.iter().map(|p| p.footnotes.entries.len());
        notes.sum::<usize>()
    };
    let says = |e: &Engine| -> Vec<String> {
        let nodes = e.build_a11y_nodes();
        let notes = nodes.iter().filter_map(|n| match n {
            A11yNode::Note(n) => Some(n.marker.clone()),
            _ => None,
        });
        notes.collect()
    };
    let expected = |on_pages: usize| -> Vec<String> {
        let label = |i| if i < on_pages { 1 } else { i + 1 };
        (0..30).map(|i| label(i).to_string()).collect()
    };

    let first = reach(&e, 2.0);
    assert!((1..15).contains(&first), "{first}");
    e.build_a11y_delta();
    assert!(!e.note_numbers_moved());
    assert_eq!(says(&e), expected(first));

    let more = reach(&e, 15.0);
    assert!((first + 1..30).contains(&more), "{first} {more}");
    assert!(e.note_numbers_moved());
    let patches = e.build_a11y_delta();
    let updates = |p: &A11yPatch| matches!(p, A11yPatch::Update { .. });
    assert!(patches.iter().all(updates), "{patches:?}");
    /* A paragraph with its mark, and the note. */
    assert_eq!(patches.len(), 2 * (more - first));
    assert_eq!(says(&e), expected(more));
    assert!(!e.note_numbers_moved());

    reach(&e, 100.0);
    assert!(e.note_numbers_moved());
    e.build_a11y_delta();
    assert_eq!(says(&e), expected(30));
}
