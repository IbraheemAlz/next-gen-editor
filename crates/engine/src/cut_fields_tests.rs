//! Issue #1133 — a paragraph mark in the result of a field, and gone again.

use super::*;
use crate::{Block, BlockPath, DocumentTree, LogicalPos};

const DATE: &str = "DATE \\@ \"d MMMM yyyy\"";

fn field(start: u32, end: u32, code: &str) -> Field {
    Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    }
}

fn source(open: &str, close: &str) -> Option<Box<FieldSource>> {
    Some(Box::new(FieldSource {
        instruction: DATE.into(),
        open: open.into(),
        close: close.into(),
        ..FieldSource::default()
    }))
}

/// `Today is 24 December 2026.`, the date a field.
fn today() -> Paragraph {
    Paragraph {
        text: "Today is 24 December 2026.".into(),
        fields: vec![field(9, 25, DATE)],
        ..Paragraph::default()
    }
}

/// Every field as `[its text`, `its text]` or `[its text]`.
fn shown(p: &Paragraph) -> Vec<String> {
    let one = |f: &Field| {
        let text = &p.text[f.start as usize..f.end as usize];
        let begins = f.span != Some(FieldSpan::Tail);
        let ends = f.span != Some(FieldSpan::Head);
        let mark = |on: bool, c: &'static str| if on { c } else { "" };
        [mark(begins, "["), text, mark(ends, "]")].concat()
    };
    p.fields.iter().map(one).collect()
}

#[test]
fn a_cut_field_has_an_end_in_each_half_and_is_whole_again() {
    let p = today();
    let (left, right) = p.split_at(12);
    assert_eq!(
        (shown(&left), shown(&right)),
        (vec!["[24 ".into()], vec!["December 2026]".into()])
    );
    assert_eq!(left.fields[0].instruction, DATE);
    assert_eq!(right.fields[0].instruction, "");
    let mut whole = left.concat(&right);
    assert_eq!(whole.text, p.text);
    assert!(whole.fields[0].is_by_hand());
    whole.corrected_in_review(&p.fields);
    assert_eq!(whole.fields, p.fields);

    /* Beside it nothing is cut. */
    for at in [0, 9, 25, 26] {
        let (left, right) = p.split_at(at);
        assert!(left.fields.iter().chain(&right.fields).all(Field::is_local));
        assert_eq!(left.fields.len() + right.fields.len(), 1, "{at}");
        assert_eq!(left.concat(&right).fields, p.fields, "{at}");
    }
}

/// The markup the file had comes back; an element cannot stand around half a
/// result, and is there again when the result is whole.
#[test]
fn the_markup_of_a_cut_field_comes_back() {
    let runs = source("<w:r>begin</w:r>", "<w:r>end</w:r>");
    let element = source("<w:fldSimple w:instr=\"DATE\">", "</w:fldSimple>");
    for (source, close) in [(runs, "<w:r>end</w:r>"), (element, "")] {
        let mut p = today();
        p.fields[0].source = source;
        let (left, right) = p.split_at(12);
        assert_eq!(left.fields[0].source, p.fields[0].source);
        let end = right.fields[0].source.as_deref();
        assert_eq!(end.map_or(&b""[..], |s| &s.close), close.as_bytes());
        let mut whole = left.concat(&right);
        whole.corrected_in_review(&p.fields);
        assert_eq!(whole.fields, p.fields);
    }
    /* Read from a file, the end stands in the other paragraph. */
    let mut p = today();
    p.fields[0].source = source("<w:r>begin</w:r>", "");
    let (left, mut right) = p.split_at(12);
    right.fields[0].source = source("", "<w:r>end</w:r>");
    let whole = left.concat(&right);
    let own = whole.fields[0].source.as_deref().expect("its markup");
    assert_eq!(
        (&own.open[..], &own.close[..]),
        (&b"<w:r>begin</w:r>"[..], &b"<w:r>end</w:r>"[..])
    );
}

/// A field in another one, both cut; one of them ends at the cut.
#[test]
fn fields_inside_each_other_are_cut_and_joined_in_order() {
    let mut p = today();
    p.fields = vec![
        field(0, 26, "IF 1 = 1"),
        field(9, 25, DATE),
        field(9, 11, "PAGE"),
        field(12, 25, "AUTHOR"),
    ];
    for at in [10, 11, 12, 20] {
        let (left, right) = p.split_at(at);
        let mut whole = left.concat(&right);
        whole.corrected_in_review(&p.fields);
        let mut fields = whole.fields.clone();
        fields.sort_by_key(|f| (f.start, std::cmp::Reverse(f.end)));
        assert_eq!(fields, p.fields, "{at}");
    }
}

