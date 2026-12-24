//! Issues #1114 / #373 — the look of a paragraph belongs to its mark: text
//! pasted beside its text leaves it alone, in every story, with and without
//! review mode, and in the saved file.

use super::story_tab_tests::{apply, engine_with};
use super::*;
use engine::{Block, Paragraph};

const PLACES: [&str; 4] = ["body", "cell", "header", "note"];
const PLAIN: usize = 1;
const HEADING: usize = 2;
const ITEM: usize = 3;
const CENTRED: usize = 4;
const ARABIC: usize = 5;
/// What the lines [`PLAIN`] to [`ARABIC`] say; the first one of a note stands
/// behind its number.
const LINES: [&str; 6] = [
    "Above",
    "Plain text",
    "Report title",
    "Item one",
    "Centred line",
    "\u{645}\u{631}\u{62D}\u{628}\u{627} \u{628}\u{643}\u{645}",
];

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// `offset` of line `line` of the place the caret is in.
fn pos(e: &Engine, line: usize, offset: usize) -> BridgeLogicalPos {
    let mut path = e.selection.as_ref().expect("a caret").caret.path.clone();
    let last = path.steps.last_mut().expect("a paragraph");
    *last = BridgePathStep::Block { idx: line as u32 };
    /* Behind a note's number and its space. */
    let note = matches!(e.active_story, StoryTarget::Note { .. }) && line == 0;
    BridgeLogicalPos {
        path,
        offset: (offset + if note { 4 } else { 0 }) as u32,
    }
}

fn select(e: &mut Engine, line: usize, from: usize, to: usize) {
    let (start, caret) = (pos(e, line, from), pos(e, line, to));
    let range = BridgeLogicalRange {
        start,
        end: caret.clone(),
    };
    ok(e, Command::SetSelection { range, caret });
}

/// A document whose `place` holds [`LINES`], each with its look.
fn opened(place: &str) -> Engine {
    let mut e = engine_with(DocumentTree::from_text(""));
    match place {
        "cell" => {
            ok(&mut e, Command::InsertTableAtCaret { rows: 1, cols: 1 });
        }
        "header" => {
            let enter = Command::EnterHeaderFooter {
                page: 0,
                area: bridge::HeaderFooterArea::Header,
                slot: None,
            };
            ok(&mut e, enter);
        }
        "note" => {
            ok(&mut e, Command::InsertFootnote { at: None });
        }
        _ => {}
    }
    for (i, line) in LINES.iter().enumerate() {
        if i > 0 {
            ok(&mut e, Command::SplitParagraph { at: None });
        }
        let text = (*line).to_string();
        ok(&mut e, Command::InsertText { at: None, text });
    }
    let format = [
        (
            HEADING,
            Command::ApplyStyle {
                range: None,
                style_id: Some("Heading1".into()),
            },
        ),
        (
            ITEM,
            Command::ToggleList {
                range: None,
                kind: bridge::ListKind::Bullet,
            },
        ),
        (
            CENTRED,
            Command::SetParagraphAlign {
                range: None,
                align: BridgeAlignment::Center,
            },
        ),
    ];
    for (line, cmd) in format {
        select(&mut e, line, 0, 0);
        ok(&mut e, cmd);
    }
    e
}

/// The lines of the open place in `doc`.
fn lines_of(e: &Engine, doc: &DocumentTree) -> Vec<Paragraph> {
    let blocks = match e.active_story.part() {
        Some(at) => doc.story_blocks(&at).expect("the story"),
        None => doc.blocks.iter().cloned().collect(),
    };
    let blocks = match blocks.iter().find_map(Block::as_table) {
        Some(table) => table.rows[0].cells[0].blocks.clone(),
        None => blocks,
    };
    blocks
        .iter()
        .filter_map(Block::as_paragraph)
        .cloned()
        .collect()
}

fn lines(e: &Engine) -> Vec<Paragraph> {
    lines_of(e, e.undo.current())
}

fn reopened(e: &Engine) -> Vec<Paragraph> {
    let saved = format_docx::save_docx(e.undo.current()).expect("a package");
    let again = format_docx::read_docx(&saved).expect("a document").document;
    /* The header's part gets its name with the save. */
    if let StoryTarget::Header { .. } = &e.active_story {
        let refs = again.story_refs().into_iter();
        let stories = refs.filter_map(|at| again.story_blocks(&at));
        let mut stories = stories.map(|b| {
            let paras = b.iter().filter_map(Block::as_paragraph);
            paras.cloned().collect::<Vec<_>>()
        });
        return stories.find(|p| p.len() > 3).expect("the header");
    }
    lines_of(e, &again)
}

