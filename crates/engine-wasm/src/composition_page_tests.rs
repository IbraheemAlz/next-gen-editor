//! Issues #132 / #633 — while an IME composes, the page is the page of its
//! commit: what stands in the paragraph (pictures, note numbers, text boxes),
//! what the text moves behind it (lines, columns, pages) and what it takes the
//! place of (paragraphs, cells). (The composed text used to be spliced into the
//! layout of its own paragraph: the pictures and numbers in it were gone until
//! the commit, and of a selection over several paragraphs nothing was.)

use super::*;
use crate::composition_style_tests::{document, paragraph, park};
use crate::geometry_window::PAGES_READ;
use crate::incremental_layout::tally;
use crate::incremental_layout_tests::place;
use crate::review_record_tests::{open, p, track};
use crate::story_tab_tests::apply as send;
use crate::tests::test_engine_with_doc;
use crate::varied_documents::{Rng, With, varied_document};
use bridge::HeaderFooterArea as Area;
use format_docx::test_fixtures as fixtures;
use layout::FloatBox;

const PAGE: &str = "<w:pgSz w:w=\"6000\" w:h=\"5000\"/>\
     <w:pgMar w:top=\"700\" w:right=\"700\" w:bottom=\"700\" w:left=\"700\" \
     w:header=\"300\" w:footer=\"300\" w:gutter=\"0\"/>";

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = send(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// `body` on small pages, with `section` in its section's properties.
fn small_pages(body: &str, section: &str) -> Engine {
    let sect = format!("<w:sectPr>{PAGE}{section}</w:sectPr>");
    open(&fixtures::settings_docx(body, &sect, "", ""))
}

fn select(e: &mut Engine, start: BridgeLogicalPos, end: BridgeLogicalPos) {
    let caret = end.clone();
    let range = BridgeLogicalRange { start, end };
    apply(e, Command::SetSelection { range, caret });
}

fn compose(e: &mut Engine, text: &str) -> Event {
    let text = text.to_string();
    let target_range = None;
    apply(e, Command::UpdateComposition { text, target_range })
}

fn begin(e: &mut Engine) -> Event {
    apply(e, Command::BeginComposition { at: None })
}

fn end(e: &mut Engine, commit: bool) -> Event {
    apply(e, Command::EndComposition { commit })
}

/// Everything that stands on the pages, one line of text for each: every glyph
/// with its place in the document and what hangs on it (a picture, a note, a
/// float), every line, paragraph, cell, float, note and band. Not: the
/// underline of composed text, and where a run was cut for it.
pub(crate) fn on_the_pages(pages: &[PageBox]) -> Vec<String> {
    let mut out = Vec::new();
    for page in pages {
        out.push(format!("page {:?} {}", page.size, page.page_number));
        blocks(&page.blocks, &mut out);
        for band in [&page.header, &page.footer].into_iter().flatten() {
            out.push("band".to_string());
            blocks(&band.blocks, &mut out);
        }
        for band in [&page.footnotes, &page.endnotes] {
            for note in &band.entries {
                let place = (note.id, note.origin, note.first_block_index);
                out.push(format!("note at {} {place:?}", band.y));
                blocks(&note.blocks, &mut out);
            }
        }
        floats(&page.floats, &mut out);
    }
    out
}

fn floats(of: &[FloatBox], out: &mut Vec<String>) {
    for f in of {
        let place = (f.origin, f.size, f.at, f.hidden, &f.wrap);
        out.push(format!("float {:?} {place:?}", f.rel_id));
        if let Some(frame) = f.text_box.as_deref() {
            blocks(&frame.blocks, out);
            floats(&frame.floats, out);
        }
    }
}

fn blocks(of: &[LayoutBlock], out: &mut Vec<String>) {
    for block in of {
        let p = match block {
            LayoutBlock::Paragraph(p) => p,
            LayoutBlock::Table(t) => {
                out.push(format!("table {:?} {:?}", t.origin, t.size));
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    out.push(format!("cell {:?} {:?}", cell.origin, cell.size));
                    blocks(&cell.content, out);
                }
                continue;
            }
        };
        let shape = (p.origin, p.size, p.direction, &p.borders, &p.shading);
        out.push(format!("paragraph {shape:?} {:?}", p.review_mark));
        if let Some(marker) = &p.marker {
            out.push(format!("marker {marker:?}"));
        }
        for l in &p.lines {
            let shape = (l.origin, l.baseline, l.height, l.width, l.hyphen);
            out.push(format!("line {shape:?}"));
            for r in &l.runs {
                /* Composed text is underlined, and the line under it ends
                before the blank a line was broken at. */
                let mut look = layout::TextAttrs {
                    underline: engine::UnderlineStyle::None,
                    ..r.attrs
                };
                look.fx.seam = false;
                look.fx.letters.blank = Default::default();
                let (font, start) = (&r.font, r.source_range.start);
                out.extend(r.glyphs.iter().map(|g| {
                    let mut g = g.clone();
                    g.cluster += start;
                    // A box's text stands in its frame (`floats`).
                    if let Some(b) = g.float.as_mut().and_then(|f| f.text_box.as_mut()) {
                        (b.story, b.key) = (Default::default(), 0);
                    }
                    format!("{g:?} {font:?} {look:?}")
                }));
            }
        }
    }
}

