//! Issue #1115 — the mark of a note looks as its run says, like any other
//! text: raised once however the file spells it, on the line where nothing
//! raises it, and the same in the text, in front of the note and in a PDF.

use super::cell_note_tests::{caret_at, insert, ok, typed};
use super::shared_page_tests::at_scale_1;
use super::*;
use engine::NoteKind;
use format_docx::test_fixtures::{note_separators, notes_docx};
use format_pdf::test_support::content_streams;

const KINDS: [NoteKind; 2] = [NoteKind::Footnote, NoteKind::Endnote];

/// Size and height above the line of a run.
type Look = (f32, f32);

/// Every mark in `blocks` with the text right behind it, in document order.
fn marks(blocks: &[LayoutBlock]) -> Vec<(Look, Option<Look>)> {
    let look = |r: &layout::VisualRun| (r.attrs.px_size, r.attrs.baseline_shift_px);
    let mut out = Vec::new();
    layout::boxes::for_each_paragraph_in_blocks(blocks, &mut |p| {
        let runs = || p.lines.iter().flat_map(|l| &l.runs);
        let is_mark = |r: &&layout::VisualRun| {
            let mut glyphs = r.glyphs.iter();
            glyphs.any(|g| g.inline_footnote_marker.is_some())
        };
        for mark in runs().filter(is_mark) {
            let next = runs().find(|r| r.source_range.start == mark.source_range.end);
            out.push((look(mark), next.map(look)));
        }
    });
    out
}

/// The marks in the text of the pages, and those in front of the notes.
fn shown(e: &Engine) -> [Vec<(Look, Option<Look>)>; 2] {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("pages");
    let text = pages.iter().flat_map(|p| marks(&p.blocks)).collect();
    let bands = pages.iter().flat_map(|p| [&p.footnotes, &p.endnotes]);
    let notes = bands.flat_map(|b| &b.entries);
    [text, notes.flat_map(|n| marks(&n.blocks)).collect()]
}

fn near(got: Look, want: Look, what: &str) {
    let close = (got.0 - want.0).abs() < 0.01 && (got.1 - want.1).abs() < 0.01;
    assert!(close, "{what}: {got:?}, not {want:?}");
}

/// Superscript of text of `size` points: 0.65 of it to the half point, its
/// top at the top of that text's line (Liberation Sans, whose line has its line
/// gap above the letters, issue #1288).
fn raised(size: f32) -> Look {
    let letter = layout::script_size(size, 0.65);
    (
        letter,
        size * (1921.0 / 2048.0) - letter * (1854.0 / 2048.0),
    )
}

/// Subscript of such text: as large, its foot at the foot of that text's line.
fn lowered(size: f32) -> Look {
    let letter = layout::script_size(size, 0.65);
    (letter, (letter - size) * (434.0 / 2048.0))
}

/// The `<w:rPr>` of a mark, and what it looks like there.
fn spellings() -> Vec<(String, Look)> {
    let superscript = "<w:vertAlign w:val=\"superscript\"/>";
    let subscript = "<w:vertAlign w:val=\"subscript\"/>";
    let baseline = "<w:vertAlign w:val=\"baseline\"/>";
    let sized = |half_points: u32, rest: &str| format!("<w:sz w:val=\"{half_points}\"/>{rest}");
    vec![
        (sized(24, superscript), raised(12.0)),
        (sized(40, superscript), raised(20.0)),
        (sized(24, subscript), lowered(12.0)),
        (sized(24, baseline), (12.0, 0.0)),
        (sized(24, ""), (12.0, 0.0)),
    ]
}