/// What the mark of a paragraph holds.
#[track_caller]
fn assert_look(p: &Paragraph, want: &Paragraph, what: &str) {
    let what = format!("{what}: {:?}", p.text);
    assert_eq!(p.style_id, want.style_id, "{what}");
    assert_eq!(p.list_item, want.list_item, "{what}");
    assert_eq!(p.resolved_marker, want.resolved_marker, "{what}");
    assert_eq!(p.direct_overrides, want.direct_overrides, "{what}");
    assert_eq!(p.props, want.props, "{what}");
    assert_eq!(p.mark_style, want.mark_style, "{what}");
}

/// What a browser hands over for a word: ours out of each line, a web page's,
/// Word's.
fn words(e: &mut Engine) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (line, len) in [
        (PLAIN, 5),
        (HEADING, 6),
        (ITEM, 4),
        (CENTRED, 7),
        (ARABIC, 10),
    ] {
        select(e, line, 0, len);
        let include_docx = Some(false);
        let copy = ok(e, Command::GetSelectionAsClipboard { include_docx });
        let Event::ClipboardPayload { html, .. } = copy else {
            panic!("no payload");
        };
        out.push((LINES[line][..len].to_string(), html));
    }
    out.push(("word".into(), "<span>word</span>".into()));
    let word = "<html xmlns:o=\"urn:schemas-microsoft-com:office:office\"><body>\
        <!--StartFragment--><p class=MsoNormal><span>word</span></p>\
        <!--EndFragment--></body></html>";
    out.push(("word".into(), word.into()));
    out
}

#[test]
fn a_word_pasted_beside_text_leaves_the_paragraph_as_it_is() {
    for place in PLACES {
        let mut e = opened(place);
        let words = words(&mut e);
        let before = lines(&e);
        assert_eq!(before.len(), LINES.len(), "{place}");
        assert!(before[ITEM].list_item.is_some(), "{place}");
        assert_eq!(
            before[ARABIC].props.direction,
            Some(engine::TextDirection::Rtl)
        );
        for (word, html) in &words {
            for line in PLAIN..=ARABIC {
                let text = LINES[line];
                let first = text.find(' ').expect("two words");
                /* In front of it, over its first word, in the middle, behind it. */
                let mut places = vec![(0, 0), (0, first)];
                if word.as_str() == "Report" {
                    places.extend([(first, first), (text.len(), text.len())]);
                }
                for (from, to) in places {
                    let what = format!("{place}: {word:?} at {from}..{to}");
                    select(&mut e, line, from, to);
                    let html = html.clone();
                    ok(
                        &mut e,
                        Command::PasteHtml {
                            html,
                            media: Vec::new(),
                        },
                    );
                    let after = lines(&e);
                    let want = [&text[..from], word, &text[to..]].concat();
                    assert_eq!(after[line].text, want, "{what}");
                    for (p, was) in after.iter().zip(&before) {
                        assert_look(p, was, &what);
                    }
                    ok(&mut e, Command::Undo);
                    assert_eq!(lines(&e)[line].text, before[line].text, "{what}: one step");
                }
            }
        }
    }
}

#[test]
fn the_look_is_in_the_saved_file_too() {
    for place in PLACES {
        let mut e = opened(place);
        let words = words(&mut e);
        let before = reopened(&e);
        assert_eq!(before.len(), LINES.len(), "{place}");
        for line in PLAIN..=ARABIC {
            let (word, html) = &words[(line + 1) % words.len()];
            select(&mut e, line, 0, 0);
            let html = html.clone();
            ok(
                &mut e,
                Command::PasteHtml {
                    html,
                    media: Vec::new(),
                },
            );
            let after = reopened(&e);
            assert_eq!(after[line].text, [word, LINES[line]].concat(), "{place}");
            for (p, was) in after.iter().zip(&before) {
                assert_look(p, was, place);
            }
        }
    }
}

/// What a cut paragraph is left with ends at its own mark.
#[test]
fn the_rest_of_a_cut_paragraph_keeps_its_look() {
    for place in PLACES {
        let mut e = opened(place);
        let before = lines(&e);
        for line in PLAIN..=ARABIC {
            let text = LINES[line];
            let first = text.find(' ').expect("two words");
            for (from, to) in [(0, 0), (0, first), (first, first)] {
                let what = format!("{place}: {text:?} at {from}..{to}");
                select(&mut e, line, from, to);
                let html = "<h2>Two</h2><p style=\"text-align:right\">lines</p>".into();
                ok(
                    &mut e,
                    Command::PasteHtml {
                        html,
                        media: Vec::new(),
                    },
                );
                let after = lines(&e);
                assert_eq!(after.len(), before.len() + 1, "{what}");
                assert_eq!(after[line].text, [&text[..from], "Two"].concat(), "{what}");
                assert_eq!(after[line + 1].text, ["lines", &text[to..]].concat());
                assert_look(&after[line + 1], &before[line], &what);
                if from > 0 {
                    assert_look(&after[line], &before[line], &what);
                } else {
                    assert_eq!(after[line].style_id.as_deref(), Some("Heading2"), "{what}");
                }
                ok(&mut e, Command::Undo);
            }
        }
    }
}
