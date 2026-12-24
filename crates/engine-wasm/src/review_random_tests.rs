//! Many edits after one another with Track Changes on, chosen at random and
//! made on the page a user sees: No Markup reads like the same edits without
//! review mode after every one of them, Accept All leaves exactly the page No
//! Markup showed, and Reject All the document it began with.

use super::review_record_tests::{
    A4, assert_reads_the_same, done, open, p, parts, save, track, without_unused_styles,
};
use super::varied_documents::Rng;
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures as fixtures;

/// Every paragraph: its text and what stands in bold; with `set` also how it
/// is set and its list marker. (Two joined paragraphs may be set differently
/// with and without review mode: one that is deleted to its last letter goes
/// as a whole, and the one behind it keeps its own properties.)
fn seen(doc: &DocumentTree, set: bool) -> Vec<String> {
    let paragraph = |i: usize| -> Option<String> {
        let para = doc.nth_paragraph(i as u32)?;
        let bold: String = para
            .text
            .char_indices()
            .map(|(at, _)| {
                let run = para
                    .spans
                    .iter()
                    .find(|s| (s.start..s.end).contains(&(at as u32)));
                match run.and_then(|s| s.style.bold) {
                    Some(true) => 'b',
                    _ => '.',
                }
            })
            .collect();
        if !set {
            return Some(format!("{:?} {bold}", para.text));
        }
        Some(format!(
            "{:?} {bold} {:?} {:?} {:?} {:?}",
            para.text,
            para.props.alignment,
            para.props.indent,
            para.props.direction,
            para.resolved_marker,
        ))
    };
    (0..).map_while(paragraph).collect()
}

/// The document on the page.
fn page(e: &Engine) -> DocumentTree {
    match e.lens() {
        Some(lens) => (**lens.shown()).clone(),
        None => e.undo.stored().clone(),
    }
}

fn place(rng: &mut Rng, doc: &DocumentTree, block: usize) -> BridgeLogicalPos {
    let text = &doc.nth_paragraph(block as u32).expect("a paragraph").text;
    let stops: Vec<usize> = text
        .char_indices()
        .map(|(i, _)| i)
        .chain([text.len()])
        .collect();
    bpos_top(block as u32, *rng.pick(&stops) as u32)
}

fn command(rng: &mut Rng) -> Command {
    use bridge::Alignment as A;
    let delete = |forward, by_word| Command::DeleteAtCaret { forward, by_word };
    match rng.below(14) {
        0..=3 => Command::InsertText {
            at: None,
            text: rng
                .pick(&["x", "new words", " ", "\u{0643}\u{062A}\u{0628}"])
                .to_string(),
        },
        4 | 5 => Command::SplitParagraph { at: None },
        6 => delete(false, false),
        7 => delete(true, false),
        8 => delete(rng.chance(50), true),
        9 => Command::ToggleFormatting {
            attr: bridge::FormattingToggle::Bold,
            underline_style: None,
        },
        10 => Command::SetParagraphAlign {
            range: None,
            align: *rng.pick(&[A::Center, A::End, A::Justify, A::Start]),
        },
        11 => Command::SetParagraphIndent {
            range: None,
            start_pt: Some(*rng.pick(&[0.0, 18.0, 36.0])),
            end_pt: Some(0.0),
            first_line_pt: Some(0.0),
        },
        12 => Command::ToggleList {
            range: None,
            kind: bridge::ListKind::Bullet,
        },
        _ => Command::PastePlain {
            text: "pasted\nlines".into(),
        },
    }
}

#[test]
fn any_edits_can_be_taken_back_or_kept() {
    let body = [
        p("The first paragraph of a letter."),
        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr>\
         <w:t xml:space=\"preserve\">Bold </w:t></w:r><w:r><w:t>and plain.</w:t></w:r></w:p>"
            .to_string(),
        "<w:p/>".to_string(),
        p("One more, and the last."),
    ];
    let source = fixtures::settings_docx(&body.concat(), A4, "", "");
    let before = parts(&save(&mut open(&source)));
    for seed in 0..100 {
        let mut rng = Rng::new(seed + 1);
        let mut plain = open(&source);
        let mut e = open(&source);
        track(&mut e, true);
        let view = bridge::MarkupView::NoMarkup;
        done(apply(&mut e, Command::SetMarkupView { view }));
        let mut made = Vec::new();
        for _ in 0..10 {
            let doc = plain.undo.stored().clone();
            let count = (0..)
                .take_while(|i| doc.nth_paragraph(*i as u32).is_some())
                .count();
            let from = rng.below(count);
            let to = match rng.below(5) {
                0 => (from + 1).min(count - 1),
                _ => from,
            };
            let start = place(&mut rng, &doc, from);
            let end = match rng.chance(50) {
                true => start.clone(),
                false => place(&mut rng, &doc, to),
            };
            let (start, end) = ordered(start, end);
            let select = |range: BridgeLogicalRange| Command::SetSelection {
                caret: range.end.clone(),
                range,
            };
            let range = BridgeLogicalRange { start, end };
            done(apply(&mut plain, select(range.clone())));
            /* A click names a place on the page; the command finds the
            selection where the click left it. */
            let caret = range.end.clone();
            e.in_view(|e| done(e.do_set_selection(range.clone(), caret)));
            let sel = e.selection.clone().expect("a selection");
            let (start, end) = ordered(sel.anchor, sel.caret);
            done(apply(&mut e, select(BridgeLogicalRange { start, end })));

            let shown = page(&e);
            let same = [from, to].iter().all(|i| {
                let own = |doc: &DocumentTree| {
                    let p = doc.nth_paragraph(*i as u32)?;
                    let bold = p.mark_style.as_ref().and_then(|m| m.bold);
                    let types = bold.filter(|bold| p.text.is_empty() && *bold);
                    Some((p.list_item, p.shown_indent(), types))
                };
                own(&shown) == own(&doc)
            });
            let cmd = match command(&mut rng) {
                /* Of two joined paragraphs another one can stay in review
                mode, and what these do hangs on its list, its indent or the
                look typed into it. */
                Command::SplitParagraph { .. }
                | Command::DeleteAtCaret { .. }
                | Command::InsertText { .. }
                | Command::PastePlain { .. }
                    if !same =>
                {
                    continue;
                }
                /* Issue #1094: without review mode the last line looks like the
                text behind the selection. */
                Command::PastePlain { .. } if range.start != range.end => {
                    Command::SplitParagraph { at: None }
                }
                cmd => cmd,
            };
            made.push(format!("{:?}..{:?} {cmd:?}", range.start, range.end));
            done(apply(&mut plain, cmd.clone()));
            done(apply(&mut e, cmd));
            let what = || format!("seed {seed}:\n{}", made.join("\n"));
            let (shown, made) = (page(&e), plain.undo.stored());
            assert_eq!(seen(&shown, false), seen(made, false), "{}", what());
        }
        let what = format!("seed {seed}:\n{}", made.join("\n"));
        let shown = seen(&page(&e), true);
        done(apply(&mut e, Command::AcceptAllRevisions));
        assert_eq!(seen(e.undo.stored(), true), shown, "kept, {what}");
        done(apply(&mut e, Command::Undo));
        done(apply(&mut e, Command::RejectAllRevisions));
        assert_reads_the_same(
            &before,
            &without_unused_styles(parts(&save(&mut e)), &before),
            &format!("taken back, {what}"),
        );
    }
}