/// A mark in the text and in front of its note per spelling, an ordinary "x"
/// of the same formatting behind each, in both reading directions.
#[test]
fn a_mark_looks_like_text_of_its_formatting() {
    for (part, ppr) in [
        ("footnote", ""),
        ("endnote", ""),
        ("footnote", "<w:bidi/>"),
        ("endnote", "<w:bidi/>"),
    ] {
        let (mut body, mut notes) = (String::new(), note_separators(part, ""));
        for (i, (rpr, _)) in spellings().iter().enumerate() {
            let id = i + 1;
            let run = |inner: &str| format!("<w:r><w:rPr>{rpr}</w:rPr>{inner}</w:r>");
            let x = run("<w:t>x</w:t>");
            let reference = run(&format!("<w:{part}Reference w:id=\"{id}\"/>"));
            let number = run(&format!("<w:{part}Ref/>"));
            let paragraph = |mark: &str| {
                format!("<w:p><w:pPr>{ppr}</w:pPr>{mark}{x}<w:r><w:t> text</w:t></w:r></w:p>")
            };
            body += &paragraph(&reference);
            notes += &format!("<w:{part} w:id=\"{id}\">{}</w:{part}>", paragraph(&number));
        }
        body += "<w:sectPr/>";
        let (footnotes, endnotes) = match part {
            "footnote" => (notes.as_str(), ""),
            _ => ("", notes.as_str()),
        };
        let docx = notes_docx(&body, footnotes, endnotes, "", "");
        let doc = format_docx::read_docx(&docx).expect("read").document;
        for found in shown(&at_scale_1(doc)) {
            assert_eq!(found.len(), spellings().len(), "{part} {ppr}");
            for ((mark, x), (rpr, want)) in found.into_iter().zip(spellings()) {
                near(mark, want, &format!("{part} {ppr} {rpr}"));
                assert_eq!(Some(mark), x, "{part} {ppr} {rpr}");
            }
        }
    }
}

/// A document of 12 pt text "one two", its notes in a style of 10 pt.
fn at_twelve_points() -> Engine {
    let normal = "</w:pPr><w:rPr><w:sz w:val=\"24\"/><w:szCs w:val=\"24\"/></w:rPr></w:style>\
                  <w:style w:type=\"paragraph\" w:styleId=\"FootnoteText\">\
                  <w:name w:val=\"footnote text\"/><w:basedOn w:val=\"Normal\"/>\
                  <w:rPr><w:sz w:val=\"20\"/></w:rPr></w:style>\
                  <w:style w:type=\"paragraph\" w:styleId=\"EndnoteText\">\
                  <w:name w:val=\"endnote text\"/><w:basedOn w:val=\"Normal\"/>\
                  <w:rPr><w:sz w:val=\"20\"/></w:rPr></w:style>\
                  <w:style w:type=\"paragraph\" w:styleId=\"Last\">\
                  <w:name w:val=\"Last\"/><w:pPr>";
    let body = "<w:p><w:r><w:t>one two</w:t></w:r></w:p><w:sectPr/>";
    let docx = notes_docx(body, "", "", normal, "");
    at_scale_1(format_docx::read_docx(&docx).expect("read").document)
}

fn reopened(e: &mut Engine) -> Engine {
    let Event::DocumentSaved { bytes, .. } = ok(e, Command::SaveDocx) else {
        panic!("a saved file");
    };
    at_scale_1(format_docx::read_docx(&bytes).expect("reopen").document)
}

/// Insert Footnote in 12 pt text: the number is 7.8 pt, 6.5 pt in front of the
/// 10 pt note, now and in the file; the text typed behind it is plain.
#[test]
fn an_inserted_mark_is_word_s_superscript() {
    for kind in KINDS {
        let mut e = at_twelve_points();
        caret_at(&mut e, &bpos_top(0, 3));
        insert(&mut e, kind, "the note");
        typed(&mut e, "!");
        for e in [&reopened(&mut e), &e] {
            let [text, notes] = shown(e);
            assert_eq!((text.len(), notes.len()), (1, 1), "{kind:?}");
            near(text[0].0, raised(12.0), "in the text");
            near(notes[0].0, raised(10.0), "in front of the note");
            near(text[0].1.expect("the text behind"), (12.0, 0.0), "typed");
            near(notes[0].1.expect("the note"), (10.0, 0.0), "the note");
            let doc = e.undo.current();
            let p = doc.paragraph_at_path(&EngineBlockPath::top(0));
            let p = p.expect("the text");
            assert_eq!(p.text, "one\u{FFFC}! two");
            let style = p.style_at(3);
            assert_eq!(style.char_style.as_deref(), Some(kind.mark_style()));
            assert_eq!(style.vert_align, None, "the style raises it, once");
        }
    }
}