/// The pages as they are shown now: what an IME composes among them.
fn shown(e: &Engine) -> Vec<String> {
    let (pages, ..) = e.build_pages(e.scale(), true, None).expect("layout");
    on_the_pages(&pages)
}

#[track_caller]
fn same(composing: &[String], committed: &[String], what: &str) {
    let differs = composing.iter().zip(committed).position(|(a, b)| a != b);
    let at = differs.unwrap_or(composing.len().min(committed.len()));
    assert!(
        composing == committed,
        "{what}: {} and {} lines, from line {at}\ncomposing {:#?}\ncommitted {:#?}",
        composing.len(),
        committed.len(),
        composing.get(at),
        committed.get(at),
    );
}

/// Compose `text` where the selection is, letter by letter, and commit it:
/// nothing on the pages changes with the commit. Giving up instead brings
/// back the pages as they were, and nothing of it is an edit.
#[track_caller]
fn check(e: &mut Engine, text: &str, what: &str) {
    let (before, revision) = (shown(e), e.undo.revision());
    let ends = |e: &Engine| {
        e.selection
            .as_ref()
            .map(|s| (s.anchor.clone(), s.caret.clone()))
    };
    let selected = ends(e);
    begin(e);
    let stops = text.char_indices().map(|(i, c)| i + c.len_utf8());
    for stop in stops {
        compose(e, &text[..stop]);
    }
    let composing = shown(e);
    assert_ne!(before, composing, "{what}: nothing to see");
    end(e, false);
    same(&before, &shown(e), &format!("{what}, given up"));
    assert_eq!(e.undo.revision(), revision, "{what}: no edit");
    assert_eq!(ends(e), selected, "{what}: the selection is back");

    begin(e);
    compose(e, text);
    same(&composing, &shown(e), &format!("{what}, in one go"));
    let depth = e.undo.depth();
    end(e, true);
    same(&composing, &shown(e), what);
    assert_eq!(e.undo.depth(), depth + 1, "{what}: one undo step");
    apply(e, Command::Undo);
    same(&before, &shown(e), &format!("{what}, undone"));
    apply(e, Command::Redo);
}

#[test]
fn what_stands_in_the_paragraph_stays_while_composing() {
    for (place, mut e) in crate::picture_command_tests::every_place() {
        let picture = crate::picture_command_tests::the_picture(&mut e);
        let at = |offset| BridgeLogicalPos {
            path: picture.path.clone(),
            offset,
        };
        for (offset, side) in [(picture.at, "in front of"), (picture.at + 3, "behind")] {
            select(&mut e, at(offset), at(offset));
            check(
                &mut e,
                "\u{645}\u{631}",
                &format!("{place}: {side} a picture"),
            );
        }
    }

    let mut e = document(vec![paragraph("Some text with a note", None, None)]);
    let at = Some(bpos_top(0, 9));
    apply(&mut e, Command::InsertFootnote { at });
    check(&mut e, "The note", "in a note");
    apply(&mut e, Command::ExitHeaderFooter);
    for (offset, what) in [
        (4, "in front of a note's number"),
        (9 + 4, "right in front of one"),
        (9 + 4 + 2 + 3, "right behind one"),
    ] {
        park(&mut e, 0, offset);
        check(&mut e, "ab", what);
    }

    let mut e = document(vec![paragraph("Some text beside a box", None, None)]);
    let at = Some(bpos_top(0, 9));
    let (width_emu, height_emu) = (1_828_800, 914_400);
    apply(
        &mut e,
        Command::InsertTextBox {
            at,
            width_emu,
            height_emu,
        },
    );
    check(&mut e, "In the box", "in a text box");
    apply(&mut e, Command::ExitHeaderFooter);
    park(&mut e, 0, 4);
    check(&mut e, "body", "in the paragraph a text box hangs on");
}

