//! Issue #1147 — a table of contents lists the document wherever it stands: in
//! a table cell at any depth, a text box, a header, a note.

use super::*;
use crate::{
    InlineKind, InlineObject, NoteKind, NoteStory, RevisionPick, StoryRoot, Table, TableRow,
    TextBoxStory,
};

const CONTENTS: &str = r#"TOC \o "1-3" \h \z \u"#;
const ANN: ReviewStamp<'static> = ReviewStamp {
    author: "Ann",
    date: "2026-12-24T10:00:00Z",
};

fn block(text: &str, style: &str, fields: Vec<Field>) -> Block {
    Block::Paragraph(Paragraph {
        text: text.into(),
        style_id: (!style.is_empty()).then(|| style.into()),
        fields,
        ..Default::default()
    })
}

fn end_of(span: FieldSpan, start: u32, end: u32) -> Field {
    Field {
        start,
        end,
        instruction: match span {
            FieldSpan::Head => CONTENTS.into(),
            FieldSpan::Tail => String::new(),
        },
        span: Some(span),
        source: None,
    }
}

/// An old list of one entry, as Word writes it: it ends in front of `behind`.
fn old_list(behind: &str) -> Vec<Block> {
    vec![
        block("Gone\t9", "TOC1", vec![end_of(FieldSpan::Head, 0, 6)]),
        block(behind, "", vec![end_of(FieldSpan::Tail, 0, 0)]),
    ]
}