/// A mark whose run says nothing is saved like that when its paragraph is
/// edited: nothing is put into the file that the page does not show.
#[test]
fn an_edit_beside_a_plain_mark_adds_no_look_to_it() {
    let body = "<w:p><w:r><w:t>word</w:t></w:r><w:r><w:footnoteReference w:id=\"1\"/></w:r></w:p>\
                <w:sectPr/>";
    let notes = "<w:footnote w:id=\"1\"><w:p><w:r><w:footnoteRef/></w:r></w:p></w:footnote>";
    let docx = notes_docx(body, notes, "", "", "");
    let mut e = at_scale_1(format_docx::read_docx(&docx).expect("read").document);
    caret_at(&mut e, &bpos_top(0, 2));
    typed(&mut e, "!");
    for e in [&reopened(&mut e), &e] {
        near(shown(e)[0][0].0, (10.0, 0.0), "on the line");
        let doc = e.undo.current();
        let p = doc.paragraph_at_path(&EngineBlockPath::top(0));
        let p = p.expect("the text");
        assert_eq!(p.text, "wo!rd\u{FFFC}");
        assert_eq!(p.style_at(5), engine::SpanStyle::default());
    }
}

fn superscript_button(e: &mut Engine) {
    let toggle = Command::ToggleFormatting {
        attr: bridge::FormattingToggle::Superscript,
        underline_style: None,
    };
    ok(e, toggle);
}

/// The Superscript button takes a selected mark down to the line and back.
#[test]
fn the_superscript_button_lowers_and_raises_a_mark() {
    let mut e = at_twelve_points();
    caret_at(&mut e, &bpos_top(0, 3));
    insert(&mut e, NoteKind::Footnote, "the note");
    let range = BridgeLogicalRange {
        start: bpos_top(0, 3),
        end: bpos_top(0, 6),
    };
    let caret = range.end.clone();
    ok(&mut e, Command::SetSelection { range, caret });
    for want in [(12.0, 0.0), raised(12.0)] {
        superscript_button(&mut e);
        near(shown(&e)[0][0].0, want, "the button");
    }
}

/// The run around `inner` in a part of the package `docx`.
fn run_around(docx: &[u8], part: &str, inner: &str) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name(part).expect("the part");
    std::io::Read::read_to_string(&mut part, &mut xml).expect("utf-8");
    let at = xml.find(inner).expect("the mark");
    let from = xml[..at].rfind("<w:r>").expect("its run");
    let len = xml[from..].find("</w:r>").expect("the run's end");
    xml[from..from + len].to_owned()
}