#[test]
fn lines_columns_and_pages_behind_are_those_of_the_commit() {
    // A word more in a justified, hyphenated paragraph.
    let mut e = open(&fixtures::hyphenation_docx(true));
    let hyphens = |e: &Engine| {
        let lines = shown(e);
        lines.iter().filter(|l| l.contains(", Auto)")).count()
    };
    let hyphenated = hyphens(&e);
    assert!(hyphenated > 0);
    park(&mut e, 0, 3);
    begin(&mut e);
    compose(&mut e, "internationalisation");
    assert!(hyphens(&e) > 0, "words break at a hyphen while composing");
    end(&mut e, false);
    check(&mut e, "internationalisation ", "in hyphenated text");

    let sentence = "Every paragraph on these pages takes several lines of its narrow text. ";
    let body: String = (0..14).map(|_| p(&sentence.repeat(3))).collect();
    let mut e = small_pages(&body, "");
    let pages = |e: &Engine| e.build_pages(1.0, true, None).expect("layout").0.len();
    let before = pages(&e);
    park(&mut e, 1, 6);
    begin(&mut e);
    compose(&mut e, &"many words more ".repeat(60));
    assert!(pages(&e) > before, "the pages behind move while composing");
    end(&mut e, false);
    check(&mut e, &"some more words ".repeat(20), "the pages behind");

    let mut e = small_pages(&body, "<w:cols w:num=\"2\" w:space=\"300\"/>");
    park(&mut e, 2, 6);
    check(&mut e, &"in columns ".repeat(12), "in two columns");

    // A break in the paragraph stays one.
    let broken = "<w:p><w:r><w:t>front</w:t><w:br w:type=\"page\"/><w:t>behind</w:t></w:r></w:p>";
    let mut e = small_pages(broken, "");
    let before = pages(&e);
    park(&mut e, 0, 2);
    begin(&mut e);
    compose(&mut e, "xy");
    assert_eq!(pages(&e), before);
    end(&mut e, false);
    check(&mut e, "xy", "in front of a page break");
}

/// Issue #1055 — a paragraph that is laid out again with the numbers of its
/// pages: composed text moves them like typed text, and one more layout with
/// the new numbers is enough.
#[test]
fn page_numbers_in_the_text_are_those_of_the_commit() {
    let words = |n: usize| {
        let words = "words in front ".repeat(n);
        format!("<w:r><w:t xml:space=\"preserve\">{words}</w:t></w:r>")
    };
    let number = "<w:fldSimple w:instr=\"PAGE\"><w:r><w:t>99999</w:t></w:r></w:fldSimple>";
    let long = [words(30), number.into(), words(60), number.into(), words(9)].concat();
    let mut e = small_pages(&[p("first"), format!("<w:p>{long}</w:p>")].concat(), "");
    park(&mut e, 1, 5);
    begin(&mut e);
    for text in ["more", &"more text ".repeat(40)] {
        compose(&mut e, text);
        e.ensure_layout_snapshot(e.scale(), true, None)
            .expect("layout");
        let snap = e.layout_snapshot.borrow();
        let snap = snap.as_ref().expect("laid out");
        let notes = &snap.info.degradations;
        assert!(notes.is_empty(), "{notes:?}");
        same(&on_the_pages(&snap.pages), &shown(&e), "made from the last");
    }
    let composing = shown(&e);
    end(&mut e, true);
    same(&composing, &shown(&e), "in front of page numbers");
}

