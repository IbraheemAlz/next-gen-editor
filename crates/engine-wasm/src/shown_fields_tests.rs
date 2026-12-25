//! Issue #854 — what leaves the page as text says what the page says: a copy,
//! a file of another kind, the screen reader's mirror, the reading at the
//! caret. The document keeps what the file has.

use super::a11y_semantics_tests::apply_patches;
use super::box_field_tests::{with_box, with_fields};
use super::story_tab_tests::{apply, engine_with};
use super::*;
use bridge::{HeaderFooterArea as Area, MarkupView};
use engine::{Block, Paragraph};

const OLD: &str = "1 March 2020";
const TODAY: &str = "25 December 2026";

/// `marked` with a date for every `{D}`: the file has [`OLD`] in it.
fn dated(marked: &str) -> Paragraph {
    let date = format!("{{DATE \\@ \"d MMMM yyyy\"|{OLD}}}");
    with_fields(&marked.replace("{D}", &date))
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let label = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{label}: {evt:?}");
    evt
}

fn day(e: &mut Engine, year: i32, month: u32, day: u32) {
    let date = Command::SetRenderDate {
        year,
        month,
        day,
        hour: Some(8),
        minute: Some(30),
        second: None,
        utc_offset: None,
    };
    ok(e, date);
    lay(e);
}

/// Every page laid out, as the screen has them.
fn lay(e: &mut Engine) {
    e.lazy_layout.min_target_y = 1.0e9;
    let of_view = |e: &mut Engine| {
        let laid = e.ensure_layout_snapshot(e.scale(), true, e.band_target());
        laid.map(|_| ()).expect("a layout");
    };
    e.in_view(of_view);
}

/// `doc` on 25 December 2026.
fn opened(doc: DocumentTree) -> Engine {
    let mut e = engine_with(doc);
    day(&mut e, 2026, 12, 25);
    e
}

fn of(paragraphs: Vec<Paragraph>) -> DocumentTree {
    DocumentTree::from_blocks(paragraphs.into_iter().map(Block::Paragraph))
}

fn paged(marked: &str) -> Paragraph {
    dated(&format!("\u{C}{marked}"))
}

fn select(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) {
    let caret = to.clone();
    let range = BridgeLogicalRange {
        start: from,
        end: to,
    };
    ok(e, Command::SetSelection { range, caret });
}

/// The plain text of a copy of the selection. Its web page and its Word part
/// have every line of it, and no date of the file.
fn copy(e: &mut Engine) -> String {
    let evt = ok(
        e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(true),
        },
    );
    let Event::ClipboardPayload {
        plain,
        html,
        docx_fragment,
        ..
    } = evt
    else {
        panic!("{evt:?}");
    };
    let word = format_docx::read_docx(&docx_fragment).expect("a document");
    let letters = |s: &str| {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
    };
    let mut inside = false;
    let text = html.chars().filter(|&c| {
        inside |= c == '<';
        let text = !inside;
        inside &= c != '>';
        text
    });
    let text: String = text.collect();
    let word = word.document.to_plain_text();
    for (what, text) in [("a web page", text), ("a Word file", word)] {
        assert!(!text.contains(OLD), "{what}: {text}");
        let text = letters(&text);
        for line in plain.split(['\n', '\t']) {
            assert!(text.contains(&letters(line)), "{what}: {line} in {text}");
        }
    }
    plain
}

fn copied(e: &mut Engine, from: BridgeLogicalPos, to: BridgeLogicalPos) -> String {
    select(e, from, to);
    copy(e)
}

/// The text of `nodes`, a line for every paragraph.
fn read(nodes: &[A11yNode], out: &mut Vec<String>) {
    for node in nodes {
        match node {
            A11yNode::Paragraph(p) => out.push(p.runs.iter().map(|r| r.text.as_str()).collect()),
            A11yNode::Table(t) => {
                for cell in t.rows.iter().flat_map(|r| &r.cells) {
                    read(&cell.nodes, out);
                }
            }
            A11yNode::Story(s) => read(&s.nodes, out),
            A11yNode::TextBox(b) => read(&b.nodes, out),
            A11yNode::Note(n) => read(&n.nodes, out),
            A11yNode::Comment(_) => {}
        }
    }
}