/// A note behind text whose style raises it and that a person put back on the
/// line: that text says so, its mark must not, or Word shows a plain "1" there.
/// Behind text that nothing raises (typed "m", a raised "2", the button off
/// again, " end here") the button leaves nothing to say (issue #1199).
#[test]
fn a_mark_behind_text_with_superscript_switched_off_is_raised_in_the_file() {
    let raising = "</w:pPr><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr></w:style>\
                   <w:style w:type=\"paragraph\" w:styleId=\"Last\">\
                   <w:name w:val=\"Last\"/><w:pPr>";
    let empty = notes_docx("<w:p/><w:sectPr/>", "", "", raising, "");
    let raising = || format_docx::read_docx(&empty).expect("read").document;
    let plain = || DocumentTree::from_text("");
    let kinds = || KINDS.into_iter().zip(["footnote", "endnote"]);
    let on_the_line = Some(engine::VertAlign::Baseline);
    let cases = kinds()
        .map(|kind| (kind, plain(), None))
        .chain(kinds().map(|kind| (kind, raising(), on_the_line)));
    for ((kind, part), doc, says) in cases {
        let mut e = at_scale_1(doc);
        caret_at(&mut e, &bpos_top(0, 0));
        if says.is_some() {
            superscript_button(&mut e);
        }
        typed(&mut e, "m");
        superscript_button(&mut e);
        typed(&mut e, "2");
        superscript_button(&mut e);
        typed(&mut e, " end here");
        insert(&mut e, kind, "the note");
        let doc = e.undo.current();
        let p = doc.paragraph_at_path(&EngineBlockPath::top(0));
        let before = p.expect("the text").style_at(5);
        assert_eq!(before.vert_align, says);

        let Event::DocumentSaved { bytes, .. } = ok(&mut e, Command::SaveDocx) else {
            panic!("a saved file");
        };
        let style = format!("<w:rStyle w:val=\"{}\"/>", kind.mark_style());
        for (name, mark) in [
            (
                "word/document.xml".to_owned(),
                format!("<w:{part}Reference "),
            ),
            (format!("word/{part}s.xml"), format!("<w:{part}Ref/>")),
        ] {
            let run = run_around(&bytes, &name, &mark);
            assert!(run.contains(&style), "{run}");
            assert!(!run.contains("vertAlign"), "{run}");
        }
        let again = at_scale_1(format_docx::read_docx(&bytes).expect("reopen").document);
        for e in [&again, &e] {
            let [text, notes] = shown(e);
            for (mark, next) in [text[0], notes[0]] {
                assert!(mark.1 > 0.0, "{kind:?}: {mark:?} beside {next:?}");
            }
        }
        let defined = &again.undo.current().char_styles[kind.mark_style()];
        assert_eq!(defined.name, format!("{part} reference"));
        let look = defined.run.vert_align;
        assert_eq!(look, Some(engine::VertAlign::Superscript));
    }
}

/// The sizes the text of a PDF is set in, in tenths of a point.
fn sizes_in(pdf: &[u8]) -> Vec<i32> {
    let mut out: Vec<i32> = Vec::new();
    for stream in content_streams(pdf) {
        let text = String::from_utf8_lossy(&stream).into_owned();
        let words: Vec<&str> = text.split_whitespace().collect();
        let sizes = words.windows(2).filter(|w| w[1] == "Tf");
        let sizes = sizes.filter_map(|w| w[0].parse::<f32>().ok());
        out.extend(sizes.map(|pt| (pt * 10.0).round() as i32));
    }
    out.sort_unstable();
    out.dedup();
    out
}

#[test]
fn a_pdf_has_the_marks_in_the_same_size() {
    let mut e = at_twelve_points();
    caret_at(&mut e, &bpos_top(0, 3));
    insert(&mut e, NoteKind::Footnote, "the note");
    let conformance = PdfConformance::Plain;
    let Event::PdfExported { bytes, .. } = ok(
        &mut e,
        Command::ExportPdf {
            conformance,
            page_background: None,
        },
    ) else {
        panic!("a PDF");
    };
    assert_eq!(sizes_in(&bytes), [65, 80, 100, 120]);
}

/// Issue #1191 — a key takes the text beside the number of a note, never the
/// number: from behind, from in front, by words, in review mode. A selection
/// over it does take it, as in Word.
/// Issue #1191 — Ctrl+A is the text behind the number, and what is typed over
/// a note looks like its text, never like the number.
#[test]
fn a_note_written_anew_keeps_its_number() {
    let note = |e: &Engine, kind: NoteKind| {
        let body = &e.undo.current().note_stories(kind)[&1].body;
        body[0].as_paragraph().expect("text").clone()
    };
    for kind in KINDS {
        for (whole, after) in [(true, "\u{FFFC} new"), (false, "new")] {
            let mut e = at_scale_1(DocumentTree::from_text("text"));
            caret_at(&mut e, &bpos_top(0, 4));
            insert(&mut e, kind, "the note");
            ok(&mut e, Command::GoToNote);
            let before = note(&e, kind);
            assert_eq!(before.text, "\u{FFFC} the note");
            let steps = e.undo.current_step();
            if whole {
                ok(&mut e, Command::SelectAll);
            } else {
                /* Over the number: it goes, as in Word. */
                let (start, end) = (bpos_top(0, 0), bpos_top(0, before.text.len() as u32));
                let caret = end.clone();
                let range = BridgeLogicalRange { start, end };
                ok(&mut e, Command::SetSelection { range, caret });
            }
            typed(&mut e, "new");
            let now = note(&e, kind);
            assert_eq!(now.text, after);
            assert_eq!(now.style_at(now.text.len() as u32 - 1), before.style_at(5));
            assert_eq!(now.mark_style, before.mark_style);
            ok(&mut e, Command::Undo);
            assert_eq!(e.undo.current_step(), steps, "one step");
            assert_eq!(note(&e, kind).text, before.text);
        }
    }
}

