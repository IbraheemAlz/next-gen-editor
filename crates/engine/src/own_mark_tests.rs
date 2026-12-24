//! Issue #1110 — a reviewer deletes a paragraph mark that is an insertion of
//! their own (Enter, then Backspace in front of the next line): the joined
//! paragraph ends as without review mode, and a rejection gives the mark that
//! stays its own look back.

use crate::{Block, DocumentTree, LogicalPos, Paragraph, ReviewStamp, RevisionKind, SpanStyle};
use crate::{BlockPath, mutate_paragraph_in_top};

const ME: &str = "R";
const DATE: &str = "2026-12-24T00:00:00Z";
const STAMP: ReviewStamp<'static> = ReviewStamp {
    author: ME,
    date: DATE,
};

fn pos(block: u32, offset: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(block), offset)
}

fn paragraph(doc: &DocumentTree, block: u32) -> &Paragraph {
    doc.nth_paragraph(block).expect("a paragraph")
}

/// The paragraph's mark in bold, recorded when `review` is on.
fn bold_mark(doc: &DocumentTree, block: u32, review: bool) -> DocumentTree {
    let mut out = doc.clone();
    let bold = SpanStyle {
        bold: Some(true),
        ..SpanStyle::default()
    };
    mutate_paragraph_in_top(
        &mut out.blocks,
        &BlockPath::top(block),
        |p: &mut Paragraph| {
            if review {
                p.give_mark_look(Some(Box::new(bold)), STAMP);
            } else {
                p.mark_style = Some(Box::new(bold));
            }
        },
    )
    .expect("a paragraph");
    out
}

/// Backspace in front of line 1.
fn joined(doc: &DocumentTree, review: bool) -> DocumentTree {
    let (start, end) = (pos(0, paragraph(doc, 0).text.len() as u32), pos(1, 0));
    if review {
        doc.tracked_delete_range(start, end, ME.into(), DATE.into())
    } else {
        doc.delete_range(start, end)
    }
}

fn is_bold(p: &Paragraph) -> bool {
    p.mark_style.as_deref().and_then(|m| m.bold) == Some(true)
}

/// `"one two three"` cut into three lines by the reviewer; the last mark is the
/// document's own.
fn three_lines(review: bool) -> DocumentTree {
    let doc = DocumentTree::from_paragraphs(["one two three".to_string(), "end".to_string()]);
    let cut = |doc: &DocumentTree, at: LogicalPos| match review {
        true => doc.tracked_split_paragraph(at, ME, DATE),
        false => doc.split_paragraph(at),
    };
    cut(&cut(&doc, pos(0, 7)), pos(0, 3))
}

/// The mark made bold after the Enter, then deleted: the line that is left ends
/// in bold, whether the mark that stays is the reviewer's or the document's own.
#[test]
fn the_look_of_a_deleted_own_mark_stays_as_without_review_mode() {
    for lines in [3, 2] {
        let with = |review: bool| {
            let mut doc = three_lines(review);
            if lines == 2 {
                doc = joined(&doc, review);
            }
            joined(&bold_mark(&doc, 0, review), review)
        };
        let (plain, tracked) = (with(false), with(true));
        assert!(is_bold(paragraph(&plain, 0)));
        assert!(is_bold(paragraph(&tracked, 0)), "{lines} lines");
        let kinds: Vec<_> = paragraph(&tracked, 0)
            .mark_revisions
            .iter()
            .map(|r| r.kind)
            .collect();
        assert!(kinds.contains(&RevisionKind::FormatChange), "{kinds:?}");

        let accepted = tracked.resolve_all_revisions(true);
        assert_eq!(accepted.blocks.len(), plain.blocks.len());
        for (a, b) in accepted.blocks.iter().zip(plain.blocks.iter()) {
            let (Block::Paragraph(a), Block::Paragraph(b)) = (a, b) else {
                panic!("paragraphs")
            };
            assert_eq!((&a.text, is_bold(a)), (&b.text, is_bold(b)));
        }

        /* Nothing of it is left on the document's own mark. */
        let rejected = tracked.resolve_all_revisions(false);
        assert_eq!(paragraph(&rejected, 0).text, "one two three");
        assert!(!is_bold(paragraph(&rejected, 0)), "{lines} lines");
        assert!(!rejected.has_revisions());
    }
}

/// The other way round: the line behind it was made bold with its mark, the
/// deleted mark was not. The joined line ends as its first half did, and that is
/// how the mark looked at first: no change is left.
#[test]
fn a_restyled_mark_behind_a_deleted_one_ends_as_without_review_mode() {
    let with = |review: bool| {
        let two = joined(&three_lines(review), review);
        joined(&bold_mark(&two, 1, review), review)
    };
    let (plain, tracked) = (with(false), with(true));
    assert!(!is_bold(paragraph(&plain, 0)));
    assert!(!is_bold(paragraph(&tracked, 0)));
    assert!(!tracked.has_revisions(), "all of it was taken back");
}
