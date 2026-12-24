//! Issue #1331 — a table that names a built-in table style its file does not
//! define shows without it, and goes on so when another table brings the
//! definition along.

use crate::test_fixtures::settings_docx;
use crate::{read_docx, save_docx};
use engine::{Block, BlockPath, DocumentTree, StoryRef};

const GRID: &str = "TableGrid";

/// "In front.", a table that names "Table Grid" (`changed`: of its
/// `<w:tblPr>`), "Behind.", in a file without that style.
fn file(changed: &str) -> DocumentTree {
    let body = format!(
        "<w:p><w:r><w:t>In front.</w:t></w:r></w:p>\
         <w:tbl><w:tblPr>{changed}</w:tblPr><w:tblGrid><w:gridCol w:w=\"3000\"/></w:tblGrid>\
         <w:tr><w:tc><w:p><w:r><w:t>old</w:t></w:r></w:p></w:tc></w:tr></w:tbl>\
         <w:p><w:r><w:t>Behind.</w:t></w:r></w:p>"
    );
    let bytes = settings_docx(&body, "", "", "");
    read_docx(&bytes).expect("a document").document
}

const NAMES_IT: &str = "<w:tblStyle w:val=\"TableGrid\"/>";

/// Whether the cells of the table at top-level block `at` have lines, and the
/// style it names.
fn lines(doc: &DocumentTree, at: u32) -> (bool, Option<String>) {
    let t = doc.table_at_path(&BlockPath::top(at)).expect("a table");
    let format = doc.table_format(t);
    let cell = format.cell(0, 0).expect("a cell");
    (cell.borders.top.is_some(), t.props.table_style_id.clone())
}

fn reopened(doc: &DocumentTree) -> DocumentTree {
    let bytes = save_docx(doc).expect("saved");
    read_docx(&bytes).expect("reopened").document
}

#[test]
fn a_new_table_leaves_an_older_one_as_it_was() {
    let old = (false, Some(GRID.to_owned()));
    let doc = file(NAMES_IT);
    assert_eq!(lines(&doc, 1), old);
    let out = doc.insert_table(BlockPath::top(3), 2, 2);
    for doc in [&out, &reopened(&out)] {
        assert_eq!(lines(doc, 1), old, "as it was");
        assert_eq!(lines(doc, 3), (true, Some("TableGrid1".to_owned())));
        assert_eq!(doc.table_styles["TableGrid1"].name, "Table Grid");
        assert_eq!(doc.table_style_for(GRID), Some("TableGrid1"));
        let of = doc.builtin_table_style_of("TableGrid1");
        assert_eq!(of.as_deref(), Some(GRID));
        /* The next one takes the same style. */
        let next = doc.insert_table(BlockPath::top(3), 1, 1);
        assert_eq!(lines(&next, 3), (true, Some("TableGrid1".to_owned())));
        assert_eq!(next.table_styles.len(), doc.table_styles.len());
    }
}

/// So does another style given to a table, and one a tracked change names.
#[test]
fn any_style_a_table_names_or_named_stays_without_a_meaning() {
    let change = "<w:tblPrChange w:id=\"7\" w:author=\"Ann\"><w:tblPr>\
                  <w:tblStyle w:val=\"GridTable4-Accent1\"/></w:tblPr></w:tblPrChange>";
    let doc = file(change);
    let new = doc.insert_table(BlockPath::top(3), 2, 2);
    /* Nobody names the style of a new table here: it has Word's own id. */
    assert_eq!(lines(&new, 3), (true, Some(GRID.to_owned())));
    let id = "GridTable4-Accent1";
    let styled = new
        .try_apply_table_style(&BlockPath::top(3), Some(id))
        .expect("changed");
    let (_, named) = lines(&styled, 3);
    assert_ne!(named.as_deref(), Some(id));
    assert_eq!(styled.table_style_for(id), named.as_deref());
    let back = styled.resolve_all_revisions(false);
    assert_eq!(lines(&back, 1), (false, Some(id.to_owned())), "taken back");
    assert_eq!(reopened(&styled).table_style_for(id), named.as_deref());
}

#[test]
fn the_table_itself_shows_the_style_when_it_is_given_it() {
    let doc = file(NAMES_IT);
    let path = BlockPath::top(1);
    let out = doc.try_apply_table_style(&path, Some(GRID)).expect("shown");
    for doc in [&out, &reopened(&out)] {
        assert!(lines(doc, 1).0);
        assert!(doc.try_apply_table_style(&path, Some(GRID)).is_none());
    }
}

/// A header knows its own tables alone: a table put in there takes no name the
/// text has, nor the other way round.
#[test]
fn a_table_in_a_header_leaves_the_text_as_it_was() {
    let (mut doc, rid) = file(NAMES_IT).with_copied_part(true, "");
    doc.body_section.header_refs.default = Some(rid.clone());
    let at = |doc: &DocumentTree| -> StoryRef {
        let refs = doc.story_refs();
        refs.into_iter().nth(1).expect("the header")
    };
    let story = at(&doc);
    let tree = doc.story_tree(&story).expect("the header");
    let edited = tree.insert_table(BlockPath::top(0), 1, 1);
    let out = doc.with_story_edit(&story, &edited).expect("written");
    assert_eq!(lines(&out, 1), (false, Some(GRID.to_owned())));
    let Some(Block::Table(t)) = out.headers[&rid].first() else {
        panic!("the table of the header")
    };
    assert_eq!(t.props.table_style_id.as_deref(), Some("TableGrid1"));
    assert!(
        out.table_format(t)
            .cell(0, 0)
            .unwrap()
            .borders
            .top
            .is_some()
    );
    /* The next edit of the header changes nothing about it. */
    let tree = out.story_tree(&at(&out)).expect("the header");
    let again = out.with_story_edit(&at(&out), &tree).expect("written");
    assert_eq!(again.table_styles.len(), out.table_styles.len());
}
