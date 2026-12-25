//! Issue #852 — the text a command brings in is stored as Word stores it: its
//! right-to-left runs say so (`<w:rtl/>`), whatever command it was and
//! whatever story it went to, in the command's own undo step. The rule is
//! tested in `text_pipeline` (`typed_marks_tests`), the door in `engine`
//! (`run_direction_tests`); here real `Command`s go through both.

use super::*;

const A: &str = "\u{0646}\u{0635}"; // نص

fn top(idx: u32) -> BridgeBlockPath {
    BridgeBlockPath::top(idx)
}

fn pos(idx: u32, offset: usize) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: top(idx),
        offset: offset as u32,
    }
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// `@` in `text` is an Arabic word, here and in every helper below.
fn insert(text: &str) -> Command {
    Command::InsertText {
        at: None,
        text: text.replace('@', A),
    }
}

/// `text` a key at a time.
fn keys(e: &mut Engine, text: &str) {
    for c in text.replace('@', A).chars() {
        ok(e, insert(c.encode_utf8(&mut [0; 4])));
    }
}

fn select(from: BridgeLogicalPos, to: BridgeLogicalPos) -> Command {
    Command::SetSelection {
        range: BridgeLogicalRange {
            start: from,
            end: to.clone(),
        },
        caret: to,
    }
}

fn new_document() -> Engine {
    let mut e = Engine::new_headless(DocumentTree::from_text(""));
    ok(&mut e, select(pos(0, 0), pos(0, 0)));
    e
}

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::new());
    let evt = e.apply_sync(Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn saved(e: &mut Engine) -> Vec<u8> {
    match e.apply_sync(Command::SaveDocx) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("SaveDocx answered {other:?}"),
    }
}

fn document_xml(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut part = zip.by_name("word/document.xml").expect("document.xml");
    let mut out = String::new();
    std::io::Read::read_to_string(&mut part, &mut out).expect("utf-8");
    out
}

/// The text of a paragraph, `[...]` around what its runs mark right-to-left.
fn runs(p: &engine::Paragraph) -> String {
    let mut out = String::new();
    let mut open = false;
    for (at, c) in p.text.char_indices() {
        let marked = p.style_at(at as u32).rtl == Some(true);
        if marked != open {
            out.push(if marked { '[' } else { ']' });
            open = marked;
        }
        out.push(c);
    }
    if open {
        out.push(']');
    }
    out.replace(A, "@")
}

/// [`runs`] of the paragraph the caret is in, in whatever story.
fn here(e: &Engine) -> String {
    let path = &e.selection.as_ref().expect("a caret").caret.path;
    let path = bridge_to_engine_path(path.clone());
    let story = e.story_doc();
    let tree = story.as_ref().unwrap_or(e.undo.current());
    runs(tree.paragraph_at_path(&path).expect("a paragraph"))
}

fn body(e: &Engine) -> Vec<String> {
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(e.undo.current().blocks.iter(), &mut |_, p| {
        out.push(runs(p));
    });
    out
}

/// The lines of the first page as they stand on it, left to right.
fn screen(e: &Engine) -> Vec<String> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let doc = e.undo.current();
    let line = |text: &str, line: &layout::LineBox| -> String {
        let run = |r: &layout::VisualRun| {
            let text = &text[r.source_range.start as usize..r.source_range.end as usize];
            match r.direction {
                ShapingDirection::Rtl => text.chars().rev().collect(),
                ShapingDirection::Ltr => text.to_string(),
            }
        };
        line.runs.iter().map(run).collect()
    };
    let blocks = pages[0].blocks.iter().filter_map(|b| b.as_paragraph());
    blocks
        .zip(0..)
        .flat_map(|(p, i)| {
            let text = doc.nth_paragraph(i).expect("a paragraph").text.clone();
            let lines: Vec<_> = p.lines.iter().map(|l| line(&text, l)).collect();
            lines
        })
        .collect()
}

/// Every run on the first page: its text, its face, the room of each glyph.
fn faces(e: &Engine) -> Vec<(String, String, Vec<f32>)> {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let doc = e.undo.current();
    let blocks = pages[0].blocks.iter().filter_map(|b| b.as_paragraph());
    let mut out = Vec::new();
    for (p, i) in blocks.zip(0..) {
        let text = &doc.nth_paragraph(i).expect("a paragraph").text;
        for run in p.lines.iter().flat_map(|l| l.runs.iter()) {
            let of = run.source_range.start as usize..run.source_range.end as usize;
            let room = run.glyphs.iter().map(|g| g.x_advance).collect();
            out.push((text[of].to_string(), run.font.clone(), room));
        }
    }
    out
}