/// The mirror a screen reader reads, fed as the shell feeds it.
#[derive(Default)]
struct Mirror(Vec<A11yNode>);

impl Mirror {
    /// Take the news in: what it says then is what a mirror made now says.
    fn follow(&mut self, e: &mut Engine) -> Vec<String> {
        apply_patches(&mut self.0, e.build_a11y_delta());
        let anew = e.in_view(|e| e.build_a11y_nodes());
        assert_eq!(self.0, anew);
        assert!(!e.mirror_is_behind());
        let mut out = Vec::new();
        read(&self.0, &mut out);
        out
    }
}

/// A date in the text, in a cell, in a footnote, in a box behind another one,
/// and in the header, with the number of the page.
fn everywhere() -> DocumentTree {
    let cell = |marked: &str| engine::TableCell {
        blocks: vec![Block::Paragraph(dated(marked))],
        ..Default::default()
    };
    let row = engine::TableRow {
        cells: vec![cell("cell {D}"), cell("p. {PAGE|9}")],
        ..Default::default()
    };
    let mut table = engine::Table::default();
    table.rows.push_back(row);
    let boxed = with_box(dated("beside {D} "), vec![dated("box {D}, {PAGE|9}")], 2);
    let mut doc = of(vec![dated("On {D} here")]);
    doc.blocks.push_back(Block::Table(table));
    doc.blocks.push_back(Block::Paragraph(boxed));
    doc.blocks
        .push_back(Block::Paragraph(paged("page {PAGE|9}")));
    doc.headers.insert(
        "h".into(),
        vec![Block::Paragraph(dated(
            "{D}, page {PAGE|9} of {NUMPAGES|9}",
        ))],
    );
    doc.body_section.header_refs.default = Some("h".into());
    doc
}

#[test]
fn a_copy_says_the_date_of_the_page() {
    let mut e = opened(everywhere());
    let before = e.undo.revision();
    ok(&mut e, Command::SelectAll);
    let all = copy(&mut e);
    let lines: Vec<&str> = all.lines().collect();
    let on = format!("On {TODAY} here");
    assert_eq!(lines[0], on);
    assert_eq!(lines[1], format!("cell {TODAY}\tp. 1"));
    assert_eq!(lines[2], format!("beside {TODAY} "));
    assert!(all.ends_with("page 2"), "{all}");

    /* The document is what it was. */
    assert_eq!(e.undo.revision(), before);
    let stored = e.undo.current().to_plain_text();
    assert!(!stored.contains(TODAY) && stored.contains(OLD), "{stored}");
}

/// The bytes of a selection are those of the stored text; its ends in the copy
/// are where the page draws them. One that ends in a date takes all of it.
#[test]
fn a_part_of_a_date_is_the_part_one_sees() {
    let mut e = opened(of(vec![dated("On {D} here")]));
    let len = 3 + OLD.len() as u32;
    for (from, to, says) in [
        (0, 3, "On "),
        (3, len, TODAY),
        (len, len + 5, " here"),
        (4, 8, "5 De"),
        (0, 6, "On 25 December 2026"),
        (6, len + 1, "25 December 2026 "),
        (3, len + 5, "25 December 2026 here"),
    ] {
        let part = copied(&mut e, bpos_top(0, from), bpos_top(0, to));
        assert_eq!(part, says, "{from}..{to}");
    }
}

/// Word keeps the look of every word of a result: today's date in the place of
/// such a one has the first of them and is said once, on the page, by the
/// screen reader and in the document that is brought up to date.
#[test]
fn a_date_in_the_place_of_several_looks_is_said_once() {
    let mut p = dated("On {D} here");
    let look = |start, end, style| engine::StyleRun { start, end, style };
    let bold = SpanStyle {
        bold: Some(true),
        ..Default::default()
    };
    let italic = SpanStyle {
        italic: Some(true),
        ..Default::default()
    };
    p.spans = vec![
        look(3, 4, bold.clone()),
        look(4, 10, italic.clone()),
        look(10, 20, bold.clone()),
    ];
    let mut e = opened(of(vec![p]));
    let mut mirror = Mirror::default();
    assert_eq!(mirror.follow(&mut e), [format!("On {TODAY} here")]);

    ok(&mut e, Command::UpdateFields);
    assert_eq!(mirror.follow(&mut e), [format!("On {TODAY} here")]);
    let doc = e.undo.stored();
    let p = doc.blocks[0].as_paragraph().expect("a paragraph");
    let end = 3 + TODAY.len() as u32;
    assert_eq!(
        p.spans,
        [look(3, end, bold.clone()), look(end, end + 5, bold)]
    );
}

