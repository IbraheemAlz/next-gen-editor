//! Issue #871 — a column break in the body: the text behind it goes on at the
//! top of the next column, from the last (or only) column on the next page.
//! With nothing behind it, the paragraph's mark takes a line there (Word's
//! page).
//!
//! The layout ends a line at the break and keeps the character out of every
//! line. The section loop cuts the laid-out paragraph behind those lines and
//! moves the paginator on between the pieces, so each piece is an ordinary
//! fragment of its paragraph. Everywhere else (table cells, notes, text boxes,
//! headers and footers) the break only ends its line.

use super::*;
use engine::text_input::COLUMN_BREAK;

/// The lines of `para_box` that a column break of `text` ends. `text` is what
/// was laid out, `hidden` the parts of it that do not show (issue #857).
fn lines_ended(text: &str, hidden: &[(u32, u32)], para_box: &ParagraphBox) -> Vec<usize> {
    let shows = |at: usize| !hidden.iter().any(|&(s, e)| (s..e).contains(&(at as u32)));
    let mut lines: Vec<usize> = text
        .match_indices(COLUMN_BREAK)
        .filter(|&(at, _)| shows(at))
        .map(|(at, _)| {
            let starts_before = |l: &LineBox| l.source_start as usize <= at;
            para_box.lines.partition_point(starts_before).max(1) - 1
        })
        .collect();
    lines.dedup();
    lines
}

/// `para_box` cut behind each of `lines` (ascending).
fn cut_behind(para_box: ParagraphBox, lines: &[usize]) -> Vec<ParagraphBox> {
    let mut pieces = Vec::with_capacity(lines.len() + 1);
    let mut rest = Some(para_box);
    let mut above = 0;
    for line in lines {
        let Some(whole) = rest.take() else { break };
        let (head, tail) = layout::paginate::split_paragraph_owned(whole, line + 1 - above);
        pieces.extend(head);
        rest = tail;
        above = line + 1;
    }
    pieces.extend(rest);
    pieces
}

/// Push body paragraph `para`, laid out as `para_box` with `(before, after)`
/// around it, column by column.
pub(crate) fn push(
    pag: &mut Paginator<'_>,
    para: &engine::Paragraph,
    para_box: ParagraphBox,
    (before, after): (f32, f32),
    sctx: StyleContext<'_>,
) {
    if !para.text.contains(COLUMN_BREAK) {
        pag.push_block(LayoutBlock::Paragraph(para_box), before, after);
        return;
    }
    let seen = sctx.hidden.visible(para);
    let lines = lines_ended(&para.text, seen.hidden(), &para_box);
    let pieces = cut_behind(para_box, &lines);
    let last = pieces.len() - 1;
    /* Issue #1275 — a paragraph that begins with the break has its first text
    behind it. */
    let first_text = para.text.find(|c| c != COLUMN_BREAK).unwrap_or(0) as u32;
    let mut opening = Some(pag.space_behind_column_break(before));
    for (i, piece) in pieces.into_iter().enumerate() {
        if i > 0 {
            pag.force_column_break();
        }
        let begins = i > 0
            && piece
                .lines
                .first()
                .is_some_and(|l| l.source_start <= first_text);
        let before = match i {
            0 => before,
            _ => opening.take_if(|_| begins).unwrap_or(0.0),
        };
        let after = if i == last { after } else { 0.0 };
        pag.push_block(LayoutBlock::Paragraph(piece), before, after);
    }
}
