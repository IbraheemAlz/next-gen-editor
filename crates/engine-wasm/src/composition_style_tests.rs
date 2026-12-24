//! Issue #1008 — while an IME composes, its text looks like the text it is
//! about to be: size, face, weight and colour through styles and document
//! defaults, formatting armed for typing, character effects. The commit then
//! moves nothing on the page. (The preview used to read the run's own
//! formatting only: 24 pt, regular, black in every document whose text is
//! formatted by a style.)

use super::*;
use bridge::{FormattingToggle, HeaderFooterArea};

const BLUE: [u8; 4] = [31, 78, 121, 255];
const RED: [u8; 4] = [192, 0, 0, 255];

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn sized(pt: f32) -> SpanStyle {
    SpanStyle {
        font_size: Some(pt),
        font_size_cs: Some(pt),
        ..Default::default()
    }
}

pub(super) fn paragraph(
    text: &str,
    style: Option<&str>,
    run: Option<SpanStyle>,
) -> engine::Paragraph {
    engine::Paragraph {
        text: text.to_string(),
        style_id: style.map(str::to_string),
        spans: run
            .into_iter()
            .map(|style| engine::StyleRun {
                start: 0,
                end: text.len() as u32,
                style,
            })
            .collect(),
        ..Default::default()
    }
}

/// 11 pt by the document defaults; a 20 pt, bold, blue heading style.
pub(super) fn document(paragraphs: Vec<engine::Paragraph>) -> Engine {
    let blocks: Vec<_> = paragraphs
        .into_iter()
        .map(engine::Block::Paragraph)
        .collect();
    let mut doc = DocumentTree::from_blocks(blocks);
    doc.style_run_defaults = sized(11.0);
    doc.styles.insert(
        "Heading1".to_string(),
        engine::ParagraphStyle {
            id: "Heading1".to_string(),
            run: SpanStyle {
                bold: Some(true),
                bold_cs: Some(true),
                color: Some(BLUE),
                ..sized(20.0)
            },
            ..Default::default()
        },
    );
    let mut e = tests::test_engine_with_doc(doc);
    let arabic = include_bytes!("../../../ts/fonts/Amiri-Regular.ttf").to_vec();
    let arabic = LoadedFont::parse("test-arabic".to_string(), arabic).expect("a face");
    e.fonts.insert("test-arabic".to_string(), Arc::new(arabic));
    e
}

pub(super) fn park(e: &mut Engine, block: u32, offset: u32) {
    select(e, block, offset, offset);
}

fn select(e: &mut Engine, block: u32, from: u32, to: u32) {
    let range = BridgeLogicalRange {
        start: bpos_top(block, from),
        end: bpos_top(block, to),
    };
    let caret = range.end.clone();
    apply(e, Command::SetSelection { range, caret });
}

fn compose(e: &mut Engine, text: &str) {
    apply(
        e,
        Command::UpdateComposition {
            text: text.into(),
            target_range: None,
        },
    );
}

fn arm(e: &mut Engine, attr: FormattingToggle) {
    let underline_style = None;
    apply(
        e,
        Command::ToggleFormatting {
            attr,
            underline_style,
        },
    );
}

fn arm_attrs(e: &mut Engine, attrs: TextAttrsPatch) {
    apply(e, Command::ApplyFormatting { range: None, attrs });
}

/// Every line and every glyph of the pages: where it stands and what it
/// looks like. The composition's underline is left out, and so are the seams
/// between runs.
pub(crate) fn ink(e: &Engine, composing: bool) -> Vec<String> {
    let (pages, ..) = e.build_pages(e.scale(), composing, None).expect("layout");
    let mut out = Vec::new();
    for page in &pages {
        read(&page.blocks, &mut out);
        for band in [&page.header, &page.footer].into_iter().flatten() {
            read(&band.blocks, &mut out);
        }
        for note in &page.footnotes.entries {
            read(&note.blocks, &mut out);
        }
    }
    out
}

