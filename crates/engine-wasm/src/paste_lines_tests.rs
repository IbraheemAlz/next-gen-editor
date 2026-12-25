//! Issues #1094 / #309 / #1124 / #1139 — plain text of several lines, pasted: every
//! line looks like text typed at that place, formatting armed for typing
//! included, and is a paragraph like the one it goes into; in the body, in
//! cells and in every story, with and without review mode.

use super::review_record_tests::{A4, check, done, open, p, track};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::Paragraph;
use format_docx::test_fixtures as fixtures;

const STORIES: [&str; 6] = [
    "body", "header", "footer", "footnote", "endnote", "text box",
];

fn ok(e: &mut Engine, cmd: Command) {
    done(apply(e, cmd));
    e.check_invariants_for_fuzzing().expect("invariants");
}

fn paste(e: &mut Engine, text: &str) {
    let text = text.to_string();
    ok(e, Command::PastePlain { text });
}

fn bold(e: &mut Engine) {
    let attr = bridge::FormattingToggle::Bold;
    let underline_style = None;
    ok(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style,
        },
    );
}

fn at(path: &BridgeBlockPath, offset: u32) -> BridgeLogicalPos {
    BridgeLogicalPos {
        path: path.clone(),
        offset,
    }
}

fn select(e: &mut Engine, path: &BridgeBlockPath, start: u32, end: u32) {
    let caret = at(path, end);
    let range = BridgeLogicalRange {
        start: at(path, start),
        end: caret.clone(),
    };
    ok(e, Command::SetSelection { range, caret });
}

/// `aaabbb`, its `bbb` bold, in the story `name`, there in a cell with
/// `cell`, and the place of that line.
fn opened(name: &str, cell: bool) -> (Engine, BridgeBlockPath) {
    let lines = ["first", "last"];
    let mut e = engine_with(DocumentTree::from_paragraphs(lines.map(str::to_owned)));
    let here = Some(bpos_top(0, 5));
    let band = |area| Command::EnterHeaderFooter {
        page: 0,
        area,
        slot: None,
    };
    match name {
        "header" => ok(&mut e, band(bridge::HeaderFooterArea::Header)),
        "footer" => ok(&mut e, band(bridge::HeaderFooterArea::Footer)),
        "footnote" => ok(&mut e, Command::InsertFootnote { at: here }),
        "endnote" => ok(&mut e, Command::InsertEndnote { at: here }),
        "text box" => ok(
            &mut e,
            Command::InsertTextBox {
                at: here,
                width_emu: 2_743_200,
                height_emu: 1_371_600,
            },
        ),
        _ => select(&mut e, &bpos_top(1, 0).path, 0, 0),
    }
    let line = "aaa<b>bbb</b>";
    let html = match cell {
        true => format!("<table><tr><td>{line}</td></tr></table>"),
        false => format!("<p>{line}</p><p></p>"),
    };
    ok(
        &mut e,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    );
    let found = e.with_selection_doc(|d| {
        let all = d.range_targets(&to_engine_pos(bpos_top(0, 0)), &d.end_of_document());
        let line = |path: &engine::BlockPath| {
            let p = d.paragraph_at_path(path)?;
            Some(p.text.contains("aaabbb").then(|| p.text.clone()))?
        };
        let line = all.into_iter().find(|t| line(&t.path).is_some());
        engine_to_bridge_path(line.expect("the line").path)
    });
    (e, found)
}

/// The paragraphs from `path` to the caret.
fn made(e: &Engine, path: &BridgeBlockPath) -> Vec<Paragraph> {
    let caret = e.selection.as_ref().expect("a caret").caret.path.clone();
    e.with_selection_doc(|d| {
        let mut out = Vec::new();
        for line in 0.. {
            let path = block_path_plus(path, line);
            let p = d.paragraph_at_path(&bridge_to_engine_path(path.clone()));
            out.push(p.expect("a line").clone());
            if path == caret {
                break;
            }
        }
        out
    })
}

/// Where `aaabbb` begins in its line: behind the number of a note.
fn begin(e: &Engine, path: &BridgeBlockPath) -> u32 {
    e.with_selection_doc(|d| {
        let p = d.paragraph_at_path(&bridge_to_engine_path(path.clone()));
        p.expect("the line").text.find("aaabbb").expect("the text") as u32
    })
}

