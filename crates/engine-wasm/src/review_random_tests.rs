//! Many edits after one another with Track Changes on, chosen at random and
//! made on the page a user sees: No Markup reads like the same edits without
//! review mode after every one of them, Accept All leaves exactly the page No
//! Markup showed, and Reject All the document it began with. Where the struck
//! text is on the page, every step that can be undone did something.

use super::review_record_tests::{
    A4, assert_reads_the_same, done, open, p, parts, save, track, without_unused_styles,
};
use super::varied_documents::Rng;
use super::*;
use crate::story_tab_tests::apply;
use format_docx::test_fixtures as fixtures;

/// Every paragraph: its text and what stands in bold, the breaks that go below
/// the objects beside them, how it is set and its list marker.
fn seen(doc: &DocumentTree) -> Vec<String> {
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
        Some(format!(
            "{:?} {bold} {:?} {:?} {:?} {:?} {:?} {:?}",
            para.text,
            para.clearing_breaks(),
            para.props.alignment,
            para.props.indent,
            para.props.spacing,
            para.props.direction,
            para.resolved_marker,
        ))
    };
    (0..).map_while(paragraph).collect()
}

/// The stored document, which list an item is in, and the changes.
fn stored(e: &Engine) -> [Vec<String>; 3] {
    let doc = e.undo.stored();
    let entries = doc.revision_entries();
    let change = |r: &engine::RevisionEntry| format!("{:?} {:?}", r.at, r.revision);
    let list = |i: u32| Some(format!("{:?}", doc.nth_paragraph(i)?.list_item));
    [
        seen(doc),
        (0..).map_while(list).collect(),
        entries.iter().map(change).collect(),
    ]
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
    match rng.below(16) {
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
        13 => Command::InsertTextWrappingBreak,
        14 => Command::SetParagraphProperties {
            range: None,
            patch: bridge::ParagraphPropertiesPatch {
                set: bridge::ParagraphValues {
                    first_line_pt: Some(*rng.pick(&[-18.0, 0.0, 18.0])),
                    before_pt: Some(*rng.pick(&[0.0, 6.0])),
                    ..Default::default()
                },
                from_style: Vec::new(),
            },
        },
        _ => Command::PastePlain {
            text: "pasted\nlines".into(),
        },
    }
}

fn letter() -> Vec<u8> {
    let body = [
        p("The first paragraph of a letter."),
        "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/></w:rPr>\
         <w:t xml:space=\"preserve\">Bold </w:t></w:r><w:r><w:t>and plain.</w:t></w:r></w:p>"
            .to_string(),
        "<w:p/>".to_string(),
        p("One more, and the last."),
    ];
    fixtures::settings_docx(&body.concat(), A4, "", "")
}

/// `SEEDS=3000` tries that many, after a change to what records.
fn seeds() -> u64 {
    let seeds = std::env::var("SEEDS").ok().and_then(|n| n.parse().ok());
    seeds.unwrap_or(100)
}

/// How many paragraphs `doc` has.
fn count(doc: &DocumentTree) -> usize {
    let there = |i: &usize| doc.nth_paragraph(*i as u32).is_some();
    (0..).take_while(there).count()
}

/// Issue #1446 — where the struck text is on the page, the keys go over it:
/// whatever can be undone did something, but for text put in the place of the
/// same text.
#[test]
fn every_step_did_something() {
    let source = letter();
    for seed in 0..seeds() {
        let mut rng = Rng::new(seed + 1);
        let mut e = open(&source);
        track(&mut e, true);
        let mut made = Vec::new();
        for _ in 0..20 {
            let doc = e.undo.stored().clone();
            let count = count(&doc);
            let from = rng.below(count);
            let to = (from + rng.below(2)).min(count - 1);
            let start = place(&mut rng, &doc, from);
            let end = match rng.chance(60) {
                true => start.clone(),
                false => place(&mut rng, &doc, to),
            };
            let (start, end) = ordered(start, end);
            let (caret, range) = (end.clone(), BridgeLogicalRange { start, end });
            let ends = format!("{:?}..{:?}", range.start, range.end);
            done(apply(&mut e, Command::SetSelection { range, caret }));
            let delete = Command::DeleteAtCaret {
                forward: rng.chance(50),
                by_word: rng.chance(30),
            };
            let cmd = match rng.chance(60) {
                true => delete,
                false => command(&mut rng),
            };
            made.push(format!("{ends} {cmd:?}"));
            let puts_in = matches!(
                cmd,
                Command::InsertText { .. }
                    | Command::SplitParagraph { .. }
                    | Command::InsertTextWrappingBreak
                    | Command::PastePlain { .. }
            );
            let changes = |e: &Engine| (e.undo.depth(), e.mutation_seq);
            let (before, was) = (changes(&e), stored(&e));
            done(apply(&mut e, cmd));
            if !puts_in && stored(&e) == was {
                let what = format!("seed {seed}:\n{}", made.join("\n"));
                assert_eq!(changes(&e), before, "{what}");
            }
        }
    }
}

#[test]
fn any_edits_can_be_taken_back_or_kept() {
    let source = letter();
    let before = parts(&save(&mut open(&source)));
    for seed in 0..seeds() {
        let mut rng = Rng::new(seed + 1);
        let mut plain = open(&source);
        let mut e = open(&source);
        track(&mut e, true);
        let view = bridge::MarkupView::NoMarkup;
        done(apply(&mut e, Command::SetMarkupView { view }));
        let mut made = Vec::new();
        for _ in 0..10 {
            let doc = plain.undo.stored().clone();
            let count = count(&doc);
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

            let cmd = command(&mut rng);
            made.push(format!("{:?}..{:?} {cmd:?}", range.start, range.end));
            done(apply(&mut plain, cmd.clone()));
            done(apply(&mut e, cmd));
            let what = || format!("seed {seed}:\n{}", made.join("\n"));
            let (shown, made) = (page(&e), plain.undo.stored());
            assert_eq!(seen(&shown), seen(made), "{}", what());
        }
        let what = format!("seed {seed}:\n{}", made.join("\n"));
        let shown = seen(&page(&e));
        done(apply(&mut e, Command::AcceptAllRevisions));
        assert_eq!(seen(e.undo.stored()), shown, "kept, {what}");
        done(apply(&mut e, Command::Undo));
        done(apply(&mut e, Command::RejectAllRevisions));
        assert_reads_the_same(
            &before,
            &without_unused_styles(parts(&save(&mut e)), &before),
            &format!("taken back, {what}"),
        );
    }
}
