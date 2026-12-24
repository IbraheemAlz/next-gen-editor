//! Issues #1094 / #309 / #1124 — plain text of several lines: every line has
//! the look of the paste position, every paragraph the look of the one it goes
//! into, and the lines go in at once.

use crate::*;

const REVIEW: ReviewStamp<'static> = ReviewStamp {
    author: "R",
    date: "2026-12-24T00:00:00Z",
};

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn bold() -> SpanStyle {
    SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    }
}

fn italic() -> SpanStyle {
    SpanStyle {
        italic: Some(true),
        ..SpanStyle::default()
    }
}

/// `text` with the styles of `spans` on it, each up to its end.
fn styled(text: &str, spans: &[(u32, SpanStyle)]) -> Paragraph {
    let mut start = 0;
    let mut p = Paragraph {
        text: text.into(),
        ..Paragraph::default()
    };
    for (end, style) in spans {
        if *style != SpanStyle::default() {
            p.spans.push(StyleRun {
                start,
                end: *end,
                style: style.clone(),
            });
        }
        start = *end;
    }
    p
}

/// A document of `blocks` where Heading1 is followed by Normal.
fn doc(blocks: Vec<Paragraph>) -> DocumentTree {
    let mut d = DocumentTree::from_text("");
    let style = ParagraphStyle {
        id: "Heading1".into(),
        name: "heading 1".into(),
        next: Some("Normal".into()),
        ..ParagraphStyle::default()
    };
    d.styles.insert("Heading1".into(), style);
    d.blocks = blocks.into_iter().map(Block::Paragraph).collect();
    d
}

/// An item of a centred list, as a file has it.
fn item(text: &str) -> Paragraph {
    let own = ParaProperties {
        alignment: Some(Alignment::Center),
        list_item: Some(NumPr {
            num_id: Some(7),
            ilvl: Some(1),
        }),
        ..ParaProperties::default()
    };
    let mut p = Paragraph {
        text: text.into(),
        style_id: Some("Heading1".into()),
        direct_overrides: own,
        mark_style: Some(Box::new(italic())),
        ..Paragraph::default()
    };
    let d = doc(Vec::new());
    d.style_cascade().recompute(&mut p, &d.style_defaults);
    let (props, style_id) = (p.props.clone(), p.style_id.clone());
    let attr = |name: &str, value: &str| SourceAttr {
        name: name.into(),
        value: value.into(),
        ..SourceAttr::default()
    };
    p.source_markup = Some(Box::new(SourceMarkup {
        text_len: p.text.len() as u32,
        attrs: vec![attr("w14:paraId", "AAAA0001"), attr("w:rsidR", "00B1")],
        ppr: Some(SourcePPr {
            xml: "<w:pPr/>".into(),
            props,
            style_id,
            ..SourcePPr::default()
        }),
        ..SourceMarkup::default()
    }));
    p
}

fn paragraphs(d: &DocumentTree) -> Vec<&Paragraph> {
    d.blocks.iter().filter_map(Block::as_paragraph).collect()
}

fn texts(d: &DocumentTree) -> Vec<&str> {
    paragraphs(d).iter().map(|p| p.text.as_str()).collect()
}

/// Where the comments of `d` begin and end.
fn comments(d: &DocumentTree) -> Vec<(LogicalPos, LogicalPos)> {
    let all = d.comment_ranges.iter();
    all.map(|c| (c.start.clone(), c.end.clone())).collect()
}

/// The look of every pasted byte of `lines`, put in at `at` of the first.
fn looks(d: &DocumentTree, at: u32, lines: &[&str]) -> Vec<SpanStyle> {
    let mut seen = Vec::new();
    for (i, (p, line)) in paragraphs(d).iter().zip(lines).enumerate() {
        let from = if i == 0 { at } else { 0 };
        for off in from..from + line.len() as u32 {
            seen.push(p.style_at(off));
        }
    }
    seen
}

/* ---- one look ---- */

#[test]
fn every_line_looks_like_the_place_it_is_pasted_at() {
    let plain = SpanStyle::default;
    for (spans, at, wanted) in [
        ([(3, plain()), (6, bold())], 3, plain()),
        ([(3, bold()), (6, plain())], 3, bold()),
        ([(3, bold()), (6, plain())], 0, bold()),
        ([(3, bold()), (6, italic())], 4, italic()),
        ([(3, bold()), (6, italic())], 6, italic()),
    ] {
        let d = doc(vec![styled("aaabbb", &spans)]);
        for review in [None, Some(REVIEW)] {
            let lines = ["xx", "", "yy", "zz"];
            let (out, caret) = d.paste_lines(pos(0, at), &lines.join("\n"), None, review);
            assert_eq!(caret, pos(3, 2));
            let all = looks(&out, at, &lines);
            assert_eq!(all, vec![wanted.clone(); 6], "at {at}");
            /* The text around it is what it was. */
            let around = [out.nth_paragraph(0).unwrap(), out.nth_paragraph(3).unwrap()];
            for off in 0..6 {
                let (p, here) = match off < at {
                    true => (around[0], off),
                    false => (around[1], off - at + 2),
                };
                let was = d.nth_paragraph(0).unwrap().style_at(off);
                assert_eq!(p.style_at(here), was, "{off}, at {at}");
            }
        }
    }
}