/// What is typed looks the same in the saved file: every character keeps its
/// face and its room, the digits between two Arabic words too, which stand on
/// the line as a run of their own. On a new document, and on the page a host
/// starts with `RenderPage`, which names no font: there the digits are Arabic
/// text until the file, which names both fonts, has them in the Latin one
/// (issue #1288).
#[test]
fn typed_text_keeps_its_faces_in_the_saved_file() {
    let editor = |doc: DocumentTree| {
        let mut e = crate::font_substitution_tests::engine_with_editor_faces(doc);
        let default = |script, ids: &[&str]| bridge::FontPriority {
            script,
            ids: ids.iter().map(|id| id.to_string()).collect(),
        };
        let priorities = vec![
            default(bridge::Script::Latin, &["liberation"]),
            default(bridge::Script::Arabic, &["amiri", "noto-naskh"]),
            default(bridge::Script::Common, &["liberation"]),
        ];
        ok(&mut e, Command::SetFontPriority { priorities });
        e
    };
    for (new, digits) in [(true, "liberation"), (false, "amiri")] {
        let mut e = editor(DocumentTree::from_text(""));
        if new {
            ok(&mut e, Command::CloseDocument { defaults: None });
        }
        ok(&mut e, select(pos(0, 0), pos(0, 0)));
        keys(&mut e, "@ word (@) 12 @ x 3 (4)");
        let typed = faces(&e);
        let of = |text: &str| typed.iter().find(|run| run.0 == text).map(|run| &*run.1);
        assert_eq!(of("12"), Some(digits), "{typed:?}");

        let mut back = editor(DocumentTree::new());
        let open = Command::OpenDocument {
            bytes: saved(&mut e),
            format: DocFormat::Docx,
            name: None,
            defaults: None,
            limits: None,
            password: None,
        };
        ok(&mut back, open);
        let back = faces(&back);
        if new {
            assert_eq!(back, typed);
        } else {
            let texts = |runs: &[(String, String, Vec<f32>)]| {
                runs.iter().map(|run| run.0.clone()).collect::<Vec<_>>()
            };
            assert_eq!(texts(&back), texts(&typed));
            let digits = back.iter().find(|run| run.0 == "12");
            assert_eq!(digits.map(|run| &*run.1), Some("liberation"));
        }
    }
}

/// Every story takes the same rule, and Arabic in an empty paragraph makes it
/// a right-to-left one (issue #731) with a right-to-left mark.
#[test]
fn text_typed_in_any_story_is_marked() {
    type Enter = fn(&mut Engine);
    let places: [(&str, &str, Enter); 5] = [
        ("the body", "", |_| {}),
        ("a table cell", "", |e| {
            ok(e, Command::InsertTableAtCaret { rows: 1, cols: 2 });
        }),
        ("a header", "", |e| {
            let area = bridge::HeaderFooterArea::Header;
            ok(
                e,
                Command::EnterHeaderFooter {
                    page: 0,
                    area,
                    slot: None,
                },
            );
        }),
        /* The note's own number and the space behind it. */
        ("a footnote", "\u{FFFC} ", |e| {
            ok(e, insert("x"));
            ok(
                e,
                Command::InsertFootnote {
                    at: Some(pos(0, 1)),
                },
            );
        }),
        ("a text box", "", |e| {
            let (width_emu, height_emu) = (2_000_000, 1_000_000);
            ok(
                e,
                Command::InsertTextBox {
                    at: Some(pos(0, 0)),
                    width_emu,
                    height_emu,
                },
            );
        }),
    ];
    for (place, before, enter) in places {
        let mut e = new_document();
        enter(&mut e);
        assert_eq!(here(&e), before, "{place}");
        keys(&mut e, "@ word (@) 12.");
        assert_eq!(here(&e), format!("[{before}@ ]word[ (@) 12.]"), "{place}");
        let back = open(saved(&mut e));
        assert_eq!(body(&back), body(&e), "{place}");
    }
}

/// What the owner of the file sees in Word: the runs split where the script
/// changes, the spaces and digits between Arabic words in the Arabic run.
#[test]
fn the_saved_runs_are_marked() {
    let mut e = new_document();
    keys(&mut e, "word @ (@) 12 @ 34 end");
    let run =
        |text: &str, rpr: &str| format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{text}</w:t></w:r>");
    let arabic = format!("{A} ({A}) 12 {A} 34");
    let expected = [
        run("word ", ""),
        run(&arabic, "<w:rPr><w:rtl/></w:rPr>"),
        run(" end", ""),
    ];
    let bytes = saved(&mut e);
    let xml = document_xml(&bytes);
    assert!(xml.contains(&expected.concat()), "{xml}");

    /* Opened and saved again, nothing moves. */
    let mut again = open(bytes);
    assert_eq!(document_xml(&saved(&mut again)), xml);
}