/// A table of contents stays a stretch of paragraphs.
#[test]
fn a_table_of_contents_keeps_its_two_ends() {
    let end = |span, start, end, code: &str| Field {
        span: Some(span),
        ..field(start, end, code)
    };
    let text = |text: &str, field| Paragraph {
        text: text.into(),
        fields: vec![field],
        ..Paragraph::default()
    };
    let first = text("One\t1", end(FieldSpan::Head, 0, 5, "TOC \\o"));
    let last = text("Two\t2", end(FieldSpan::Tail, 0, 5, ""));
    let joined = first.concat(&last);
    let spans: Vec<_> = joined.fields.iter().map(|f| f.span).collect();
    assert_eq!(spans, [Some(FieldSpan::Head), Some(FieldSpan::Tail)]);
}

/// Enter in a date and what is typed there; Backspace: one date again, and it
/// says what stands there until it is updated.
#[test]
fn enter_in_a_date_and_backspace() {
    let doc = DocumentTree::from_blocks([Block::Paragraph(today())]);
    let at = LogicalPos::new(BlockPath::top(0), 12);
    let cut = doc.split_paragraph(at).with_whole_fields(&doc);
    assert_eq!(cut.blocks.len(), 2);
    let para = |d: &DocumentTree, i| d.nth_paragraph(i).expect("it").clone();
    assert_eq!(shown(&para(&cut, 0)), ["[24 "]);
    assert_eq!(shown(&para(&cut, 1)), ["December 2026]"]);

    let typed = cut.insert_text(LogicalPos::new(BlockPath::top(1), 0), "or 25 ");
    let end = LogicalPos::new(BlockPath::top(0), 12);
    let joined = typed.delete_range(end, LogicalPos::new(BlockPath::top(1), 0));
    let joined = joined.with_whole_fields(&typed);
    let p = para(&joined, 0);
    assert_eq!(shown(&p), ["[24 or 25 December 2026]"]);
    assert!(p.fields[0].is_by_hand());

    /* A half without the other one is text. */
    let gone = cut.delete_range(
        LogicalPos::new(BlockPath::top(1), 0),
        LogicalPos::new(BlockPath::top(1), 14),
    );
    let gone = gone.with_whole_fields(&cut);
    assert!(para(&gone, 0).fields.is_empty() || !para(&gone, 1).fields.is_empty());
}

/// Issue #1351 — what an update writes anew is one paragraph first; places
/// behind the marks that go are where their text is.
#[test]
fn the_marks_in_a_result_go_ahead_of_an_update() {
    let text = |text: &str| {
        Block::Paragraph(Paragraph {
            text: text.into(),
            ..Paragraph::default()
        })
    };
    let doc = DocumentTree::from_blocks([text("Above"), Block::Paragraph(today()), text("Below")]);
    let top = |b: u32, at: u32| LogicalPos::new(BlockPath::top(b), at);
    let cut = doc.split_paragraph(top(1, 12)).split_paragraph(top(2, 9));
    assert_eq!(cut.blocks.len(), 5);
    let (whole, joined) = cut.with_whole_results(|_, _| true).expect("a cut date");
    assert_eq!(whole.blocks.len(), 3);
    assert_eq!(
        whole.nth_paragraph(1).map(shown),
        Some(vec!["[24 2026]".into()])
    );
    let now = |b: u32, at: u32| {
        let mut at = top(b, at);
        joined.iter().for_each(|one| one.follow(&mut at));
        at
    };
    assert_eq!(now(0, 3), top(0, 3));
    assert_eq!(now(1, 4), top(1, 4));
    assert_eq!(now(2, 4), top(1, 12), "between");
    assert_eq!(now(3, 5), top(1, 17), "behind the date");
    assert_eq!(now(4, 2), top(2, 2));

    /* Not one nobody writes, a locked one, or one with a tracked change. */
    assert!(cut.with_whole_results(|_, _| false).is_none());
    assert!(doc.with_whole_results(|_, _| true).is_none());
    let mut p = today();
    p.fields[0].source = Some(Box::new(FieldSource {
        locked: true,
        ..FieldSource::default()
    }));
    let locked = DocumentTree::from_blocks([Block::Paragraph(p)]).split_paragraph(top(0, 12));
    assert!(locked.with_whole_results(|_, _| true).is_none());
    let changed = cut.tracked_insert_text(top(2, 2), "x", "A".into(), "".into());
    assert!(changed.with_whole_results(|_, _| true).is_none());
}
