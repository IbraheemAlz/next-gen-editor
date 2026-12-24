//! Issue #697 — the low-severity field audit notes, each pinned through
//! the public tree API (restamp, code view, instruction edits, the
//! instruction parser, TOC regeneration).

use crate::{
    Block, BlockPath, Bookmark, DocumentTree, Field, FieldEnv, FieldInstruction, FieldSpan,
    LogicalPos, Paragraph, PathStep, Table, TableCell, TableRow, TocSwitches,
};

fn field(start: u32, end: u32, instruction: &str) -> Field {
    Field {
        start,
        end,
        instruction: instruction.into(),
        span: None,
        source: None,
    }
}

fn para(text: &str, fields: Vec<Field>) -> Paragraph {
    Paragraph {
        text: text.into(),
        fields,
        ..Default::default()
    }
}

/// A one-cell table holding `blocks`.
fn table(blocks: Vec<Block>) -> Block {
    Block::Table(Table {
        rows: vec![TableRow {
            cells: vec![TableCell {
                blocks,
                ..Default::default()
            }],
            ..Default::default()
        }]
        .into(),
        ..Default::default()
    })
}

/// `[Block(0), Cell(0,0), Block(0), Cell(0,0), Block(0)]` — a paragraph
/// in a table nested in a table.
fn nested_path() -> BlockPath {
    let cell = PathStep::Cell { row: 0, col: 0 };
    BlockPath {
        steps: vec![
            PathStep::Block(0),
            cell,
            PathStep::Block(0),
            cell,
            PathStep::Block(0),
        ],
    }
}

fn doc_with(blocks: Vec<Block>) -> DocumentTree {
    let mut doc = DocumentTree::from_text("");
    doc.blocks = blocks.into_iter().collect();
    doc
}

/// Item 1 — F9 / the save restamp and the code view reach a field in a
/// NESTED table (they stopped one cell level down).
#[test]
fn restamp_and_code_view_reach_nested_tables() {
    let inner = table(vec![Block::Paragraph(para(
        "by X",
        vec![field(3, 4, "AUTHOR")],
    ))]);
    let doc = doc_with(vec![table(vec![inner]), Block::Paragraph(para("", vec![]))]);
    let env = FieldEnv {
        author: Some("Ibrahim".into()),
        ..Default::default()
    };
    let out = doc.restamp_fields_with_env(&env);
    let p = out
        .paragraph_at_path(&nested_path())
        .expect("nested paragraph");
    assert_eq!(p.text, "by Ibrahim");
    assert!(p.dirty);
    let Some(Block::Table(outer)) = out.blocks.front() else {
        panic!("outer table")
    };
    assert!(outer.dirty, "the outer table regenerates");
    let Block::Table(inner) = &outer.rows[0].cells[0].blocks[0] else {
        panic!("inner table")
    };
    assert!(inner.dirty, "the inner table regenerates");
    assert!(doc.has_any_fields());
    let cv = doc.to_code_view();
    assert_eq!(
        cv.paragraph_at_path(&nested_path()).unwrap().text,
        "by { AUTHOR }"
    );
}