/// The marks say what the screen showed: a line reads the same before them,
/// with them and after a save, and that is the order of the Unicode algorithm.
#[test]
fn a_mixed_line_keeps_its_order() {
    let lines = [
        "@ word @",
        "word @ (@) 12 @ 34, end",
        "@ (word) @ [x], \"y\"!",
        "@ 50% - 12 word",
        "Total: 1,234.50 @ (3 + 4) = 7?",
        "12 @ 3-4 a-b @: c",
    ];
    for (direction, base) in [
        (Direction::Ltr, ShapingDirection::Ltr),
        (Direction::Rtl, ShapingDirection::Rtl),
    ] {
        let mut e = new_document();
        for (i, line) in lines.iter().enumerate() {
            ok(
                &mut e,
                Command::SetParagraphDirection {
                    range: Some(BridgeLogicalRange {
                        start: pos(i as u32, 0),
                        end: pos(i as u32, 0),
                    }),
                    direction,
                },
            );
            keys(&mut e, line);
            if i + 1 < lines.len() {
                ok(&mut e, Command::SplitParagraph { at: None });
            }
        }
        let unicode: Vec<String> = lines
            .iter()
            .map(|line| {
                let text = line.replace('@', A);
                let order = text_pipeline::ParagraphBidi::new(&text, base);
                let runs = order.line(&text, 0..text.len()).visual_runs;
                let one = |r: &text_pipeline::VisualRun| match r.direction {
                    ShapingDirection::Rtl => text[r.range.clone()].chars().rev().collect(),
                    ShapingDirection::Ltr => text[r.range.clone()].to_string(),
                };
                runs.iter().map(one).collect::<String>()
            })
            .collect();
        assert_eq!(screen(&e), unicode, "{base:?}");
        let back = open(saved(&mut e));
        assert_eq!(body(&back), body(&e), "{base:?}");
        assert_eq!(screen(&back), unicode, "{base:?}, saved and opened");
    }
}

/// The marks belong to the edit that made them: one Undo takes both, a Redo
/// brings both back.
#[test]
fn an_undo_step_holds_the_text_and_its_marks() {
    let mut e = new_document();
    keys(&mut e, "word.");
    let state = |e: &Engine| engine::snapshot::encode(e.undo.current()).expect("a document");
    let before = state(&e);
    let depth = e.undo.depth();
    ok(&mut e, select(pos(0, 4), pos(0, 4)));
    keys(&mut e, " @ ");
    assert_eq!(body(&e), ["word [@] ."]);
    let typed = state(&e);
    assert_eq!(e.undo.depth(), depth + 1, "one burst, one step");
    ok(&mut e, Command::Undo);
    assert_eq!(state(&e), before);
    ok(&mut e, Command::Redo);
    assert_eq!(state(&e), typed);
}

/// Every other way text comes in, or changes.
#[test]
fn pasted_replaced_and_reformatted_text_is_marked() {
    let mut e = new_document();
    ok(
        &mut e,
        Command::PastePlain {
            text: format!("{A} word\nword {A}"),
        },
    );
    assert_eq!(body(&e), ["[@ ]word", "word[ @]"]);

    let html = format!("<p>{A} <b>{A}</b> word</p><p dir=\"rtl\">1 {A}</p>");
    let mut e = new_document();
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    assert_eq!(body(&e)[..2], ["[@ @ ]word", "1[ @]"]);

    let mut e = new_document();
    keys(&mut e, "one two one");
    ok(
        &mut e,
        Command::ReplaceAllMatches {
            query: bridge::FindQuery {
                text: "one".into(),
                ..Default::default()
            },
            replacement: format!("{A} {A}"),
        },
    );
    assert_eq!(body(&e), ["[@ @] two [@ @]"]);

    /* Case, Ctrl+Space, a size: the marks stay. */
    let end = e.undo.current().nth_paragraph(0).expect("one").text.len();
    for command in [
        Command::ChangeCase {
            to: bridge::LetterCaseChange::Upper,
        },
        Command::ApplyFormatting {
            range: None,
            attrs: TextAttrsPatch {
                font_size: Some(20.0),
                ..Default::default()
            },
        },
        Command::ClearFormatting {
            scope: bridge::ClearFormattingScope::Character,
        },
    ] {
        ok(&mut e, select(pos(0, 0), pos(0, end)));
        ok(&mut e, command);
        assert_eq!(body(&e), ["[@ @] TWO [@ @]"]);
    }
}