fn read(blocks: &[LayoutBlock], out: &mut Vec<String>) {
    for block in blocks {
        let p = match block {
            LayoutBlock::Paragraph(p) => p,
            LayoutBlock::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    out.push(format!("cell {:?}", cell.size));
                    read(&cell.content, out);
                }
                continue;
            }
        };
        out.push(format!("paragraph {:?} {:?}", p.origin, p.size));
        for l in &p.lines {
            let (at, base) = (l.origin, l.baseline);
            out.push(format!("line {at:?} {base} {} {}", l.height, l.width));
            for r in &l.runs {
                let look = layout::TextAttrs {
                    underline: engine::UnderlineStyle::None,
                    fx: layout::SpanFx {
                        seam: false,
                        ..r.attrs.fx
                    },
                    ..r.attrs
                };
                out.extend(r.glyphs.iter().map(|g| {
                    let place = (g.x_advance, g.x_offset, g.y_offset);
                    format!("{} {:?} {place:?} {look:?}", g.id, r.font)
                }));
            }
        }
    }
}

/// Compose `text` where the selection is and commit it: nothing on the page
/// changes with the commit.
pub(crate) fn commits_unchanged(e: &mut Engine, text: &str, what: &str) {
    apply(e, Command::BeginComposition { at: None });
    compose(e, text);
    let composing = ink(e, true);
    apply(e, Command::EndComposition { commit: true });
    assert_eq!(composing, ink(e, false), "{what}");
}

#[test]
fn a_composition_has_the_formatting_of_the_text_it_becomes() {
    let effects = SpanStyle {
        small_caps: Some(true),
        vert_align: Some(engine::VertAlign::Superscript),
        advanced: engine::CharAdvanced {
            spacing_twips: Some(40),
            scale_pct: Some(150),
            position_half_pt: Some(6),
        },
        ..sized(14.0)
    };
    let mark = |mut p: engine::Paragraph, style: SpanStyle| {
        p.mark_style = Some(Box::new(style));
        p
    };
    let mut e = document(vec![
        paragraph("Chapter", Some("Heading1"), None),
        paragraph("Some text", None, None),
        paragraph("Effects", None, Some(effects)),
        paragraph("", Some("Heading1"), None),
        mark(paragraph("", None, None), sized(30.0)),
    ]);
    for (block, offset, text, what) in [
        (0, 7, " one", "at the end of a heading"),
        (0, 3, "xy", "inside a heading"),
        (0, 0, "\u{645}\u{631}", "Arabic at a heading's start"),
        (1, 9, " more", "at the end of body text"),
        (2, 7, "aBc", "in small capitals, raised, spaced and scaled"),
        (3, 0, "New", "in an empty heading"),
        (4, 0, "New", "in an empty paragraph with a large mark"),
    ] {
        park(&mut e, block, offset);
        commits_unchanged(&mut e, text, what);
    }
}

#[test]
fn a_composition_shows_formatting_armed_for_typing() {
    let texts = |e: &Engine| e.undo.current().nth_paragraph(1).unwrap().spans.clone();
    let mut e = document(vec![
        paragraph("Chapter", Some("Heading1"), None),
        paragraph("Some text", None, None),
        paragraph("", None, None),
    ]);
    park(&mut e, 0, 7);
    arm(&mut e, FormattingToggle::Bold);
    commits_unchanged(&mut e, " one", "bold switched off in a heading");
    park(&mut e, 2, 0);
    let big = TextAttrsPatch {
        font_size: Some(40.0),
        ..Default::default()
    };
    arm_attrs(&mut e, big);
    commits_unchanged(&mut e, "Big", "40 pt chosen in an empty paragraph");

    // Switched on while composing, it goes on the whole text.
    park(&mut e, 1, 9);
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "ab");
    arm(&mut e, FormattingToggle::Bold);
    compose(&mut e, "abc");
    let composing = ink(&e, true);
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(composing, ink(&e, false), "bold while composing");
    let spans = texts(&e);
    let bold: Vec<_> = spans.iter().map(|s| (s.start, s.end)).collect();
    assert_eq!(bold, [(9, 12)], "{spans:?}");
}