/// Item 3 — a local field nested in another one's RESULT, both changed:
/// the outer result replaces the whole range (Word), the nested overlay
/// goes with it; only the inner changed: the outer range follows it.
#[test]
fn restamp_of_nested_local_fields_uses_live_ranges() {
    /* "[A <B> C]" — outer QUOTE over 1..10, inner AUTHOR over 4..7. */
    let text = "x[A old C]y";
    let doc = doc_with(vec![Block::Paragraph(para(
        text,
        vec![field(1, 10, "QUOTE outer"), field(4, 7, "AUTHOR")],
    ))]);
    let both = doc.restamp_fields(&mut |site| match site.field.keyword().as_str() {
        "QUOTE" => Some("OUTER".into()),
        "AUTHOR" => Some("Ibrahim".into()),
        _ => None,
    });
    let p = both.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.text, "xOUTERy");
    assert_eq!(p.fields.len(), 1, "{:?}", p.fields);
    assert_eq!((p.fields[0].start, p.fields[0].end), (1, 6));

    let inner_only = doc
        .restamp_fields(&mut |site| (site.field.keyword() == "AUTHOR").then(|| "Ibrahim".into()));
    let p = inner_only.paragraph_at_path(&BlockPath::top(0)).unwrap();
    assert_eq!(p.text, "x[A Ibrahim C]y");
    let outer = p.fields.iter().find(|f| f.keyword() == "QUOTE").unwrap();
    assert_eq!(
        &p.text[outer.start as usize..outer.end as usize],
        "[A Ibrahim C]"
    );
    let inner = p.fields.iter().find(|f| f.keyword() == "AUTHOR").unwrap();
    assert_eq!(&p.text[inner.start as usize..inner.end as usize], "Ibrahim");
}

/// Item 5 — `SetFieldInstruction` normalises the code-view spelling and
/// refuses a kind the field's structure cannot serve.
#[test]
fn set_field_instruction_refuses_unserviceable_kinds_and_unwraps_braces() {
    let doc = doc_with(vec![Block::Paragraph(para(
        "Page 9",
        vec![field(5, 6, "PAGE")],
    ))]);
    let at = LogicalPos::new(BlockPath::top(0), 6);
    /* (c) `{ NUMPAGES }` is stored as `NUMPAGES`. */
    let out = doc
        .set_field_instruction(at.clone(), "  { NUMPAGES \\* Arabic }  ")
        .expect("accepted");
    assert_eq!(
        out.paragraph_at_path(&BlockPath::top(0)).unwrap().fields[0].instruction,
        "NUMPAGES \\* Arabic"
    );
    /* An instruction that merely contains braces is not unwrapped. */
    let out = doc
        .set_field_instruction(at.clone(), "{ A } = { B }")
        .expect("accepted");
    assert_eq!(
        out.paragraph_at_path(&BlockPath::top(0)).unwrap().fields[0].instruction,
        "{ A } = { B }"
    );
    assert!(doc.set_field_instruction(at.clone(), "{ }").is_none());
    /* (a) A local field cannot become a TOC. */
    assert!(
        doc.set_field_instruction(at.clone(), "TOC \\o \"1-3\"")
            .is_none()
    );
    assert!(
        doc.set_field_instruction_at(&BlockPath::top(0), 0, "toc")
            .is_none()
    );
    /* (b) A TOC's Head cannot become another kind; its switches can change. */
    let (toc, _) = doc_with(vec![Block::Paragraph(para("x", vec![]))])
        .insert_toc_at(
            &LogicalPos::new(BlockPath::top(0), 0),
            &TocSwitches::default(),
        )
        .expect("stub");
    let head_at = LogicalPos::new(BlockPath::top(0), 0);
    assert!(toc.set_field_instruction(head_at.clone(), "PAGE").is_none());
    let edited = toc
        .set_field_instruction(head_at, "TOC \\o \"1-2\"")
        .expect("switch edit");
    assert_eq!(edited.toc_regions()[0].instruction, "TOC \\o \"1-2\"");
}

