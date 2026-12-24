//! Issues #1114 / #373 — the paragraph a paste goes into keeps its look while
//! any text of it is left, and takes the pasted one when it says nothing.

use crate::*;

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

/// A document with a heading and a quotation style and a list.
fn doc(blocks: Vec<Paragraph>) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    for id in ["Heading1", "Quote"] {
        let style = ParagraphStyle {
            id: id.into(),
            name: id.into(),
            para: ParaProperties {
                keep_next: Some(true),
                ..ParaProperties::default()
            },
            ..ParagraphStyle::default()
        };
        d.styles.insert(id.into(), style);
    }
    d.blocks = blocks.into_iter().map(Block::Paragraph).collect();
    d
}

/// A paragraph with everything a mark holds.
fn formatted(text: &str, style: &str) -> Paragraph {
    let own = ParaProperties {
        alignment: Some(Alignment::Center),
        direction: Some(TextDirection::Rtl),
        list_item: Some(NumPr {
            num_id: Some(7),
            ilvl: Some(1),
        }),
        ..ParaProperties::default()
    };
    let mut p = Paragraph {
        text: text.into(),
        style_id: Some(style.into()),
        direct_overrides: own,
        mark_style: Some(Box::new(SpanStyle {
            bold: Some(true),
            ..SpanStyle::default()
        })),
        ..Paragraph::default()
    };
    let d = doc(Vec::new());
    d.style_cascade().recompute(&mut p, &d.style_defaults);
    p
}

fn plain(text: &str) -> Paragraph {
    Paragraph {
        text: text.into(),
        ..Paragraph::default()
    }
}

/// `p` as a file has it: with the identity `id` and a `<w:pPr>` of its own.
fn from_file(mut p: Paragraph, id: &str) -> Paragraph {
    let (props, style_id) = (p.props.clone(), p.style_id.clone());
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: p.text.len() as u32,
        attrs: vec![SourceAttr {
            name: "w14:paraId".into(),
            value: id.into(),
            ..SourceAttr::default()
        }],
        ppr: Some(SourcePPr {
            xml: id.into(),
            props,
            style_id,
            ..SourcePPr::default()
        }),
        ..SourceMarkup::default()
    }));
    p
}

fn id_of(p: &Paragraph) -> Option<&str> {
    let markup = p.source_markup.as_deref()?;
    markup.attrs.first().map(|a| a.value.as_str())
}

#[track_caller]
fn assert_looks_like(p: &Paragraph, look: &Paragraph) {
    assert_eq!(p.style_id, look.style_id, "{}", p.text);
    assert_eq!(p.direct_overrides, look.direct_overrides, "{}", p.text);
    assert_eq!(p.props, look.props, "{}", p.text);
    assert_eq!(p.list_item, look.list_item, "{}", p.text);
    assert_eq!(p.mark_style, look.mark_style, "{}", p.text);
}

fn deleted(mut p: Paragraph, start: u32, end: u32) -> Paragraph {
    p.revisions = vec![Revision {
        start,
        end,
        kind: RevisionKind::Delete,
        author: "R".into(),
        date: "d".into(),
        id: None,
        prev_attrs: None,
        move_name: None,
    }];
    p
}

#[test]
fn a_word_changes_no_paragraph_wherever_it_goes_in() {
    for (target, word) in [
        (formatted("Title", "Heading1"), plain("X")),
        (plain("Title"), formatted("X", "Heading1")),
        (formatted("Title", "Heading1"), formatted("X", "Quote")),
    ] {
        let target = from_file(target, "AAAA0001");
        for at in [0, 2, 5] {
            let d = doc(vec![target.clone()]);
            let (out, caret) = d.insert_rich(pos(0, at), std::slice::from_ref(&word));
            let p = out.nth_paragraph(0).unwrap();
            assert_eq!(caret, pos(0, at + 1));
            assert_looks_like(p, &target);
            assert_eq!(id_of(p), Some("AAAA0001"));
            let ppr = |p: &Paragraph| p.source_markup.as_deref().unwrap().ppr.clone();
            assert_eq!(ppr(p), ppr(&target));
        }
    }
}

#[test]
fn an_empty_paragraph_takes_the_look_of_what_is_pasted() {
    for target in [plain(""), deleted(plain("gone"), 0, 4)] {
        let len = target.text.len() as u32;
        let target = from_file(target, "AAAA0001");
        for at in [0, len] {
            let d = doc(vec![target.clone()]);
            let word = formatted("X", "Quote");
            let (out, _) = d.insert_rich(pos(0, at), std::slice::from_ref(&word));
            let p = out.nth_paragraph(0).unwrap();
            assert_looks_like(p, &word);
            /* It is that paragraph still: a save changes what changed. */
            assert_eq!(id_of(p), Some("AAAA0001"));
        }
    }
}