/// The direction buttons: what stands between the words goes with the
/// paragraph, as it does on the screen.
#[test]
fn a_new_direction_marks_the_punctuation_again() {
    let mut e = new_document();
    keys(&mut e, "word @.");
    assert_eq!(body(&e), ["word [@]."]);
    for (direction, expected) in [(Direction::Rtl, "word[ @.]"), (Direction::Ltr, "word [@].")] {
        ok(
            &mut e,
            Command::SetParagraphDirection {
                range: Some(BridgeLogicalRange {
                    start: pos(0, 0),
                    end: pos(0, 0),
                }),
                direction,
            },
        );
        assert_eq!(body(&e), [expected]);
    }
}

/// A date in Arabic text reads from the right, as in Word (its print of
/// `text-model-4-direction`): day, month and year are three numbers in a
/// right-to-left run. In Latin and in Hebrew text it stands as it is.
#[test]
fn a_date_reads_in_the_direction_of_its_run() {
    let hebrew = "\u{05E9}\u{05DC}";
    let turned: String = hebrew.chars().rev().collect();
    let arabic: String = A.chars().rev().collect();
    for (text, line) in [
        ("@ 24/12/2026 @", format!("{arabic} 2026/12/24 {arabic}")),
        ("word 24/12/2026", "word 24/12/2026".to_string()),
        (
            &format!("{hebrew} 24/12/2026"),
            format!("24/12/2026 {turned}"),
        ),
    ] {
        let mut e = new_document();
        keys(&mut e, text);
        assert_eq!(screen(&e), std::slice::from_ref(&line), "{text}");
        assert_eq!(
            screen(&open(saved(&mut e))),
            [line],
            "{text}, saved and opened"
        );
    }
}

fn set_clock(e: &mut Engine, day: u32) {
    let (hour, minute, second) = (Some(9), Some(5), Some(0));
    ok(
        e,
        Command::SetRenderDate {
            year: 2026,
            month: 12,
            day,
            hour,
            minute,
            second,
            utc_offset: None,
        },
    );
}

/// Issue #852's steps: a date in an Arabic sentence is part of the Arabic
/// run, when it is inserted, when F9 writes a new result and when a save does.
#[test]
fn a_date_in_an_arabic_sentence_is_marked() {
    let mut e = new_document();
    set_clock(&mut e, 24);
    keys(&mut e, "@ @ ");
    let end = 2 * (A.len() + 1);
    ok(
        &mut e,
        Command::InsertField {
            at: Some(pos(0, end)),
            kind: bridge::FieldKind::Date,
        },
    );
    assert_eq!(body(&e), ["[@ @ 12/24/2026]"]);
    set_clock(&mut e, 25);
    let result = "<w:rPr><w:rtl/></w:rPr><w:t xml:space=\"preserve\">12/25/2026</w:t>";
    let xml = document_xml(&saved(&mut e));
    assert!(xml.contains(result), "{xml}");
    ok(&mut e, Command::UpdateFields);
    assert_eq!(body(&e), ["[@ @ 12/25/2026]"]);
    let back = open(saved(&mut e));
    assert_eq!(body(&back), body(&e));
    assert_eq!(screen(&back), screen(&e));
}

/// Review mode: the text comes in marked, and rejecting it gives back the very
/// document it was typed into, all at once or change by change from either end.
#[test]
fn rejecting_typed_arabic_leaves_nothing_behind() {
    let all = |e: &mut Engine| {
        ok(e, Command::RejectAllRevisions);
    };
    let one = |e: &mut Engine, pick: fn(&[engine::Change]) -> Option<&engine::Change>| {
        while let Some(change) = pick(&e.undo.current().changes()) {
            let changes = Some(change.ids.clone());
            let accept = false;
            ok(e, Command::ResolveSelectedChanges { accept, changes });
        }
    };
    let first = |e: &mut Engine| one(e, |changes| changes.first());
    let last = |e: &mut Engine| one(e, |changes| changes.last());
    let ways: [&dyn Fn(&mut Engine); 3] = [&all, &first, &last];
    for (before, reject) in ["word.", "@ word.", "word (@)."]
        .into_iter()
        .flat_map(|before| ways.map(|way| (before, way)))
    {
        let mut e = new_document();
        keys(&mut e, before);
        let was = e.undo.current().clone();
        let marks = body(&e);
        ok(&mut e, Command::ToggleTrackChanges { enabled: true });
        let end = was.nth_paragraph(0).expect("one").text.len();
        ok(&mut e, select(pos(0, end - 1), pos(0, end - 1)));
        keys(&mut e, " @ x @");
        assert_ne!(body(&e), marks);
        reject(&mut e);
        assert_eq!(body(&e), marks);
        let (now, was) = (e.undo.current(), &was);
        let (now, was) = (now.nth_paragraph(0), was.nth_paragraph(0));
        assert_eq!(now.map(|p| &p.spans), was.map(|p| &p.spans), "{before}");
    }
}