/// Item 8 — the tokenizer: argument-less switches never swallow the next
/// word, an optional level range is taken only when it reads as one, and
/// `\\` / `\"` are escapes inside a quoted argument.
#[test]
fn instruction_parser_switch_arguments_and_quoted_escapes() {
    let ins = FieldInstruction::parse("FILENAME \\p foo");
    assert!(ins.has_switch("p"));
    assert_eq!(ins.switch_arg("p"), None);
    assert_eq!(ins.args, vec!["foo".to_string()]);

    let ins = FieldInstruction::parse("TOC \\h Heading \\o \\n 2-3 \\t \"Title,1\"");
    assert_eq!(ins.switch_arg("h"), None);
    assert_eq!(ins.args, vec!["Heading".to_string()]);
    assert_eq!(ins.switch_arg("o"), None);
    assert_eq!(ins.switch_arg("n"), Some("2-3"));
    assert_eq!(ins.switch_arg("t"), Some("Title,1"));

    let ins = FieldInstruction::parse("PAGEREF _Toc1 \\h \\* MERGEFORMAT");
    assert_eq!(ins.args, vec!["_Toc1".to_string()]);
    assert_eq!(ins.switch_arg("*"), Some("MERGEFORMAT"));

    let ins = FieldInstruction::parse(r#"HYPERLINK "C:\\dir\\f \"q\".docx" \l "Sec""#);
    assert_eq!(ins.args, vec![r#"C:\dir\f "q".docx"#.to_string()]);
    assert_eq!(ins.switch_arg("l"), Some("Sec"));
    /* A lone backslash before another character stays literal. */
    let ins = FieldInstruction::parse(r#"INCLUDETEXT "C:\dir\f.docx""#);
    assert_eq!(ins.args, vec![r#"C:\dir\f.docx"#.to_string()]);
    /* An unterminated quote runs to the end. */
    let ins = FieldInstruction::parse("REF \"abc def");
    assert_eq!(ins.args, vec!["abc def".to_string()]);
}

/// Items 6 / 7 — a `_Toc*` name a table cell / header already holds is
/// never minted again, and an OPEN region (its end deleted) stamps no
/// bookmark on any heading.
#[test]
fn toc_bookmark_names_are_unique_document_wide_and_open_regions_stamp_none() {
    let heading = |text: &str| {
        Block::Paragraph(Paragraph {
            text: text.into(),
            style_id: Some("Heading1".into()),
            ..Default::default()
        })
    };
    let taken = Paragraph {
        text: "cell".into(),
        bookmarks: vec![Bookmark {
            name: "_Toc100000001".into(),
            id: None,
        }],
        ..Default::default()
    };
    let doc = doc_with(vec![heading("Alpha"), table(vec![Block::Paragraph(taken)])]);
    let doc = doc.with_updated_header_part(
        "rH",
        vec![Block::Paragraph(Paragraph {
            text: "head".into(),
            bookmarks: vec![Bookmark {
                name: "_Toc100000002".into(),
                id: None,
            }],
            ..Default::default()
        })],
    );
    let (doc, _) = doc
        .insert_toc_at(
            &LogicalPos::new(BlockPath::top(0), 0),
            &TocSwitches::default(),
        )
        .expect("stub");
    let (out, _) = doc.regenerate_tocs(&|_| Some("1".into()));
    let r = &out.toc_regions()[0];
    let alpha = out.paragraph_at_path(&BlockPath::top(r.last + 1)).unwrap();
    assert_eq!(alpha.text, "Alpha");
    assert_eq!(alpha.bookmarks.len(), 1);
    assert_eq!(alpha.bookmarks[0].name, "_Toc100000003");

    /* An open region: drop the Tail. */
    let (stub, _) = doc_with(vec![heading("Beta")])
        .insert_toc_at(
            &LogicalPos::new(BlockPath::top(0), 0),
            &TocSwitches::default(),
        )
        .expect("stub");
    let mut open = stub.clone();
    let mut p = open.paragraph_at_path(&BlockPath::top(0)).unwrap().clone();
    p.fields.retain(|f| f.span != Some(FieldSpan::Tail));
    open.blocks.set(0, Block::Paragraph(p));
    assert!(!open.toc_regions()[0].closed);
    let (out, changed) = open.regenerate_tocs(&|_| Some("1".into()));
    assert!(
        !changed,
        "an open TOC is neither rebuilt nor stamps headings"
    );
    let beta = out.paragraph_at_path(&BlockPath::top(1)).unwrap();
    assert!(beta.bookmarks.is_empty());
    assert!(!beta.dirty);
}