#[test]
fn a_look_that_is_given_is_the_look_of_all_lines() {
    let d = doc(vec![styled("aaabbb", &[(3, bold())])]);
    for text in ["xx\nyy", "xxyy"] {
        for review in [None, Some(REVIEW)] {
            let (out, _) = d.paste_lines(pos(0, 3), text, Some(italic()), review);
            let lines: Vec<&str> = text.split('\n').collect();
            assert_eq!(looks(&out, 3, &lines), vec![italic(); 4]);
        }
    }
}

#[test]
fn lines_pasted_into_a_link_are_no_part_of_it() {
    let link = SpanStyle {
        color: Some([0x11, 0x55, 0xCC, 0xFF]),
        underline: Some(UnderlineStyle::Single),
        ..italic()
    };
    let mut p = styled(
        "see the link here",
        &[(4, bold()), (12, link), (17, bold())],
    );
    p.hyperlinks = vec![Hyperlink {
        start: 4,
        end: 12,
        target: "https://example.org/".into(),
        ..Hyperlink::default()
    }];
    let (out, _) = doc(vec![p]).paste_lines(pos(0, 8), "one\ntwo", None, None);
    assert_eq!(texts(&out), ["see the one", "twolink here"]);
    assert_eq!(looks(&out, 8, &["one", "two"]), vec![italic(); 6]);
    let links = |i| {
        let p: &Paragraph = out.nth_paragraph(i).unwrap();
        p.hyperlinks.iter().map(|l| (l.start, l.end)).collect()
    };
    let halves: [Vec<(u32, u32)>; 2] = [links(0), links(1)];
    assert_eq!(halves, [vec![(4, 8)], vec![(3, 7)]]);
}

/* ---- one paragraph ---- */

/// Its style (not the one that follows it), its list, its own formatting, and
/// what its file says of it; it itself stays who it is.
#[test]
fn every_line_is_a_paragraph_like_the_one_it_goes_into() {
    let target = item("abcd");
    for at in [0, 2, 4] {
        for review in [None, Some(REVIEW)] {
            let d = doc(vec![target.clone()]);
            let (out, _) = d.paste_lines(pos(0, at), "1\n2\n3", None, review);
            let all = paragraphs(&out);
            assert_eq!(all.len(), 3);
            let ids = |p: &Paragraph| -> Vec<String> {
                let attrs = &p.source_markup.as_deref().unwrap().attrs;
                attrs.iter().map(|a| a.value.clone()).collect()
            };
            let itself = if at == 0 { 2 } else { 0 };
            for (i, p) in all.iter().enumerate() {
                assert_eq!(p.style_id, target.style_id, "{i}, at {at}");
                assert_eq!(p.direct_overrides, target.direct_overrides);
                assert_eq!(p.props, target.props);
                assert_eq!(p.list_item, target.list_item);
                let markup = p.source_markup.as_deref().unwrap();
                assert_eq!(markup.text_len as usize, p.text.len());
                let known = target.source_markup.as_deref().unwrap();
                assert_eq!(markup.ppr, known.ppr);
                let mut wanted = ids(&target);
                if i != itself {
                    wanted.remove(0);
                }
                assert_eq!(ids(p), wanted, "{i}, at {at}");
            }
            /* The mark that was there ends the last line, unchanged. */
            assert_eq!(all[2].mark_style, target.mark_style);
            assert_eq!(all[2].props_change(), None);
            let kinds = |p: &Paragraph| p.mark_revisions.len();
            let made = usize::from(review.is_some());
            assert_eq!(
                [kinds(all[0]), kinds(all[1]), kinds(all[2])],
                [made, made, 0]
            );
        }
    }
}

