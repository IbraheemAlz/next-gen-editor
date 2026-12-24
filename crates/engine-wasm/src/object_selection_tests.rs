//! Issues #1024 / #903 — with a picture selected, every command knows what it
//! is about: what is put in goes behind the picture, everything else is the
//! picture's own. In the body, a cell, a header and a text box; live and when
//! the event log is replayed.

use super::story_tab_tests::{apply, engine_with};
use super::text_box_history_tests::point_in_box;
use super::*;
use bridge::{
    CaptionNumber, Color, CommandKind, ErrorKind, FieldKind, HeaderFooterArea as Area, ImageBlob,
    ImageFit, ListKind, ReferenceContent, TocSwitches,
};

const LEN: u32 = OBJECT_LEN as u32;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn png() -> engine::ImageBlob {
    engine::ImageBlob {
        content_type: "image/png".into(),
        data: format_pdf::test_images::png_rgba(2, 2, &[200; 16]).into(),
    }
}

fn p(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/// Offset of the picture in its paragraph, `ab<picture>cd`.
const AT: u32 = 2;

/// `part` with a picture in the `ab|cd` of its block `block`, its bytes among
/// the pictures of `doc`.
fn part(doc: &mut DocumentTree, blocks: Vec<engine::Block>, block: u32) -> Vec<engine::Block> {
    let mut story = doc.clone();
    story.blocks = blocks.into_iter().collect();
    let at = EnginePos::new(EngineBlockPath::top(block), AT);
    let story = story.insert_inline_image_at(at, png(), 914_400, 457_200);
    doc.media = story.media.clone();
    story.blocks.iter().cloned().collect()
}

/// The same line with a picture in the body, a table cell, the header and a
/// text box; the first line is the bookmark `first`.
fn document() -> DocumentTree {
    let body = ["first line", "abcd", "box", "last line"];
    let mut doc = DocumentTree::from_paragraphs(body.map(str::to_owned));
    doc = doc.insert_table(EngineBlockPath::top(3), 2, 2);
    doc = doc.insert_text(EnginePos::new(cell_path(), 0), "abcd");
    for path in [EngineBlockPath::top(1), cell_path()] {
        doc = doc.insert_inline_image_at(EnginePos::new(path, AT), png(), 914_400, 457_200);
    }
    let header = part(&mut doc, vec![p("Header"), p("abcd")], 1);
    doc.headers.insert("h1".into(), header);
    doc.body_section.header_refs.default = Some("h1".into());
    let anchor = EnginePos::new(EngineBlockPath::top(2), 3);
    let (mut doc, host, at) = doc.insert_text_box_at(anchor, 2_743_200, 1_371_600);
    let inside = part(&mut doc, vec![p("Box"), p("abcd")], 1);
    let mut e = engine_with(doc.with_updated_text_box(&host, at, inside));
    let line = BridgeLogicalRange {
        start: bpos_top(0, 0),
        end: bpos_top(0, 5),
    };
    let caret = line.end.clone();
    ok(&mut e, Command::SetSelection { range: line, caret });
    let name = "first".into();
    ok(&mut e, Command::AddBookmark { name });
    e.undo.current().clone()
}

fn cell_path() -> EngineBlockPath {
    use engine::PathStep as S;
    EngineBlockPath {
        steps: vec![S::Block(3), S::Cell { row: 1, col: 0 }, S::Block(0)],
    }
}

/// A picture, and the story it is in.
struct Place {
    path: BridgeBlockPath,
    story: Option<(Area, String)>,
}

impl Place {
    fn select(&self) -> Command {
        Command::SelectObject {
            path: self.path.clone(),
            at: AT,
            story_area: self.story.as_ref().map(|s| s.0),
            story_rid: self.story.clone().map(|s| s.1).unwrap_or_default(),
        }
    }

    fn pos(&self, offset: u32) -> BridgeLogicalPos {
        BridgeLogicalPos {
            path: self.path.clone(),
            offset,
        }
    }

    fn range(&self, start: u32, end: u32) -> BridgeLogicalRange {
        BridgeLogicalRange {
            start: self.pos(start),
            end: self.pos(end),
        }
    }

    /// The selection as text: the caret when both are the same.
    fn text(&self, start: u32, end: u32) -> Command {
        Command::SetSelection {
            range: self.range(start, end),
            caret: self.pos(end),
        }
    }
}

const PLACES: [&str; 4] = ["body", "cell", "header", "text box"];

/// The commands that go into the story of `name`, and the picture there.
fn place(e: &mut Engine, name: &'static str) -> (Vec<Command>, Place) {
    let mut log = Vec::new();
    let path = match name {
        "cell" => engine_to_bridge_path(cell_path()),
        _ => BridgeBlockPath::top(1),
    };
    let enter = match name {
        "header" => Some(Command::EnterHeaderFooter {
            page: 0,
            area: Area::Header,
            slot: None,
        }),
        "text box" => {
            e.document_geometry().expect("layout");
            let (page, at) = point_in_box(e, 0);
            Some(Command::PlaceCaretAtPoint { page, at })
        }
        _ => None,
    };
    if let Some(cmd) = enter {
        ok(e, cmd.clone());
        log.push(e.journal_entry_for(&cmd, true));
    }
    let story = e.bridge_story_ref().map(|s| (s.area, s.rid));
    assert_eq!(story.is_some(), !matches!(name, "body" | "cell"), "{name}");
    (log, Place { path, story })
}

fn kind(e: &Engine) -> SelectionKind {
    e.selection.as_ref().expect("a selection").kind.clone()
}

const CLICKED: SelectionKind = SelectionKind::Object { inserted: false };
const PUT_IN: SelectionKind = SelectionKind::Object { inserted: true };

/// The offsets of a selection inside one paragraph.
fn ends(e: &Engine) -> (u32, u32) {
    let sel = e.selection.as_ref().expect("a selection");
    assert_eq!(sel.anchor.path, sel.caret.path);
    (sel.anchor.offset, sel.caret.offset)
}

type State = (
    Vec<u8>,
    Option<(BridgeLogicalPos, BridgeLogicalPos)>,
    Option<engine::StoryRef>,
    u32,
);

/// What a command leaves: the file it would save, the selection, the story,
/// the number of undo steps.
fn state(e: &Engine) -> State {
    let ends = |s: &SelectionState| (s.anchor.clone(), s.caret.clone());
    (
        format_docx::save_docx(e.undo.current()).expect("a package"),
        e.selection.as_ref().map(ends),
        e.active_story.part(),
        e.undo.depth(),
    )
}

/// `steps` in the story of `name`, live, and from the event log alone: the
/// same document and selection. The reply to the last one, too.
fn session(name: &'static str, steps: impl Fn(&Place) -> Vec<Command>) -> (Engine, Event) {
    let mut live = engine_with(document());
    let snapshot = live.snapshot_bytes().expect("a snapshot");
    let (mut log_tail, at) = place(&mut live, name);
    let mut last = None;
    for cmd in steps(&at) {
        let evt = apply(&mut live, cmd.clone());
        let done = !matches!(evt, Event::Error { .. });
        log_tail.push(live.journal_entry_for(&cmd, done));
        last = Some(evt);
    }
    let mut back = engine_with(DocumentTree::from_text("stale"));
    ok(
        &mut back,
        Command::Recover {
            snapshot,
            log_tail: log_tail.clone(),
            renderer_downgrade: None,
            package: None,
        },
    );
    assert!(state(&back) == state(&live), "{name}: {log_tail:?}");
    assert_eq!(kind(&back), kind(&live), "{name}: {log_tail:?}");
    (live, last.expect("a step"))
}

/// Every command that puts something in, but for `BeginComposition`, whose
/// text comes later.
fn inserts() -> Vec<Command> {
    vec![
        Command::InsertText {
            at: None,
            text: "typed".into(),
        },
        Command::SplitParagraph { at: None },
        Command::InsertImage {
            at: None,
            image: ImageBlob {
                bytes: png().data.to_vec(),
                mime: "image/png".into(),
                width: 8,
                height: 8,
            },
            fit: ImageFit::Original,
            more: Vec::new(),
        },
        Command::InsertPageBreak { at: None },
        Command::InsertSectionBreak {
            at: None,
            kind: bridge::SectionBreakKind::NextPage,
        },
        Command::InsertField {
            at: None,
            kind: FieldKind::Author,
        },
        Command::InsertFootnote { at: None },
        Command::InsertEndnote { at: None },
        Command::InsertTextBox {
            at: None,
            width_emu: 914_400,
            height_emu: 914_400,
        },
        Command::InsertToc {
            at: None,
            switches: TocSwitches::default(),
        },
        Command::InsertTableAtCaret { rows: 2, cols: 2 },
        Command::InsertTableOfFigures {
            label: "Figure".into(),
            with_number: true,
        },
        Command::InsertReference {
            bookmark: Some("first".into()),
            at: None,
            content: ReferenceContent::Text,
            link: false,
        },
        Command::InsertHorizontalLine,
        Command::InsertColumnBreak,
        Command::InsertEquation {
            linear: "x/y".into(),
            replace: false,
        },
        Command::InsertShape {
            at: None,
            shape: bridge::ShapePreset::Arrow,
            width_emu: 914_400,
            height_emu: 914_400,
        },
        Command::InsertTextWrappingBreak,
        Command::InsertChart {
            data: bridge::ChartData {
                kind: Some(bridge::ChartKind::Column),
                title: None,
                legend: None,
                labels: false,
                categories: vec!["One".into()],
                series: vec![bridge::ChartSeriesData {
                    name: "Sales".into(),
                    values: vec![Some(1.0)],
                    source: None,
                }],
            },
        },
    ]
}

#[test]
fn what_is_put_in_goes_behind_the_selected_picture() {
    let kinds: Vec<CommandKind> = inserts().iter().map(Command::kind).collect();
    for k in CommandKind::ALL {
        let is_tested = kinds.contains(k) || *k == CommandKind::BeginComposition;
        assert_eq!(is_tested, k.meta().inserts, "{k:?}");
    }
    let one_step = engine_with(document()).undo.depth() + 1;
    let mut refused = Vec::new();
    for name in PLACES {
        for insert in inserts() {
            let with = |select: &dyn Fn(&Place) -> Command| {
                session(name, |at| vec![select(at), insert.clone()])
            };
            let (object, reply) = with(&Place::select);
            let (caret, same) = with(&|at| at.text(AT + LEN, AT + LEN));
            assert_eq!(object.undo.depth(), caret.undo.depth(), "{insert:?}");
            if matches!(reply, Event::Error { .. }) {
                assert!(matches!(same, Event::Error { .. }), "{same:?}");
                assert_eq!(kind(&object), CLICKED, "{name}: {insert:?}");
                assert_eq!(ends(&object), (AT, AT + LEN), "{name}: {insert:?}");
                refused.push((name, insert.kind().name()));
                continue;
            }
            assert!(state(&object) == state(&caret), "{name}: {insert:?}");
            assert_eq!(kind(&object), kind(&caret), "{name}: {insert:?}");
            assert_eq!(object.undo.depth(), one_step, "{name}: {insert:?}");
        }
    }
    /* What goes into a cell or a story at all. */
    let everywhere = [0, 1, 2, 5, 10, 12, 13, 15, 17, 18].map(|i| inserts()[i].kind().name());
    for (name, insert) in refused {
        assert!(name != "body" && !everywhere.contains(&insert), "{insert}");
    }
}

/// The IME: the text is composed behind the picture, and stays there.
#[test]
fn a_composition_starts_behind_the_selected_picture() {
    let compose = |at: &Place, commit: bool| {
        vec![
            at.select(),
            Command::BeginComposition { at: None },
            Command::UpdateComposition {
                text: "\u{4F60}".into(),
                target_range: None,
            },
            Command::EndComposition { commit },
        ]
    };
    for name in PLACES {
        let (done, _) = session(name, |at| compose(at, true));
        assert_eq!(kind(&done), SelectionKind::Linear, "{name}");
        assert_eq!(ends(&done), (AT + LEN + 3, AT + LEN + 3), "{name}");
        let (typed, _) = session(name, |at| {
            vec![
                at.text(AT + LEN, AT + LEN),
                Command::InsertText {
                    at: None,
                    text: "\u{4F60}".into(),
                },
            ]
        });
        assert!(state(&done).0 == state(&typed).0, "{name}");
        /* Nothing composed: the caret stays where the text would have been. */
        let (cancelled, _) = session(name, |at| compose(at, false));
        assert_eq!(ends(&cancelled), (AT + LEN, AT + LEN), "{name}");
    }
}

/// Every command over a selection: what the buttons, the menus and the
/// formatting keys send.
fn formatting() -> Vec<Command> {
    let bold = TextAttrsPatch {
        bold: Some(true),
        ..Default::default()
    };
    vec![
        Command::SetParagraphAlign {
            range: None,
            align: BridgeAlignment::Center,
        },
        Command::SetParagraphDirection {
            range: None,
            direction: Direction::Rtl,
        },
        Command::ToggleList {
            range: None,
            kind: ListKind::Bullet,
        },
        Command::SetParagraphIndent {
            range: None,
            start_pt: Some(36.0),
            end_pt: None,
            first_line_pt: None,
        },
        Command::SetLineSpacing {
            range: None,
            multiplier: 2.0,
        },
        Command::SetParagraphShading {
            range: None,
            color: Some(Color {
                r: 1,
                g: 2,
                b: 3,
                a: 255,
            }),
        },
        Command::ApplyStyle {
            range: None,
            style_id: Some("Heading1".into()),
        },
        Command::FormatSelection {
            op: bridge::SelectionFormat::IndentMore,
        },
        Command::ToggleFormatting {
            attr: bridge::FormattingToggle::Bold,
            underline_style: None,
        },
        Command::ApplyFormatting {
            range: None,
            attrs: bold,
        },
    ]
}

#[test]
fn formatting_reaches_the_pictures_paragraph_and_keeps_it_selected() {
    for name in PLACES {
        for format in formatting() {
            let (object, reply) = session(name, |at| vec![at.select(), format.clone()]);
            let (text, _) = session(name, |at| vec![at.text(AT, AT + LEN), format.clone()]);
            assert!(state(&object) == state(&text), "{name}: {format:?}");
            assert_eq!(kind(&object), CLICKED, "{name}: {format:?}");
            let Event::SelectionChanged {
                selection_kind,
                rects,
                selection_words,
                ..
            } = &reply
            else {
                panic!("{name}: {format:?}: {reply:?}");
            };
            assert_eq!(*selection_kind, CLICKED, "{name}: {format:?}");
            assert!(rects.is_empty() && selection_words.is_none(), "{reply:?}");
        }
    }
}

/// Issue #903 — a heading is a linked style: over a few words it formats just
/// these, but a picture is no text. Its paragraph becomes the heading.
#[test]
fn a_style_is_for_the_pictures_paragraph_not_for_its_run() {
    let heading = || Command::ApplyStyle {
        range: None,
        style_id: Some("Heading1".into()),
    };
    for name in PLACES {
        let (e, _) = session(name, |at| vec![at.select(), heading()]);
        let path = bridge_to_engine_path(e.selection.clone().expect("the picture").caret.path);
        let styled = e.with_selection_doc(|d| {
            let p = d.paragraph_at_path(&path).expect("its paragraph");
            let runs = p.spans.iter().any(|s| s.style.char_style.is_some());
            (p.style_id.clone(), runs)
        });
        assert_eq!(styled, (Some("Heading1".into()), false), "{name}");
    }
}

fn paste(text: &str) -> [Command; 2] {
    let plain = Command::PastePlain { text: text.into() };
    let html = format!("<p>{text}</p>");
    [
        plain,
        Command::PasteHtml {
            html,
            media: Vec::new(),
        },
    ]
}

fn line(e: &Engine, path: &BridgeBlockPath) -> String {
    let path = bridge_to_engine_path(path.clone());
    let text = |d: &DocumentTree| d.paragraph_at_path(&path).expect("a line").text.clone();
    e.with_selection_doc(text)
}

/// Issue #789 — a paste takes the place of a picture the user selected; one
/// that is selected only because it was just put in stays, and the paste
/// follows it.
#[test]
fn a_paste_replaces_the_picture_or_follows_one_just_put_in() {
    for name in PLACES {
        for cmd in paste("new") {
            let (mut e, _) = session(name, |at| vec![at.select(), cmd.clone()]);
            let path = e.selection.clone().expect("a caret").caret.path;
            assert_eq!(line(&e, &path), "abnewcd", "{name}: {cmd:?}");
            assert_eq!(ends(&e), (5, 5), "{name}: {cmd:?}");
            ok(&mut e, Command::Undo);
            assert_eq!(line(&e, &path), "ab\u{FFFC}cd", "{name}: {cmd:?}");
            assert_eq!(kind(&e), CLICKED, "{name}: {cmd:?}");
            assert_eq!(ends(&e), (AT, AT + LEN), "{name}: {cmd:?}");
        }
        /* Nothing to paste: nothing happens. */
        let (e, reply) = session(name, |at| vec![at.select(), paste("")[0].clone()]);
        assert_eq!((kind(&e), ends(&e)), (CLICKED, (AT, AT + LEN)), "{reply:?}");
    }
    for cmd in paste("new") {
        let (mut e, _) = session("body", |at| {
            vec![at.text(0, 0), inserts()[2].clone(), cmd.clone()]
        });
        let path = BridgeBlockPath::top(1);
        assert_eq!(line(&e, &path), "\u{FFFC}newab\u{FFFC}cd", "{cmd:?}");
        ok(&mut e, Command::Undo);
        assert_eq!(line(&e, &path), "\u{FFFC}ab\u{FFFC}cd", "{cmd:?}");
        /* The user goes back to it: now it is theirs. */
        ok(
            &mut e,
            Command::SelectObject {
                path: path.clone(),
                at: 0,
                story_area: None,
                story_rid: String::new(),
            },
        );
        ok(&mut e, cmd.clone());
        assert_eq!(line(&e, &path), "newab\u{FFFC}cd", "{cmd:?}");
    }
}

/// Insert > Picture leaves the picture selected, as a click on it does; a
/// second one goes behind it, and Undo / Redo select what they bring back.
#[test]
fn a_picture_just_put_in_is_selected() {
    let picture = || inserts()[2].clone();
    let (mut e, reply) = session("body", |at| vec![at.text(0, 0), picture()]);
    assert_eq!((kind(&e), ends(&e)), (PUT_IN, (0, LEN)));
    let Event::SelectionChanged { range, caret, .. } = reply else {
        panic!("{reply:?}");
    };
    assert_eq!((range.start.offset, range.end.offset), (0, LEN));
    let rect = e.image_geometry().expect("geometry")[0].rect;
    assert!((caret.x - (rect.x + rect.w)).abs() < 1.0, "{caret:?}");
    ok(&mut e, Command::Undo);
    assert_eq!((kind(&e), ends(&e)), (SelectionKind::Linear, (0, 0)));
    ok(&mut e, Command::Redo);
    assert_eq!((kind(&e), ends(&e)), (CLICKED, (0, LEN)));

    let (e, _) = session("body", |at| vec![at.text(0, 0), picture(), picture()]);
    let path = BridgeBlockPath::top(1);
    assert_eq!(line(&e, &path), "\u{FFFC}\u{FFFC}ab\u{FFFC}cd");
    assert_eq!((kind(&e), ends(&e)), (PUT_IN, (LEN, 2 * LEN)));

    /* Put in elsewhere, by a place of its own: the selection stays. */
    let (e, _) = session("body", |at| {
        let image = match picture() {
            Command::InsertImage { image, .. } => image,
            other => panic!("{other:?}"),
        };
        vec![
            at.text(1, 1),
            Command::InsertImage {
                at: Some(bpos_top(0, 0)),
                image,
                fit: ImageFit::Original,
                more: Vec::new(),
            },
        ]
    });
    assert_eq!((kind(&e), ends(&e)), (SelectionKind::Linear, (1, 1)));
}

/// Delete, Backspace and their word forms take the picture alone, one step.
#[test]
fn a_delete_takes_the_picture_and_undo_selects_it_again() {
    let one_step = engine_with(document()).undo.depth() + 1;
    for name in PLACES {
        for (forward, by_word) in [(true, false), (false, false), (true, true), (false, true)] {
            let delete = Command::DeleteAtCaret { forward, by_word };
            let (mut e, _) = session(name, |at| vec![at.select(), delete.clone()]);
            let path = e.selection.clone().expect("a caret").caret.path;
            assert_eq!(line(&e, &path), "abcd", "{name}: {delete:?}");
            assert_eq!((kind(&e), ends(&e)), (SelectionKind::Linear, (AT, AT)));
            assert_eq!(e.undo.depth(), one_step, "{name}: {delete:?}");
            ok(&mut e, Command::Undo);
            assert_eq!((kind(&e), ends(&e)), (CLICKED, (AT, AT + LEN)), "{name}");
        }
    }
}

/// A command that puts nothing in leaves the picture selected and says so.
#[test]
fn an_insert_that_does_nothing_leaves_the_picture_selected() {
    for name in PLACES {
        let mut e = engine_with(document());
        let (_, at) = place(&mut e, name);
        ok(&mut e, at.select());
        let before = state(&e);
        let refused = Command::InsertText {
            at: None,
            text: "\u{FFFE}".into(),
        };
        let evt = apply(&mut e, refused);
        assert!(matches!(evt, Event::Error { .. }), "{evt:?}");
        assert!(state(&e) == before && kind(&e) == CLICKED, "{name}");
    }
    let nothing = paste("")[0].clone();
    let (e, reply) = session("body", |at| {
        vec![at.text(0, 0), inserts()[2].clone(), nothing.clone()]
    });
    assert_eq!((kind(&e), ends(&e)), (PUT_IN, (0, LEN)));
    let Event::SelectionChanged {
        selection_kind,
        range,
        ..
    } = reply
    else {
        panic!("{reply:?}");
    };
    assert_eq!((selection_kind, range.start.offset), (PUT_IN, 0));
}

/// Only a picture of the story being edited, at its own place.
#[test]
fn no_picture_there_is_refused_and_changes_nothing() {
    for name in PLACES {
        let mut e = engine_with(document());
        let (_, at) = place(&mut e, name);
        ok(&mut e, at.select());
        let before = state(&e);
        let elsewhere = |story: Option<(Area, &str)>, path, offset| Command::SelectObject {
            path,
            at: offset,
            story_area: story.map(|s| s.0),
            story_rid: story.map(|s| s.1).unwrap_or_default().into(),
        };
        let own = at.story.as_ref().map(|s| (s.0, s.1.as_str()));
        for cmd in [
            elsewhere(own, at.path.clone(), AT + 1),
            elsewhere(own, at.path.clone(), AT + LEN),
            elsewhere(own, at.path.clone(), u32::MAX),
            elsewhere(own, BridgeBlockPath::top(0), AT),
            elsewhere(own, BridgeBlockPath::top(9), AT),
            elsewhere(Some((Area::Header, "h2")), at.path.clone(), AT),
            elsewhere(Some((Area::Footer, "h1")), at.path.clone(), AT),
            elsewhere(Some((Area::TextBox, "")), at.path.clone(), AT),
        ] {
            let evt = apply(&mut e, cmd.clone());
            let refused = Some(ErrorKind::NoSuchTarget);
            assert!(
                matches!(&evt, Event::Error { kind, .. } if *kind == refused),
                "{name}: {cmd:?}: {evt:?}"
            );
            assert!(
                state(&e) == before && kind(&e) == CLICKED,
                "{name}: {cmd:?}"
            );
        }
    }
}

/// The same characters selected as text (Shift+Right, Select All) are text:
/// typing replaces them.
#[test]
fn a_text_selection_over_a_picture_is_text() {
    let typed = || inserts()[0].clone();
    for name in PLACES {
        let (e, _) = session(name, |at| {
            vec![
                at.text(AT, AT),
                Command::MoveCaret {
                    direction: MoveDirection::Right,
                    extend: true,
                },
                typed(),
            ]
        });
        let path = e.selection.clone().expect("a caret").caret.path;
        assert_eq!(line(&e, &path), "abtypedcd", "{name}");
    }
    let mut only = engine_with(DocumentTree::from_text(""));
    ok(&mut only, inserts()[2].clone());
    ok(&mut only, Command::SelectAll);
    assert_eq!(kind(&only), SelectionKind::Linear);
    ok(&mut only, typed());
    assert_eq!(line(&only, &BridgeBlockPath::top(0)), "typed");
}

/// The picture is still the one selected when it goes to the clipboard or
/// gets a link, and in a session brought back from its snapshot. A caption is
/// about it, too.
#[test]
fn the_picture_stays_selected() {
    for name in PLACES {
        let mut e = engine_with(document());
        let (_, at) = place(&mut e, name);
        ok(&mut e, at.select());
        let evt = ok(
            &mut e,
            Command::GetSelectionAsClipboard { include_docx: None },
        );
        let Event::ClipboardPayload { html, plain, .. } = evt else {
            panic!("{evt:?}");
        };
        assert!(html.contains("<img") && plain.is_empty(), "{name}: {html}");
        let link = Command::SetLink {
            target: Some(bridge::LinkAddress::Url {
                url: "https://example.org/".into(),
            }),
            text: None,
        };
        ok(&mut e, link);
        assert_eq!((kind(&e), ends(&e)), (CLICKED, (AT, AT + LEN)), "{name}");

        let bytes = e.snapshot_bytes().expect("a snapshot");
        let mut back = engine_with(DocumentTree::from_text("stale"));
        ok(
            &mut back,
            Command::Recover {
                snapshot: bytes,
                log_tail: Vec::new(),
                renderer_downgrade: None,
                package: None,
            },
        );
        assert!(
            state(&back) == state(&e) && kind(&back) == CLICKED,
            "{name}"
        );
    }

    let (e, _) = session("body", |at| {
        vec![
            at.select(),
            Command::InsertCaption {
                label: "Figure".into(),
                text: "A picture".into(),
                number: CaptionNumber::Arabic,
                above: false,
                without_label: false,
                picture: None,
                chapter: None,
            },
        ]
    });
    assert_eq!(line(&e, &BridgeBlockPath::top(1)), "ab\u{FFFC}cd");
    assert_eq!(line(&e, &BridgeBlockPath::top(2)), "Figure 1 A picture");
}