#[test]
fn a_story_is_copied_as_its_page_shows_it() {
    let mut e = opened(everywhere());
    for page in [1, 0] {
        ok(
            &mut e,
            Command::EnterHeaderFooter {
                page,
                area: Area::Header,
                slot: None,
            },
        );
        ok(&mut e, Command::SelectAll);
        let says = format!("{TODAY}, page {} of 2", page + 1);
        assert_eq!(copy(&mut e), says);
        ok(&mut e, Command::ExitHeaderFooter);
    }
}

#[test]
fn a_corrected_date_is_copied_as_it_was_corrected() {
    let mut e = opened(of(vec![dated("On {D} here")]));
    select(&mut e, bpos_top(0, 4), bpos_top(0, 5));
    ok(
        &mut e,
        Command::InsertText {
            at: None,
            text: "6".into(),
        },
    );
    day(&mut e, 2027, 1, 2);
    ok(&mut e, Command::SelectAll);
    assert_eq!(copy(&mut e), "On 26 December 2026 here");
    assert_eq!(
        Mirror::default().follow(&mut e),
        ["On 26 December 2026 here"]
    );
}

/// What is struck stays behind, in every view, and the date is today's.
#[test]
fn struck_text_beside_a_date_stays_behind() {
    let mut e = opened(of(vec![dated("the old and {D} here"), dated("last {D}")]));
    ok(&mut e, Command::ToggleTrackChanges { enabled: true });
    let range = BridgeLogicalRange {
        start: bpos_top(0, 4),
        end: bpos_top(0, 8),
    };
    ok(&mut e, Command::DeleteRange { range });
    let mut mirror = Mirror::default();
    for view in [MarkupView::AllMarkup, MarkupView::NoMarkup] {
        ok(&mut e, Command::SetMarkupView { view });
        lay(&mut e);
        ok(&mut e, Command::SelectAll);
        let says = format!("the and {TODAY} here\nlast {TODAY}");
        assert_eq!(copy(&mut e), says, "{view:?}");
        assert_eq!(mirror.follow(&mut e)[1], format!("last {TODAY}"));
    }
}

#[test]
fn a_file_of_another_kind_says_the_date_of_the_page() {
    let mut e = opened(everywhere());
    for format in [DocFormat::Html, DocFormat::PlainText] {
        let evt = ok(&mut e, Command::SaveDocument { format });
        let Event::DocumentSaved { bytes, .. } = evt else {
            panic!("{evt:?}");
        };
        let text = String::from_utf8(bytes).expect("text");
        assert!(text.contains(&format!("On {TODAY} here")), "{text}");
        assert!(!text.contains(OLD), "{text}");
    }
}

#[test]
fn a_screen_reader_reads_the_page() {
    let mut e = opened(everywhere());
    let mut mirror = Mirror::default();
    let says = |mirror: &mut Mirror, e: &mut Engine| mirror.follow(e).join("|");
    let all = |date: &str, header: u32| {
        format!(
            "On {date} here|cell {date}|p. 1|beside {date} |box {date}, 1|page 2|\
             {date}, page {header} of 2"
        )
    };
    assert_eq!(says(&mut mirror, &mut e), all(TODAY, 1));

    /* The next morning. */
    day(&mut e, 2026, 12, 26);
    assert!(e.mirror_is_behind());
    assert_eq!(says(&mut mirror, &mut e), all("26 December 2026", 1));

    /* The header of the second page, being edited, says its number. */
    let enter = Command::EnterHeaderFooter {
        page: 1,
        area: Area::Header,
        slot: None,
    };
    ok(&mut e, enter);
    assert_eq!(says(&mut mirror, &mut e), all("26 December 2026", 2));
    ok(&mut e, Command::ExitHeaderFooter);
    assert_eq!(says(&mut mirror, &mut e), all("26 December 2026", 1));
}