/// The text begins behind the number and one space; a note without a number is
/// selected whole.
#[test]
fn the_text_of_a_note_begins_behind_its_number() {
    let mut p = engine::Paragraph {
        text: "the note".into(),
        ..Default::default()
    };
    assert_eq!(p.note_text_start(), 0);
    let number = |at| engine::InlineObject {
        at,
        kind: engine::InlineKind::NoteSelfRef {
            kind: NoteKind::Footnote,
        },
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    };
    for (text, at, start) in [
        ("\u{FFFC}the note", 0, 3),
        ("\u{FFFC}\tthe note", 0, 4),
        ("\u{FFFC}  the note", 0, 4),
        (" \u{FFFC} the note", 1, 5),
        ("\u{FFFC}", 0, 3),
        ("see \u{FFFC} the note", 4, 0),
    ] {
        p.text = text.into();
        p.inline_objects = vec![number(at)];
        assert_eq!(p.note_text_start(), start, "{text:?}");
    }
}

#[test]
fn a_delete_key_leaves_the_number_of_a_note() {
    let note = |e: &Engine, kind: NoteKind| {
        let body = &e.undo.current().note_stories(kind)[&1].body;
        body[0].as_paragraph().expect("text").text.clone()
    };
    let number = '\u{FFFC}';
    for kind in KINDS {
        for by_word in [false, true] {
            let mut e = at_scale_1(DocumentTree::from_text("text"));
            caret_at(&mut e, &bpos_top(0, 4));
            insert(&mut e, kind, "ab");
            ok(&mut e, Command::GoToNote);
            let text = note(&e, kind);
            assert!(text.starts_with(number) && text.ends_with("ab"), "{text:?}");
            let key = |e: &mut Engine, forward: bool| {
                ok(e, Command::DeleteAtCaret { forward, by_word });
            };

            caret_at(&mut e, &bpos_top(0, text.len() as u32));
            for _ in 0..5 {
                key(&mut e, false);
            }
            assert_eq!(note(&e, kind), number.to_string(), "{kind:?} {by_word}");
            let steps = e.undo.current_step();
            key(&mut e, false);
            assert_eq!(e.undo.current_step(), steps, "a key that does nothing");

            /* In front of it: a letter goes, the number stays. */
            typed(&mut e, "behind");
            caret_at(&mut e, &bpos_top(0, 0));
            typed(&mut e, "x");
            assert_eq!(note(&e, kind), format!("x{number}behind"));
            key(&mut e, true);
            assert_eq!(note(&e, kind), format!("x{number}behind"));
            caret_at(&mut e, &bpos_top(0, 0));
            key(&mut e, true);
            key(&mut e, true);
            assert_eq!(note(&e, kind), format!("{number}behind"));

            let (start, end) = (bpos_top(0, 0), bpos_top(0, 9));
            let (range, caret) = (
                BridgeLogicalRange {
                    start,
                    end: end.clone(),
                },
                end,
            );
            ok(&mut e, Command::SetSelection { range, caret });
            key(&mut e, false);
            assert_eq!(note(&e, kind), "");
        }
    }
}