/// Text somebody else wrote keeps its marks, or the lack of them: only what an
/// edit brings in is marked, and an untouched file saves as it was.
#[test]
fn a_file_that_marks_nothing_stays_as_it_is() {
    let paragraph = |text: &str| engine::Paragraph {
        text: text.replace('@', A),
        ..Default::default()
    };
    let foreign = [paragraph("@ word @"), paragraph("word")];
    let blocks = foreign.map(engine::Block::Paragraph);
    let bytes = format_docx::save_docx(&DocumentTree::from_blocks(blocks)).expect("a package");
    let mut e = open(bytes.clone());
    assert_eq!(document_xml(&saved(&mut e)), document_xml(&bytes));
    ok(&mut e, select(pos(1, 4), pos(1, 4)));
    keys(&mut e, " @");
    assert_eq!(body(&e), ["@ word @", "word [@]"]);
    /* Beside unmarked Arabic the new word is no island of its own. */
    ok(&mut e, select(pos(0, 0), pos(0, 0)));
    keys(&mut e, "@ ");
    assert_eq!(body(&e), ["@ @ word @", "word [@]"]);
}

/// The size box shows what the mark makes of the text: the complex-script size
/// in the Arabic word, the plain one in the English word beside it, and the
/// text is set in them.
#[test]
fn the_toolbar_shows_the_size_of_the_marked_text() {
    let normal = "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
                  <w:name w:val=\"Normal\"/><w:rPr><w:sz w:val=\"24\"/><w:szCs w:val=\"36\"/>\
                  </w:rPr></w:style>";
    let bytes = format_docx::test_fixtures::package_with_styles("<w:p/>", "", normal);
    let mut e = open(bytes);
    ok(&mut e, select(pos(0, 0), pos(0, 0)));
    let size = |evt: Event| match evt {
        Event::SelectionChanged { attrs_at_caret, .. } => attrs_at_caret.font_size,
        other => panic!("{other:?}"),
    };
    for (text, expected) in [("word ", 12.0), ("@", 18.0), (" x", 12.0)] {
        let evt = ok(&mut e, insert(text));
        assert_eq!(size(evt), expected, "behind {text:?}");
    }
    assert_eq!(body(&e), ["word [@] x"]);
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let line = &pages[0].blocks[0].as_paragraph().expect("text").lines[0];
    let sizes: Vec<f32> = line.runs.iter().map(|r| r.attrs.px_size).collect();
    assert_eq!(sizes, [12.0, 18.0, 12.0]);
}

/// A crash recovery replays the commands: the marks come out the same.
#[test]
fn a_recovery_makes_the_same_marks() {
    let commands = [
        Command::CloseDocument { defaults: None },
        select(pos(0, 0), pos(0, 0)),
        insert("@ word (@)"),
        Command::SplitParagraph { at: None },
        insert("word @."),
        Command::ToggleTrackChanges { enabled: true },
        select(pos(1, 0), pos(1, 0)),
        insert("@ "),
        Command::Undo,
        Command::Redo,
    ];
    let mut live = Engine::new_headless(DocumentTree::from_text(""));
    for command in &commands {
        ok(&mut live, command.clone());
    }
    let mut recovered = Engine::new_headless(DocumentTree::from_text(""));
    ok(
        &mut recovered,
        Command::Recover {
            snapshot: Vec::new(),
            log_tail: commands.to_vec(),
            renderer_downgrade: None,
            package: None,
        },
    );
    assert_eq!(body(&live), ["[@ ]word[ (@)]", "[@ ]word[ @.]"]);
    assert_eq!(body(&recovered), body(&live));
    assert_eq!(recovered.undo.depth(), live.undo.depth());
}

/// An input method's text stands on the line as it will once it is committed.
#[test]
fn a_composition_reads_like_its_commit() {
    for (text, composed) in [("word ", "@"), ("@ word ", "(@) x"), ("", "@ 12 word")] {
        let mut e = new_document();
        keys(&mut e, text);
        let what = format!("{composed:?} behind {text:?}");
        composition_style_tests::commits_unchanged(&mut e, &composed.replace('@', A), &what);
        assert!(here(&e).contains('['), "{what}: {}", here(&e));
    }
}