#[test]
fn what_the_composed_text_replaces_leaves_the_page() {
    let texts = ["The first one", "the second", "the third", "the last"];
    let list = || texts.iter().map(|t| paragraph(t, None, None)).collect();
    let paragraphs = |e: &Engine| {
        let lines = shown(e);
        lines.iter().filter(|l| l.starts_with("paragraph")).count()
    };
    for tracked in [false, true] {
        let mut e = document(list());
        track(&mut e, tracked);
        select(&mut e, bpos_top(0, 4), bpos_top(2, 3));
        let shows = paragraphs(&e);
        let Event::CompositionUpdated { at, replaces, .. } = begin(&mut e) else {
            panic!("a composition");
        };
        assert_eq!(at, bpos_top(0, 4));
        assert_eq!(replaces.map(|r| r.end), Some(bpos_top(2, 3)));
        // With the first letter? No: as soon as composing starts.
        assert_eq!(paragraphs(&e), if tracked { shows } else { shows - 2 });
        end(&mut e, false);
        assert_eq!(paragraphs(&e), shows);
        check(
            &mut e,
            "new",
            &format!("over three paragraphs, tracked: {tracked}"),
        );
    }

    // From the last word on, dragged upwards.
    let mut e = document(list());
    select(&mut e, bpos_top(3, 8), bpos_top(1, 0));
    check(&mut e, "\u{643}\u{62a}", "up to the end");

    // Cells: a rectangle, a whole table with the text around it.
    let cell = |row, col, offset| BridgeLogicalPos {
        path: BridgeBlockPath {
            steps: vec![
                BridgePathStep::Block { idx: 1 },
                BridgePathStep::Cell { row, col },
                BridgePathStep::Block { idx: 0 },
            ],
        },
        offset,
    };
    let filled = |tracked: bool| {
        let mut e = document(list());
        park(&mut e, 0, 13);
        apply(&mut e, Command::InsertTableAtCaret { rows: 3, cols: 3 });
        for i in 0..9 {
            let text = format!("cell {i}");
            apply(&mut e, Command::InsertText { at: None, text });
            if i < 8 {
                apply(&mut e, Command::TabKey { shift: false });
            }
        }
        track(&mut e, tracked);
        e
    };
    for tracked in [false, true] {
        for (from, to, what) in [
            (cell(0, 1, 0), cell(1, 2, 6), "a rectangle of cells"),
            (cell(1, 2, 6), cell(0, 0, 0), "one drawn from its end"),
            (cell(1, 1, 2), cell(1, 1, 4), "text in a cell"),
            (bpos_top(0, 4), cell(1, 1, 3), "text and half a table"),
            (
                bpos_top(0, 4),
                bpos_top(2, 5),
                "a table and the text around",
            ),
        ] {
            let mut e = filled(tracked);
            select(&mut e, from, to);
            check(&mut e, "new", &format!("over {what}, tracked: {tracked}"));
        }
    }

    // A click takes the selection away before the browser ends the composition.
    let mut e = filled(false);
    select(&mut e, cell(0, 1, 0), cell(1, 2, 6));
    begin(&mut e);
    compose(&mut e, "new");
    let composing = shown(&e);
    park(&mut e, 0, 1);
    same(&composing, &shown(&e), "after a click elsewhere");
    end(&mut e, true);
    same(&composing, &shown(&e), "committed after a click elsewhere");
}