/// The first box a copy brings, by its text.
#[test]
fn a_copied_box_says_the_date_of_the_page() {
    let boxed = with_box(dated("beside {D} "), vec![dated("box {D}, {PAGE|9}")], 2);
    let mut e = opened(of(vec![dated("first"), boxed]));
    ok(&mut e, Command::SelectAll);
    let evt = ok(
        &mut e,
        Command::GetSelectionAsClipboard {
            include_docx: Some(true),
        },
    );
    let Event::ClipboardPayload { docx_fragment, .. } = evt else {
        panic!("{evt:?}");
    };
    let word = format_docx::read_docx(&docx_fragment).expect("a document");
    let paragraphs = |blocks: &[Block]| -> Vec<Paragraph> {
        blocks
            .iter()
            .filter_map(Block::as_paragraph)
            .cloned()
            .collect()
    };
    let word: Vec<Block> = word.document.blocks.iter().cloned().collect();
    let objects = paragraphs(&word).into_iter().flat_map(|p| p.inline_objects);
    let stories = objects.flat_map(|io| io.stories().cloned().collect::<Vec<_>>());
    let boxes = stories.flat_map(|story| paragraphs(&story.body));
    let boxes: Vec<String> = boxes.map(|p| p.text).collect();
    assert_eq!(boxes, [format!("box {TODAY}, 1")]);
}

/// The mirror goes on from what it holds: whatever happens in front of a
/// number, beside a date, in another story, it says what one made now says.
#[test]
fn the_mirror_follows_every_edit() {
    let mut blocks = vec![dated("On {D} here, page {PAGE|9} of {NUMPAGES|9}")];
    blocks.extend((0..6).map(|i| dated(&format!("line {i}, page {{PAGE|9}}"))));
    let mut doc = of(blocks);
    for block in everywhere().blocks.iter() {
        doc.blocks.push_back(block.clone());
    }
    let with = everywhere();
    doc.headers = with.headers.clone();
    doc.body_section = with.body_section.clone();
    let mut e = opened(doc);
    let mut mirror = Mirror::default();
    mirror.follow(&mut e);
    let text = |text: &str| Command::InsertText {
        at: None,
        text: text.into(),
    };
    let at = |block: u32, offset: u32| Command::SetSelection {
        range: BridgeLogicalRange {
            start: bpos_top(block, offset),
            end: bpos_top(block, offset),
        },
        caret: bpos_top(block, offset),
    };
    let steps = [
        at(3, 4),
        text("x"),
        Command::InsertPageBreak { at: None },
        text("y"),
        at(1, 0),
        Command::SplitParagraph { at: None },
        at(0, 3),
        text("z"),
        Command::Undo,
        Command::Undo,
        Command::Undo,
        Command::Redo,
        Command::InsertFootnote {
            at: Some(bpos_top(2, 4)),
        },
        Command::InsertField {
            at: None,
            kind: bridge::FieldKind::Date,
        },
        text(" and"),
        Command::Undo,
        Command::ExitHeaderFooter,
        at(0, 1),
        Command::DeleteAtCaret {
            forward: false,
            by_word: false,
        },
        Command::SelectAll,
        Command::UpdateFields,
        text("nothing"),
        Command::Undo,
    ];
    for step in steps {
        ok(&mut e, step);
        lay(&mut e);
        mirror.follow(&mut e);
    }
}

/// A key in a paragraph with nothing of the page in it reads that alone.
#[test]
fn a_key_reads_its_paragraph_alone() {
    let mut blocks = vec![dated("typed here")];
    blocks.extend((0..200).map(|i| dated(&format!("line {i}, {{D}}, {{PAGE|9}}"))));
    let mut e = opened(of(blocks));
    let mut mirror = Mirror::default();
    mirror.follow(&mut e);
    select(&mut e, bpos_top(0, 5), bpos_top(0, 5));
    ok(
        &mut e,
        Command::InsertText {
            at: None,
            text: "s".into(),
        },
    );
    lay(&mut e);
    mirror.follow(&mut e);
    assert_eq!(e.a11y_cache.as_ref().expect("a mirror").read, 1);
}