/// Typing one letter at the place is the yardstick.
#[test]
fn every_line_looks_like_typed_text() {
    const PLACES: [(u32, u32); 7] = [(3, 3), (0, 6), (0, 2), (4, 5), (1, 5), (0, 0), (6, 6)];
    for story in STORIES {
        for cell in [false, true] {
            if cell && !matches!(story, "body" | "footer") {
                continue;
            }
            let places = if story == "body" { 7 } else { 3 };
            for (start, end) in PLACES.into_iter().take(places) {
                for (review, armed) in [(false, false), (true, false), (false, true), (true, true)]
                {
                    let what = format!("{story}, cell: {cell}, {start}..{end}, {review}, {armed}");
                    let make = |cmd: Command| {
                        let (mut e, path) = opened(story, cell);
                        let from = begin(&e, &path);
                        track(&mut e, review);
                        select(&mut e, &path, from + start, from + end);
                        if armed && start == end {
                            bold(&mut e);
                        }
                        let step = e.undo.depth();
                        ok(&mut e, cmd);
                        assert_eq!(e.undo.depth(), step + 1, "{what}: one step");
                        (made(&e, &path), from + start, e)
                    };
                    let (typed, from, _) = make(Command::InsertText {
                        at: None,
                        text: "x".into(),
                    });
                    let look = typed[0].style_at(from);
                    let (one, from, _) = make(Command::PastePlain { text: "one".into() });
                    for off in from..from + 3 {
                        assert_eq!(one[0].style_at(off), look, "{what}: one line");
                    }
                    let (lines, from, mut e) = make(Command::PastePlain {
                        text: "one\n\nthree".into(),
                    });
                    let [first, second, last] = &lines[..] else {
                        panic!("{what}: {} lines", lines.len());
                    };
                    assert_eq!(&first.text[from as usize..], "one", "{what}");
                    assert_eq!(second.text, "", "{what}");
                    assert!(last.text.starts_with("three"), "{what}: {}", last.text);
                    for off in from..from + 3 {
                        assert_eq!(first.style_at(off), look, "{what}: line 1");
                    }
                    for off in 0..5 {
                        assert_eq!(last.style_at(off), look, "{what}: line 3");
                    }
                    let mark = second.mark_style.as_deref().cloned();
                    assert_eq!(mark.unwrap_or_default().bold, look.bold, "{what}: line 2");
                    /* The text behind it is what it was. */
                    for off in 5..last.text.len() as u32 {
                        let was = last.text[off as usize..].starts_with('b');
                        let is = last.style_at(off).bold == Some(true);
                        assert_eq!(is, was, "{what}: behind, {off}");
                    }
                    /* What is typed next goes on like it. */
                    let text = "x".to_string();
                    ok(&mut e, Command::InsertText { at: None, text });
                    let lines = made(&e, &e.selection.clone().expect("a caret").caret.path);
                    assert_eq!(lines[0].style_at(5), look, "{what}: typed on");
                }
            }
        }
    }
}