#[test]
fn composing_in_a_story_a_view_and_a_form() {
    // A header with a field, on every page.
    let body: String = (0..6)
        .map(|_| p(&"Text on small pages. ".repeat(12)))
        .collect();
    let mut e = small_pages(&body, "");
    for area in [Area::Header, Area::Footer] {
        let enter = Command::EnterHeaderFooter {
            page: 0,
            area,
            slot: None,
        };
        apply(&mut e, enter);
        check(&mut e, "Page ", "in an empty band");
        let kind = bridge::FieldKind::Page;
        apply(&mut e, Command::InsertField { at: None, kind });
        check(&mut e, " of", "behind a page number");
        apply(&mut e, Command::ExitHeaderFooter);
    }

    // What the page does not show is not in the way.
    let mut e = document(vec![paragraph("One two three four", None, None)]);
    track(&mut e, true);
    select(&mut e, bpos_top(0, 4), bpos_top(0, 8));
    let by_word = false;
    let forward = true;
    apply(&mut e, Command::DeleteAtCaret { forward, by_word });
    let view = bridge::MarkupView::NoMarkup;
    apply(&mut e, Command::SetMarkupView { view });
    park(&mut e, 0, 8);
    let on_page = |e: &mut Engine| e.in_view(|e| shown(e));
    let before = on_page(&mut e);
    begin(&mut e);
    compose(&mut e, "2 ");
    let composing = on_page(&mut e);
    assert!(composing.len() > before.len());
    end(&mut e, true);
    same(&composing, &on_page(&mut e), "with the changes hidden");

    // Forms: into a field, over its empty places, over its first letters.
    let mut e = open(&fixtures::forms_protected_docx());
    let after = |e: &Engine, front: &str, block: u32| {
        let text = e.undo.current().paragraph_text(block).expect("text");
        (text.find(front).expect(front) + front.len()) as u32
    };
    let field = after(&e, "City: ", 2);
    park(&mut e, 2, field + 3);
    check(&mut e, "Riyadh", "into an empty form field");
    select(&mut e, bpos_top(2, field), bpos_top(2, field + 2));
    check(&mut e, "Al", "over the first letters of a form field");
    let control = after(&e, "Name: ", 1);
    select(&mut e, bpos_top(1, control), bpos_top(1, control + 4));
    check(&mut e, "My", "over the first word of a control");
    let text = e.undo.current().paragraph_text(1).expect("text");
    assert_eq!(text, "Name: My name here.");
}

/// Issue #922 — a letter an input method composes costs what a typed one does:
/// its own paragraph is laid out, on its own pages, however long the document.
#[test]
fn a_composed_letter_costs_what_a_typed_one_does() {
    let text = "many words that fill a line of the page ".repeat(12);
    let doc = DocumentTree::from_paragraphs((0..300).map(|_| text.clone()));
    let mut e = test_engine_with_doc(doc);
    e.lazy_layout.min_target_y = 1.0e9;
    let cost = |e: &mut Engine, cmd: Command| {
        let count = |e: &Engine| {
            let laid_out = e.layout_cache.borrow().observed().paragraph_misses;
            (laid_out, tally(), PAGES_READ.get())
        };
        let before = count(e);
        apply(e, cmd);
        e.ensure_layout_snapshot(e.scale(), true, e.band_target())
            .expect("a layout");
        let after = count(e);
        assert_eq!(after.1.lost, before.1.lost, "a rule is missing");
        let snap = e.layout_snapshot.borrow();
        let pages = snap.as_ref().expect("a layout").pages.len();
        assert!(pages > 40, "{pages}");
        (
            after.0 - before.0,
            after.1.fresh_pages - before.1.fresh_pages,
            after.2 - before.2,
        )
    };
    let update = |text: &str| Command::UpdateComposition {
        text: text.to_string(),
        target_range: None,
    };
    let start = bpos_top(150, 4);
    select(&mut e, start.clone(), start);
    cost(&mut e, Command::BeginComposition { at: None });
    cost(&mut e, Command::EndComposition { commit: false });
    let typed = cost(
        &mut e,
        Command::InsertText {
            at: None,
            text: "a".into(),
        },
    );
    assert_eq!(typed.0, 1, "a typed letter: its paragraph");
    assert!((1..=3).contains(&typed.1), "a typed letter: {typed:?}");
    cost(&mut e, Command::BeginComposition { at: None });
    for (cmd, what) in [
        (update("k"), "the first letter"),
        (update("ka"), "the second letter"),
        (update("k"), "a letter less"),
        (update("か"), "another word"),
        (Command::EndComposition { commit: true }, "the commit"),
    ] {
        let composed = cost(&mut e, cmd);
        assert!(composed.0 <= typed.0, "{what}: {composed:?}, {typed:?}");
        assert!(composed.1 <= typed.1 + 1, "{what}: {composed:?}, {typed:?}");
        assert!(composed.2 <= typed.2 + 2, "{what}: {composed:?}, {typed:?}");
    }
}