/// A table of one cell with `blocks`.
fn cell(doc: &DocumentTree, blocks: Vec<Block>) -> Block {
    let mut cell = doc.new_table_cell();
    cell.blocks = blocks;
    Block::Table(Table {
        rows: vec![TableRow {
            cells: vec![cell],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

fn anchored(kind: InlineKind) -> Block {
    let mut host = Paragraph {
        text: "\u{FFFC}Host".into(),
        ..Default::default()
    };
    host.inline_objects.push(InlineObject {
        at: 0,
        kind,
        anchor: None,
        source_xml: None,
        drawing: None,
        look: None,
    });
    Block::Paragraph(host)
}

fn text_box(body: Vec<Block>) -> InlineKind {
    InlineKind::TextBox {
        width_emu: 914_400,
        height_emu: 914_400,
        story: Box::new(TextBoxStory {
            body,
            ..Default::default()
        }),
    }
}

/// A heading, `middle`, two headings.
fn around(middle: Vec<Block>) -> DocumentTree {
    let mut blocks = vec![block("One", "Heading1", vec![])];
    blocks.extend(middle);
    blocks.push(block("Two", "Heading1", vec![]));
    blocks.push(block("Three", "Heading2", vec![]));
    DocumentTree::from_blocks(blocks)
}

/// The same with an old list in each kind of place there is, and where.
fn everywhere() -> Vec<(&'static str, DocumentTree, StoryRef, BlockPath)> {
    let empty = DocumentTree::from_text("");
    let list = || old_list("Behind");
    let into = |table: u32, inner: &BlockPath| {
        let step = [PathStep::Block(table), PathStep::Cell { row: 0, col: 0 }];
        let steps = step.into_iter().chain(inner.steps.iter().copied());
        BlockPath {
            steps: steps.collect(),
        }
    };
    let (body, root) = (StoryRef::body(), BlockPath::root());
    let nested = cell(&empty, vec![block("x", "", vec![]), cell(&empty, list())]);
    let mut header = around(vec![]);
    header.headers.insert("rId7".into(), list());
    let reference = InlineKind::FootnoteRef {
        id: 2,
        custom_mark_follows: false,
    };
    let mut note = around(vec![anchored(reference)]);
    let story = NoteStory {
        id: 2,
        body: list(),
        ..Default::default()
    };
    note.footnote_stories.insert(2, story);
    let boxed = StoryRef {
        root: StoryRoot::Body,
        boxes: vec![(BlockPath::top(1), 0)],
    };
    vec![
        (
            "cell",
            around(vec![cell(&empty, list())]),
            body.clone(),
            into(1, &root),
        ),
        (
            "nested cell",
            around(vec![nested]),
            body,
            into(1, &into(1, &root)),
        ),
        (
            "text box",
            around(vec![anchored(text_box(list()))]),
            boxed,
            root.clone(),
        ),
        (
            "header",
            header,
            StoryRef::of(StoryRoot::Header("rId7".into())),
            root.clone(),
        ),
        (
            "note",
            note,
            StoryRef::of(StoryRoot::Note(NoteKind::Footnote, 2)),
            root,
        ),
    ]
}

/// The paragraphs of the list of blocks `home` leads into, in `story`.
fn paragraphs(doc: &DocumentTree, story: &StoryRef, home: &BlockPath) -> Vec<Paragraph> {
    let tree = doc.story_tree(story).expect("its story");
    let there = (0u32..).map_while(|b| tree.block_at(&home.clone().push(PathStep::Block(b))));
    there.filter_map(Block::as_paragraph).cloned().collect()
}

fn texts(doc: &DocumentTree, story: &StoryRef, home: &BlockPath) -> Vec<String> {
    let there = paragraphs(doc, story, home);
    there.into_iter().map(|p| p.text).collect()
}

/// Every place is on the page of its ordinal.
fn pages(at: TocPlace) -> Option<String> {
    Some((at.paragraph + 1).to_string())
}

#[test]
fn a_list_is_brought_up_to_date_wherever_it_stands() {
    for (what, doc, story, home) in everywhere() {
        assert!(doc.has_toc(), "{what}");
        let (updated, changed) = doc.regenerate_tocs(&pages);
        assert!(changed, "{what}");
        let shown = texts(&updated, &story, &home);
        let entry = |n: usize| shown[n].split('\t').next().unwrap_or_default().to_owned();
        assert_eq!(shown.len(), 4, "{what}: {shown:?}");
        assert_eq!([entry(0), entry(1), entry(2)], ["One", "Two", "Three"]);
        assert!(shown[0].ends_with("\t1") && shown[3] == "Behind", "{what}");

        let there = paragraphs(&updated, &story, &home);
        let styles = there.iter().map(|p| p.style_id.as_deref());
        let styles: Vec<Option<&str>> = styles.collect();
        assert_eq!(styles, [Some("TOC1"), Some("TOC1"), Some("TOC2"), None]);
        assert!(
            updated.styles.get("TOC2").is_some(),
            "{what}: it is defined"
        );
        let link = there[1].hyperlinks[0]
            .target
            .trim_start_matches('#')
            .to_owned();
        assert!(updated.bookmark(&link).is_some(), "{what}: it leads there");

        assert!(!updated.regenerate_tocs(&pages).1, "{what}: up to date");
        let places = updated.toc_places(None);
        assert_eq!(places.len(), 3, "{what}: {places:?}");
    }
}

/// What the list says is no heading of the document, and what stands behind it
/// in the cell keeps its comment.
#[test]
fn a_cell_keeps_what_is_beside_its_list() {
    let empty = DocumentTree::from_text("");
    let mut own = vec![block("Contents", "Heading2", vec![])];
    own.extend(old_list("Behind"));
    let mut doc = around(vec![cell(&empty, own)]);
    let at = |b: u32, offset: u32| {
        let home = [PathStep::Block(1), PathStep::Cell { row: 0, col: 0 }];
        LogicalPos::new(block_path_in(&home, b), offset)
    };
    doc.comment_ranges.push(crate::CommentRange {
        id: 1,
        start: at(2, 0),
        end: at(2, 6),
    });
    let (updated, _) = doc.regenerate_tocs(&pages);
    let home = at(0, 0).path.parent();
    let shown = texts(&updated, &StoryRef::body(), &home);
    let first = |text: &String| text.split('\t').next().unwrap_or_default().to_owned();
    let names: Vec<String> = shown.iter().map(first).collect();
    assert_eq!(
        names,
        ["Contents", "One", "Contents", "Two", "Three", "Behind"]
    );
    let range = &updated.comment_ranges[0];
    assert_eq!((&range.start, &range.end), (&at(5, 0), &at(5, 6)));

    /* Of what another cell is merged over nothing is shown. */
    let mut merged = doc.clone();
    let Some(Block::Table(mut table)) = doc.blocks.get(1).cloned() else {
        unreachable!()
    };
    let row = table.rows.get_mut(0).expect("its row");
    row.cells[0].props.v_merge = VMergeRole::Continue;
    merged.blocks.set(1, Block::Table(table));
    assert!(merged.toc_regions().is_empty());
    assert!(!merged.regenerate_tocs(&pages).1);
}

/// The update is recorded there too: taken back it is the old list, accepted
/// the new one.
#[test]
fn an_update_in_review_mode_is_recorded_there() {
    for (what, doc, story, home) in everywhere() {
        let (plain, _) = doc.regenerate_tocs(&pages);
        let (recorded, changed) = doc.with_tocs_recorded(&pages, ANN);
        assert!(changed && recorded.has_revisions(), "{what}");
        let whole = |doc: &DocumentTree| texts(doc, &story, &home);
        let back = recorded.resolve_all_revisions(false);
        assert_eq!(whole(&back), ["Gone\t9", "Behind"], "{what}");
        let kept = recorded.resolve_all_revisions(true);
        assert_eq!(whole(&kept), whole(&plain), "{what}");
        let again = recorded.with_tocs_recorded(&pages, ANN);
        assert!(!again.1, "{what}: up to date");
    }
}

#[test]
fn a_new_list_goes_into_the_cell() {
    let empty = DocumentTree::from_text("");
    let doc = around(vec![cell(&empty, vec![block("Before", "", vec![])])]);
    let home = [PathStep::Block(1), PathStep::Cell { row: 0, col: 0 }];
    let root = BlockPath {
        steps: home.to_vec(),
    };
    let own = |doc: &DocumentTree| texts(doc, &StoryRef::body(), &root);
    for (offset, first, front) in [(0, 0, ""), (3, 1, "Bef"), (6, 1, "Before")] {
        let at = LogicalPos::new(block_path_in(&home, 0), offset);
        let put = doc.insert_toc_at(&at, &TocSwitches::default());
        let (stub, place) = put.expect("a place for it");
        assert_eq!(place, block_path_in(&home, first), "{offset}");
        let (built, changed) = stub.regenerate_tocs_at(Some(&place), &pages);
        assert!(changed);
        let shown = own(&built);
        let list = shown[first as usize..].iter().take(3);
        let names: Vec<&str> = list.filter_map(|t| t.split('\t').next()).collect();
        assert_eq!(names, ["One", "Two", "Three"], "{shown:?}");
        assert!(first == 0 || shown[0] == front, "{shown:?}");
        let mid = LogicalPos::new(block_path_in(&home, first + 1), 1);
        assert!(built.insert_toc_at(&mid, &TocSwitches::default()).is_none());

        let recorded = built.toc_recorded(&place, offset == 3, ANN);
        let back = recorded.resolve_revisions(false, &RevisionPick::All);
        assert_eq!(own(&back), ["Before"], "{offset}");
        assert!(!back.has_toc(), "{offset}");
        let kept = recorded.resolve_revisions(true, &RevisionPick::All);
        assert_eq!(own(&kept), shown, "{offset}");
    }
}