/// A comment and a box stay on what they are on, whatever a date in front of
/// them says.
#[test]
fn what_stands_behind_a_date_stays_there() {
    let boxed = with_box(dated("{D} words "), vec![dated("inside")], 2);
    let at = boxed.inline_objects[0].at;
    let mut e = opened(of(vec![boxed]));
    let words = OLD.len() as u32 + 1;
    select(&mut e, bpos_top(0, words), bpos_top(0, words + 5));
    ok(
        &mut e,
        Command::InsertComment {
            range: None,
            text: "why".into(),
            author: "A".into(),
        },
    );
    let mut mirror = Mirror::default();
    mirror.follow(&mut e);
    let A11yNode::Paragraph(p) = &mirror.0[0] else {
        panic!("{:?}", mirror.0);
    };
    let commented = p.runs.iter().filter(|r| !r.comments.is_empty());
    let commented: String = commented.map(|r| r.text.as_str()).collect();
    assert_eq!(commented, "words");
    let boxes = mirror.0.iter().filter_map(|n| match n {
        A11yNode::TextBox(b) => Some(b.id.clone()),
        _ => None,
    });
    assert_eq!(boxes.collect::<Vec<_>>(), [format!("0@{at}")]);
}

/// The messages since the last look, as sentences.
fn said(e: &mut Engine, cmd: Command) -> String {
    ok(e, cmd);
    let sentences = e.announcements().into_iter().map(|evt| match evt {
        Event::Announcement { message, .. } => message,
        other => panic!("{other:?}"),
    });
    sentences.collect::<Vec<_>>().join(" / ")
}

#[test]
fn the_caret_reads_the_date_of_the_page() {
    use MoveDirection as D;
    let mut e = opened(of(vec![dated("On {D} here, {FILENAME|old.docx}")]));
    e.document_name = Some("letter.docx".into());
    lay(&mut e);
    ok(
        &mut e,
        Command::SetCaretReading {
            on: true,
            passed: false,
        },
    );
    e.announcements();
    let go = |direction| Command::MoveCaret {
        direction,
        extend: false,
    };
    let extend = |direction| Command::MoveCaret {
        direction,
        extend: true,
    };
    let all = format!("On {TODAY} here, letter.docx");
    assert_eq!(said(&mut e, go(D::LineEnd)), format!("end of line, {all}"));
    assert_eq!(
        said(&mut e, go(D::LineHome)),
        format!("start of line, {all}")
    );
    let letters: Vec<String> = (0..7).map(|_| said(&mut e, go(D::Right))).collect();
    assert_eq!(letters, ["n", "space", "2", "5", "space", "capital D", "e"]);
    assert_eq!(said(&mut e, extend(D::Right)), "e, selected");

    /* What goes is what one sees: the page's date is the text from then on. */
    ok(&mut e, go(D::Left));
    let back = |forward| Command::DeleteAtCaret {
        forward,
        by_word: false,
    };
    assert_eq!(said(&mut e, back(true)), "e, deleted");
    assert_eq!(said(&mut e, back(false)), "capital D, deleted");
    assert_eq!(
        e.undo.current().blocks[0]
            .as_paragraph()
            .expect("text")
            .text,
        "On 25 cember 2026 here, old.docx"
    );
    let all = "On 25 cember 2026 here, letter.docx";
    assert_eq!(
        said(&mut e, go(D::LineHome)),
        format!("start of line, {all}")
    );
}

/// Right-to-left, with the digits and the months of the language.
#[test]
fn an_arabic_date_leaves_as_the_page_shows_it() {
    let mut p = dated("\u{641}\u{64A} {D} \u{645}");
    p.props.direction = Some(engine::TextDirection::Rtl);
    p.spans = vec![engine::StyleRun {
        start: 0,
        end: p.text.len() as u32,
        style: engine::SpanStyle {
            rtl: Some(true),
            lang: Some(Box::new(engine::Lang {
                bidi: Some("ar-EG".into()),
                ..Default::default()
            })),
            ..Default::default()
        },
    }];
    let mut e = opened(of(vec![p]));
    let painted = live_field_tests::painted(&e).concat();
    /* Painted from left to right, read from right to left. */
    let words: Vec<&str> = painted.split_whitespace().rev().collect();
    let painted = words.join(" ");
    assert!(
        !painted.contains(OLD) && !painted.contains("December"),
        "{painted}"
    );
    ok(&mut e, Command::SelectAll);
    assert_eq!(copy(&mut e), painted);
    assert_eq!(Mirror::default().follow(&mut e), [painted]);
}