/// The carets of a composition: in front of the text, where the windows of an
/// input method open, and behind it, where the next letter goes.
#[test]
fn the_caret_goes_along_with_the_composed_text() {
    let mut e = document(vec![
        paragraph("Some text", None, None),
        paragraph("The second", None, None),
    ]);
    let caret = |evt: Event| match evt {
        Event::SelectionChanged { caret, .. } => caret,
        other => panic!("{other:?}"),
    };
    let carets = |evt: Event| match evt {
        Event::CompositionUpdated {
            caret,
            caret_behind,
            ..
        } => (caret, caret_behind),
        other => panic!("{other:?}"),
    };
    // Latin text runs to the right, Arabic text to the left.
    for (text, forward) in [("wide", true), ("\u{645}\u{643}\u{62a}\u{628}", false)] {
        park(&mut e, 0, 4);
        let at = caret(e.selection_changed());
        assert_eq!(carets(begin(&mut e)), (None, None), "nothing to show yet");
        let (front, behind) = carets(compose(&mut e, text));
        let (front, behind) = (front.expect("in front"), behind.expect("behind"));
        assert!((front.y, front.h) == (at.y, at.h) && front.y == behind.y);
        let committed = caret(end(&mut e, true));
        assert_eq!(behind, committed, "the caret of the commit: {text}");
        if forward {
            assert!((front.x - at.x).abs() < 0.01 && behind.x > front.x + 10.0);
        }
        apply(&mut e, Command::Undo);
    }

    // Over paragraphs the carets are on the page without them.
    select(&mut e, bpos_top(0, 4), bpos_top(1, 4));
    let (front, behind) = carets(begin(&mut e));
    assert!(front.is_some() && front == behind, "an empty place");
    let (_, behind) = carets(compose(&mut e, "x"));
    assert_eq!(behind, Some(caret(end(&mut e, true))));

    // A click elsewhere: the page draws the clicked caret.
    begin(&mut e);
    compose(&mut e, "abc");
    park(&mut e, 0, 1);
    assert_eq!(carets(compose(&mut e, "abcd")), (None, None));
    end(&mut e, false);
}

/// The screen reader and the model hear of composed text when it is committed.
#[test]
fn composed_text_is_no_text_of_the_document() {
    let mut e = document(vec![
        paragraph("Some text", None, None),
        paragraph("The second", None, None),
    ]);
    let _ = e.build_a11y_delta();
    select(&mut e, bpos_top(0, 4), bpos_top(1, 4));
    begin(&mut e);
    compose(&mut e, "half a wo");
    assert_eq!(e.build_a11y_delta(), Vec::new());
    assert_eq!(e.undo.current().to_plain_text(), "Some text\nThe second");
    end(&mut e, true);
    assert_eq!(e.undo.current().to_plain_text(), "Somehalf a wosecond");
    assert!(!e.build_a11y_delta().is_empty());
}

/// The same for any selection in any document: pictures and boxes with text
/// around them, notes, fields, tables in tables, columns, sections
/// (`SEEDS=100` on a release build after a change to what composes).
#[test]
fn any_composition_in_any_document_is_its_commit() {
    let seeds = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok());
    let texts = [
        "\u{645}\u{631}\u{62d}\u{628}\u{627}",
        "word",
        "two words",
        "\u{e9}",
        "12",
    ];
    let mut composed = 0;
    for seed in 0..seeds.unwrap_or(3) {
        let mut rng = Rng::new(seed);
        let doc = varied_document(&mut rng, 14, With::EVERYTHING);
        let mut e = tests::test_engine_with_doc(doc);
        for step in 0..6 {
            let doc = e.undo.current().clone();
            let from = place(&mut rng, &doc);
            let to = match rng.below(3) {
                0 => place(&mut rng, &doc),
                _ => from.clone(),
            };
            track(&mut e, rng.chance(25));
            select(&mut e, from, to);
            let text = *rng.pick(&texts);
            let what = format!("seed {seed}, step {step}, {text:?} over {:?}", e.selection);
            begin(&mut e);
            compose(&mut e, text);
            let composing = shown(&e);
            /* The pages painted last are the ones laid out in full. */
            {
                let snap = e.layout_snapshot.borrow();
                let painted = &snap.as_ref().expect("painted").pages;
                let painted = on_the_pages(painted);
                same(&painted, &composing[..painted.len()], &what);
            }
            if matches!(end(&mut e, true), Event::Error { .. }) {
                continue;
            }
            same(&composing, &shown(&e), &what);
            composed += 1;
        }
    }
    assert!(composed > 0);
}