#[test]
fn what_is_left_of_a_cut_paragraph_keeps_its_look() {
    let target = from_file(formatted("Title", "Heading1"), "AAAA0001");
    let table = Block::Table(Table::default());
    let (a, b) = (formatted("A", "Quote"), formatted("B", "Quote"));
    for middle in [None, Some(table)] {
        let mut blocks = vec![Block::Paragraph(a.clone())];
        blocks.extend(middle);
        blocks.push(Block::Paragraph(b.clone()));
        let last = blocks.len() as u32 - 1;
        let paste = |at| {
            let d = doc(vec![target.clone()]);
            let (out, caret) = d.insert_rich_blocks(pos(0, at), &blocks);
            assert_eq!(caret, pos(last, 1));
            let para = |i: u32| out.paragraph_at_path(&BlockPath::top(i)).unwrap().clone();
            (para(0), para(last))
        };
        /* In front of it: all of it is left. */
        let (first, rest) = paste(0);
        assert_eq!((first.text.as_str(), rest.text.as_str()), ("A", "BTitle"));
        assert_looks_like(&first, &a);
        assert_looks_like(&rest, &target);
        assert_eq!((id_of(&first), id_of(&rest)), (None, Some("AAAA0001")));
        /* In the middle: both halves are still it, one with its identity. */
        let (first, rest) = paste(2);
        assert_eq!((first.text.as_str(), rest.text.as_str()), ("TiA", "Btle"));
        assert_looks_like(&first, &target);
        assert_looks_like(&rest, &target);
        assert_eq!((id_of(&first), id_of(&rest)), (Some("AAAA0001"), None));
        /* Behind it: nothing is left, the last one stays as it came. */
        let (first, rest) = paste(5);
        assert_eq!((first.text.as_str(), rest.text.as_str()), ("TitleA", "B"));
        assert_looks_like(&first, &target);
        assert_looks_like(&rest, &b);
        assert_eq!((id_of(&first), id_of(&rest)), (Some("AAAA0001"), None));
    }
}

#[test]
fn an_empty_paragraph_goes_on_behind_what_is_pasted() {
    let target = from_file(plain(""), "AAAA0001");
    let (a, b) = (formatted("A", "Quote"), formatted("B", "Heading1"));
    let (out, _) = doc(vec![target]).insert_rich(pos(0, 0), &[a.clone(), b.clone()]);
    let (first, rest) = (out.nth_paragraph(0).unwrap(), out.nth_paragraph(1).unwrap());
    assert_looks_like(first, &a);
    assert_looks_like(rest, &b);
    assert_eq!((id_of(first), id_of(rest)), (None, Some("AAAA0001")));
}

/// All of such a copy is in front of the mark it is pasted into.
#[test]
fn a_copy_that_ends_with_a_mark_leaves_the_line_behind_it_alone() {
    let copy = [formatted("A", "Quote"), plain("")];
    for (text, at) in [("", 0), ("Title", 0), ("Title", 2), ("Title", 5)] {
        let target = from_file(formatted(text, "Heading1"), "AAAA0001");
        let (out, caret) = doc(vec![target.clone()]).insert_rich(pos(0, at), &copy);
        assert_eq!(caret, pos(1, 0));
        let line = out.nth_paragraph(1).unwrap();
        assert_eq!(line.text, text[at as usize..]);
        assert_looks_like(line, &target);
    }
}

/// The text a reviewed paste replaces is on its way out: what is pasted looks
/// as it does without review mode.
#[test]
fn text_marked_as_deleted_is_no_text_of_its_own() {
    let target = formatted("Old rest", "Heading1");
    let (a, b) = (formatted("A", "Quote"), formatted("B", "Quote"));
    let d = doc(vec![deleted(target.clone(), 0, 3)]);
    let (out, _) = d.insert_rich(pos(0, 3), &[a.clone(), b.clone()]);
    assert_eq!(out.paragraph_text(0), Some("OldA"));
    assert_looks_like(out.nth_paragraph(0).unwrap(), &a);
    assert_looks_like(out.nth_paragraph(1).unwrap(), &target);
    let d = doc(vec![deleted(target, 3, 8)]);
    let (out, _) = d.insert_rich(pos(0, 3), &[a, b.clone()]);
    assert_eq!(out.paragraph_text(1), Some("B rest"));
    assert_looks_like(out.nth_paragraph(1).unwrap(), &b);
}

#[test]
fn the_characters_a_deletion_leaves() {
    let mut p = deleted(plain("abcdef"), 1, 3);
    p.revisions.push(Revision {
        start: 2,
        end: 4,
        ..p.revisions[0].clone()
    });
    p.revisions.push(Revision {
        kind: RevisionKind::Insert,
        start: 4,
        end: 5,
        ..p.revisions[0].clone()
    });
    let kept: String = p.kept_chars().map(|(_, c)| c).collect();
    assert_eq!(kept, "aef");
}