/// In an empty paragraph the marks follow the text, as when it is typed; a
/// review records what becomes of the one that was there.
#[test]
fn the_marks_of_an_empty_paragraph_follow_the_text() {
    let raised = SpanStyle {
        vert_align: Some(VertAlign::Superscript),
        ..bold()
    };
    for review in [None, Some(REVIEW)] {
        let d = doc(vec![styled("", &[])]);
        let (out, _) = d.paste_lines(pos(0, 0), "a\n\nb", Some(raised.clone()), review);
        for p in paragraphs(&out) {
            /* As behind Enter: a mark is never raised (issue #777). */
            assert_eq!(p.mark_style.as_deref(), Some(&bold()), "{}", p.text);
        }
        if review.is_some() {
            let rejected = out.resolve_all_revisions(false);
            let p = rejected.nth_paragraph(0).unwrap();
            assert_eq!((p.text.as_str(), &p.mark_style), ("", &None));
            assert!(!rejected.has_revisions());
        }
    }
}

/// Text put beside hidden text shows, and so do the paragraphs it makes.
#[test]
fn pasted_lines_show() {
    let hidden = SpanStyle {
        vanish: Some(true),
        ..bold()
    };
    let mut p = styled("shown gone", &[(5, italic()), (10, hidden.clone())]);
    p.mark_style = Some(Box::new(hidden));
    let d = doc(vec![p]);
    for at in [5, 7, 10] {
        let lines = ["one", "", "two"];
        let (out, _) = d.paste_lines(pos(0, at), &lines.join("\n"), None, None);
        assert_eq!(looks(&out, at, &lines), vec![italic(); 6], "at {at}");
        let marks: Vec<bool> = paragraphs(&out)
            .iter()
            .map(|p| out.hidden_text().mark(p))
            .collect();
        assert_eq!(marks, [false, false, true]);
    }
}

/* ---- the text around it ---- */

/// The same text, in the same order, as typed with Enter between the lines,
/// and every comment stays on its words.
#[test]
fn lines_go_in_where_typing_puts_them() {
    let text = "alpha beta gamma";
    let base = || {
        let d = doc(vec![
            styled("before", &[]),
            item(text),
            styled("after", &[]),
        ]);
        let (d, _) = d.insert_comment(pos(1, 6), pos(1, 10), "c".into(), "A".into(), "d".into());
        d.insert_comment(pos(2, 0), pos(2, 5), "c".into(), "A".into(), "d".into())
            .0
    };
    for at in 0..=text.len() as u32 {
        for lines in ["x\ny", "\n", "x\n", "\ny", "one\n\ntwo\nthree"] {
            let mut typed = base();
            let mut caret = pos(1, at);
            for (i, line) in lines.split('\n').enumerate() {
                if i > 0 {
                    typed = typed.split_paragraph(caret.clone());
                    caret = LogicalPos::new(bump_last_block_index(&caret.path), 0);
                }
                typed = typed.insert_text(caret.clone(), line);
                caret.offset += line.len() as u32;
            }
            for review in [None, Some(REVIEW)] {
                let what = format!("{lines:?} at {at}");
                let (out, behind) = base().paste_lines(pos(1, at), lines, None, review);
                assert_eq!(texts(&out), texts(&typed), "{what}");
                assert_eq!(behind, caret, "{what}");
                assert_eq!(comments(&out), comments(&typed), "{what}");
                if review.is_some() {
                    let back = out.resolve_all_revisions(false);
                    assert_eq!(texts(&back), texts(&base()), "{what}: rejected");
                    assert_eq!(comments(&back), comments(&base()), "{what}");
                    assert!(!back.has_revisions());
                }
            }
        }
    }
}

/// A line end is `\n`, `\r\n` or `\r`; a document without a paragraph gets one.
#[test]
fn line_ends_and_a_document_without_a_paragraph() {
    let empty = doc(Vec::new());
    let (out, caret) = empty.paste_lines(pos(0, 0), "a\r\nb\rc\n", None, None);
    assert_eq!(texts(&out), ["a", "b", "c", ""]);
    assert_eq!(caret, pos(3, 0));
}

/// Issue #1124 — a long text costs its length: line by line this many take
/// minutes.
#[test]
fn a_long_text_goes_in_at_once() {
    const LINES: usize = 10_000;
    let text = "one line of a log\n".repeat(LINES);
    let mut blocks = vec![item("front"), styled("behind", &[])];
    blocks.resize(2_000, styled("more", &[]));
    let d = doc(blocks);
    for review in [None, Some(REVIEW)] {
        let (out, caret) = d.paste_lines(pos(0, 5), &text, Some(bold()), review);
        assert_eq!(out.blocks.len(), 2_000 + LINES);
        assert_eq!(caret, pos(LINES as u32, 0));
        assert_eq!(out.nth_paragraph(LINES as u32 + 1).unwrap().text, "behind");
    }
}