#[test]
fn a_composition_over_a_selection_or_beside_hidden_text_looks_like_its_commit() {
    let red = |vanish| SpanStyle {
        color: Some(RED),
        vanish,
        ..sized(8.0)
    };
    let mut p = paragraph("Some text", None, None);
    p.spans = vec![engine::StyleRun {
        start: 5,
        end: 7,
        style: red(None),
    }];
    let mut secret = p.clone();
    secret.spans[0].style = red(Some(true));
    let mut e = document(vec![p, secret]);
    select(&mut e, 0, 5, 9);
    commits_unchanged(&mut e, "new", "over text that starts red");
    park(&mut e, 1, 7);
    commits_unchanged(&mut e, "new", "behind a hidden run");

    // What is about to be hidden shows until it is committed.
    park(&mut e, 0, 4);
    arm_hidden(&mut e);
    let before = ink(&e, false).len();
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "xyz");
    assert_eq!(ink(&e, true).len(), before + 3);
    apply(&mut e, Command::EndComposition { commit: true });
    assert_eq!(ink(&e, false).len(), before);
}

/// Hides text typed from here on (the Font dialog's "Hidden").
fn arm_hidden(e: &mut Engine) {
    let hidden = TextAttrsPatch {
        effects: Some(bridge::TextEffectsPatch {
            hidden: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    arm_attrs(e, hidden);
}

/// A table lays its cells out by itself: a composition in one used to stay
/// invisible until it was committed.
#[test]
fn a_composition_in_a_table_cell_shows() {
    let mut e = document(vec![paragraph("Some text", None, None)]);
    let table = Command::InsertTableAtCaret { rows: 2, cols: 2 };
    park(&mut e, 0, 9);
    apply(&mut e, table.clone());
    commits_unchanged(&mut e, "\u{645}\u{631}", "Arabic in an empty cell");
    apply(&mut e, Command::TabKey { shift: false });
    commits_unchanged(&mut e, "One", "in an empty cell");
    commits_unchanged(&mut e, " two", "at the end of a cell's text");
    let caret = e.selection.as_ref().expect("a caret").caret.clone();
    let range = BridgeLogicalRange {
        start: BridgeLogicalPos {
            offset: 4,
            ..caret.clone()
        },
        end: caret.clone(),
    };
    apply(&mut e, Command::SetSelection { range, caret });
    commits_unchanged(&mut e, "2", "over the end of a cell's text");
    apply(&mut e, table.clone());
    commits_unchanged(&mut e, "in", "in a table in a cell");

    arm_hidden(&mut e);
    let before = ink(&e, false).len();
    apply(&mut e, Command::BeginComposition { at: None });
    compose(&mut e, "xyz");
    assert_eq!(ink(&e, true).len(), before + 3, "seen until it is hidden");
    apply(&mut e, Command::EndComposition { commit: false });
    assert_eq!(ink(&e, true).len(), before, "cancelled");

    let header = Command::EnterHeaderFooter {
        page: 0,
        area: HeaderFooterArea::Header,
        slot: None,
    };
    apply(&mut e, header);
    apply(&mut e, table);
    commits_unchanged(&mut e, "head", "in a table in a header");
}

#[test]
fn a_composition_in_a_header_or_a_footnote_has_the_document_defaults() {
    let mut e = document(vec![paragraph("Some text", None, None)]);
    park(&mut e, 0, 9);
    let at = bpos_top(0, 9);
    let evt = apply(&mut e, Command::InsertFootnote { at: Some(at) });
    assert!(e.story_active(), "{evt:?}");
    commits_unchanged(&mut e, "note", "in a footnote");
    commits_unchanged(&mut e, " more", "at the end of a footnote");
    apply(&mut e, Command::ExitHeaderFooter);
    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: HeaderFooterArea::Header,
            slot: None,
        },
    );
    commits_unchanged(&mut e, "head", "in an empty header");
    commits_unchanged(&mut e, "er", "at the end of a header");
}