/// A document with a heading, a list, centred, Arabic and empty lines and a
/// link.
fn source() -> Vec<u8> {
    let item = "<w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr>";
    let line = |ppr: &str, runs: &str| format!("<w:p><w:pPr>{ppr}</w:pPr>{runs}</w:p>");
    let run = |rpr: &str, text: &str| {
        format!("<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
    };
    let two = format!("{}{}", run("<w:i/>", "aaa"), run("<w:b/>", "bbb"));
    let body = [
        line("<w:pStyle w:val=\"berschrift1\"/>", &run("", "Report")),
        line(item, &two),
        line("<w:jc w:val=\"center\"/><w:rPr><w:b/></w:rPr>", &two),
        "<w:p><w:pPr><w:bidi/><w:rPr><w:rtl/></w:rPr></w:pPr><w:r><w:rPr><w:rtl/></w:rPr>\
         <w:t xml:space=\"preserve\">\u{645}\u{631}\u{62D}\u{628}\u{627}</w:t></w:r></w:p>"
            .into(),
        "<w:p/>".into(),
        "<w:p><w:pPr><w:rPr><w:b/><w:sz w:val=\"40\"/></w:rPr></w:pPr></w:p>".into(),
        p("the end"),
        A4.to_string(),
    ];
    let mut package = super::review_record_tests::parts(&fixtures::lists_and_headings_docx());
    let old = package.get("word/document.xml").expect("a body").clone();
    let from = old.find("<w:body>").expect("a body") + "<w:body>".len();
    let to = old.find("</w:body>").expect("its end");
    let document = format!("{}{}{}", &old[..from], body.concat(), &old[to..]);
    package.insert("word/document.xml".into(), document);
    let entries = package.iter().map(|(n, xml)| (n.as_str(), xml.as_bytes()));
    fixtures::zip_entries(entries.collect())
}

/// Reject All gives back the package as it was, Accept All what the paste
/// makes without review mode.
#[test]
fn pasted_lines_are_recorded() {
    let source = source();
    const PLACES: [(u32, u32); 6] = [(0, 0), (2, 4), (0, 6), (4, 4), (6, 6), (0, 2)];
    let texts = ["one\ntwo", "\n", "a\n\u{645}\n\nb", "one\n", "\ntwo"];
    for (nth, text) in texts.into_iter().enumerate() {
        for (line, len) in [(0, 6), (1, 6), (2, 6), (3, 10), (4, 0), (5, 0)] {
            for (start, end) in PLACES.into_iter().take(if nth == 0 { 6 } else { 3 }) {
                if end > len {
                    continue;
                }
                println!("{text:?} at {start}..{end} of {line}");
                check(&source, &|e| {
                    select(e, &bpos_top(line, 0).path, start, end);
                    paste(e, text);
                });
                if start == end {
                    check(&source, &|e| {
                        select(e, &bpos_top(line, 0).path, start, end);
                        bold(e);
                        paste(e, text);
                    });
                }
            }
        }
    }
}

/// Typing with formatting armed in an empty line formats its mark (issue
/// #293), which Reject All takes back too.
#[test]
fn an_empty_line_typed_into_gives_its_mark_back() {
    let source = source();
    for line in [4, 5] {
        check(&source, &|e| {
            select(e, &bpos_top(line, 0).path, 0, 0);
            bold(e);
            let text = "one".to_string();
            ok(e, Command::InsertText { at: None, text });
        });
    }
}

/// Every line is a paragraph like the one it goes into: a heading stays one
/// behind its end, an item gives items with their numbers.
#[test]
fn every_line_is_a_paragraph_like_its_target() {
    for (line, start) in [(0, 6), (0, 0), (1, 3), (1, 6), (2, 6), (2, 0), (3, 10)] {
        let mut e = open(&source());
        let was = e.undo.current().nth_paragraph(line).expect("it").clone();
        select(&mut e, &bpos_top(line, 0).path, start, start);
        paste(&mut e, "one\ntwo\nthree");
        let doc = e.undo.current();
        let numbers: Vec<_> = (line..line + 3)
            .map(|i| {
                let p = doc.nth_paragraph(i).expect("a line");
                assert_eq!(p.style_id, was.style_id, "{line}, {start}");
                assert_eq!(p.direct_overrides, was.direct_overrides, "{line}");
                assert_eq!(p.props, was.props, "{line}");
                p.resolved_marker.clone()
            })
            .collect();
        if line == 1 {
            assert!(numbers.iter().all(Option::is_some), "{numbers:?}");
            assert_ne!(numbers[0], numbers[2]);
        }
    }
}

/// Issue #1124 — a long text is one edit, not one for every line.
#[test]
fn a_long_text_is_one_step() {
    const LINES: u32 = 10_000;
    let mut e = engine_with(DocumentTree::from_paragraphs(["aaabbb".into()]));
    select(&mut e, &bpos_top(0, 0).path, 3, 3);
    let step = e.undo.depth();
    paste(&mut e, &"one line of a log\n".repeat(LINES as usize));
    assert_eq!(e.undo.depth(), step + 1);
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    assert_eq!(caret, bpos_top(LINES, 0));
    assert_eq!(e.undo.current().nth_paragraph(LINES).unwrap().text, "bbb");
}

/// `LINES=250000 cargo test -p engine-wasm --release --features fuzz-native
/// --lib profile_long_pastes -- --ignored --nocapture`: how the time of a
/// paste grows with its size (issue #1124), as the shell lays it out, and
/// that of what the screen reader is told behind it.
#[test]
#[ignore = "a measurement"]
fn profile_long_pastes() {
    let time = |what: &str, n: usize, cmd: Command| {
        let empty = DocumentTree::from_paragraphs(["".into()]);
        let mut e = paragraph_cache_tests::shell_font_engine(empty);
        std::hint::black_box(e.build_a11y_delta());
        let from = std::time::Instant::now();
        done(apply(&mut e, cmd));
        let command = from.elapsed().as_secs_f64();
        std::hint::black_box(e.build_a11y_delta());
        let mirror = from.elapsed().as_secs_f64() - command;
        println!("{what}, {n}: {command:.2} s, mirror {mirror:.2} s");
    };
    let var = |name: &str| std::env::var(name).ok();
    let largest: usize = var("LINES").map_or(20_000, |n| n.parse().expect("LINES"));
    let only = var("ONLY").unwrap_or_default();
    for n in [largest / 4, largest / 2, largest] {
        let row = format!("<tr>{}</tr>", "<td>a</td>".repeat(9));
        let run = "<b>a</b><i>b</i>";
        for (what, n, of) in [
            ("lines", n, None),
            ("html paragraphs", n, Some("<p>a</p>".repeat(n))),
            ("rows of 9 cells", n / 10, {
                Some(format!("<table>{}</table>", row.repeat(n / 10)))
            }),
            ("runs of one paragraph", n / 2, {
                Some(format!("<p>{}</p>", run.repeat(n / 4)))
            }),
        ] {
            if !what.contains(&only) {
                continue;
            }
            let cmd = match of {
                Some(html) => Command::PasteHtml {
                    html,
                    media: Vec::new(),
                },
                None => Command::PastePlain {
                    text: "a\n".repeat(n),
                },
            };
            time(what, n, cmd);
        }
    }
}
