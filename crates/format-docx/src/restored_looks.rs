//! What is drawn at letters (issues #1208 / #912) and the ways to fill a line
//! (issue #1271), in a session of a build before version 11.
//!
//! It read `dashLong` as its one dashed line, `distribute` as justified and
//! every choice of ligatures as the usual one, and of the colour of a line
//! under text, or what else a style draws at its letters, nothing. The bytes
//! of the run, of the mark, of the style and of the list level kept them. This
//! build writes what its model says: the next change of the run, of ANY style
//! or of ANY list took them out of the file. So the file's value is taken where
//! the session still has what that build made of it; another one was set since.

use crate::parts::styles::{StyleKind, StyleTable};
use crate::schema::ct_rpr::mark_rpr_style;
use crate::writer::mark_rpr_fragment;
use engine::numbering::LvlDef;
use engine::{
    Alignment, DocumentTree, LetterLook, Ligatures, LinePattern, Paragraph, SpanStyle, StyleRun,
    Typography, UnderlineStyle,
};

/// The one of its five lines such a build read `line` as.
fn older_line(line: UnderlineStyle) -> UnderlineStyle {
    match line.drawn() {
        None => UnderlineStyle::None,
        Some((LinePattern::Solid | LinePattern::Wave, _, true)) => UnderlineStyle::Double,
        Some((LinePattern::Solid, ..)) => UnderlineStyle::Single,
        Some((LinePattern::Wave, ..)) => UnderlineStyle::Wavy,
        Some((LinePattern::Dots, ..)) => UnderlineStyle::Dotted,
        Some(_) => UnderlineStyle::Dashed,
    }
}

fn older_ligatures(kinds: Ligatures) -> Ligatures {
    match kinds.has(Ligatures::STANDARD) {
        true => Ligatures::USUAL,
        false => Ligatures::NONE,
    }
}

fn older_alignment(way: Alignment) -> Option<Alignment> {
    match way {
        Alignment::Distribute => Some(Alignment::Justify),
        Alignment::LowKashida | Alignment::MediumKashida | Alignment::HighKashida => None,
        same => Some(same),
    }
}

/// `look` with the line under the text and the ligatures the `file` says.
fn complete_look(look: &mut SpanStyle, file: &SpanStyle) {
    if let (Some(line), Some(said)) = (look.underline, file.underline) {
        let as_read = line == older_line(said);
        if as_read {
            look.underline = Some(said);
        }
        /* That build kept the colour under another line, too. */
        let at = &mut look.letters;
        if (as_read || line.is_visible())
            && at.line_color.is_none()
            && at.line_color_theme.is_none()
        {
            at.line_color = file.letters.line_color;
            at.line_color_theme
                .clone_from(&file.letters.line_color_theme);
        }
    }
    let kinds = &mut look.typography.ligatures;
    if let Some(said) = file.typography.ligatures
        && *kinds == Some(older_ligatures(said))
    {
        *kinds = Some(said);
    }
}

/// [`complete_look`] for what a style says of its text, with all that is drawn
/// at its letters: no command of such a build changed that in a style.
fn complete_style(look: &mut SpanStyle, file: &SpanStyle) {
    complete_look(look, file);
    let own = std::mem::take(&mut look.letters);
    look.letters = LetterLook {
        line_color: own.line_color,
        line_color_theme: own.line_color_theme,
        ..file.letters.clone()
    };
    look.typography = file.typography.merged_with(look.typography);
}

/// The styles of `doc` and its defaults, as the `file` has them.
pub(crate) fn complete_styles(doc: &mut DocumentTree, file: &StyleTable) {
    let of = |id: &str, kind: StyleKind| file.by_id.get(id).filter(|def| def.kind == kind);
    complete_style(&mut doc.style_run_defaults, &file.defaults.run);
    for (id, style) in doc.styles.iter_mut() {
        if let Some(def) = of(id, StyleKind::Paragraph) {
            complete_style(&mut style.run, &def.run);
        }
    }
    for (id, style) in doc.char_styles.iter_mut() {
        if let Some(def) = of(id, StyleKind::Character) {
            complete_style(&mut style.run, &def.run);
        }
    }
    doc.complete_style_alignments(|id, own| {
        let said = of(id, StyleKind::Paragraph)?.para.alignment?;
        /* `thaiDistribute`, justified to this build, was nothing to it. */
        let thai = own.is_none() && said == Alignment::Justify;
        (thai || own == older_alignment(said)).then_some(said)
    });
}

/// What such a build read of the look `said`.
fn older_look(said: &SpanStyle) -> SpanStyle {
    let typography = Typography {
        kern_from_half_pt: said.typography.kern_from_half_pt,
        ligatures: said.typography.ligatures.map(older_ligatures),
        ..Typography::default()
    };
    SpanStyle {
        underline: said.underline.map(older_line),
        letters: LetterLook::default(),
        typography,
        ..said.clone()
    }
}

/// The look of the numbers of `level`, unless somebody gave it another one. The
/// next change of a list compares all levels with the file's.
pub(crate) fn complete_level(level: &mut LvlDef, file: &LvlDef) {
    let Some(said) = file.marker_style.as_deref() else {
        return;
    };
    if *level
        .marker_style
        .as_deref()
        .unwrap_or(&SpanStyle::default())
        == older_look(said)
    {
        level.marker_style = Some(Box::new(said.clone()));
    }
}

/// `p` with the look of its runs and of its mark as their bytes say it.
pub(crate) fn complete_paragraph(mut p: Paragraph) -> Paragraph {
    if let Some(said) = mark_rpr_fragment(&p.props).map(mark_rpr_style)
        && let Some(look) = p.mark_style.as_deref_mut()
    {
        complete_look(look, &said);
    }
    let len = p.text.len();
    let markup = p.source_markup.as_deref_mut();
    let Some(markup) = markup.filter(|m| m.offsets_valid(len)) else {
        return p;
    };
    let mut completed: Vec<(u32, u32, SpanStyle)> = Vec::new();
    for run in &mut markup.runs {
        let Some(said) = run.rpr.as_deref().map(mark_rpr_style) else {
            continue;
        };
        let before = run.style.clone();
        complete_look(&mut run.style, &said);
        if run.style != before {
            completed.push((run.start, run.end, said));
        }
    }
    if !completed.is_empty() {
        let spans = std::mem::take(&mut p.spans);
        let pieces = spans.into_iter().flat_map(|span| cut(span, &completed));
        p.spans = pieces.collect();
    }
    p
}

/// `span` in pieces, each with the look of the run it is in: that build had one
/// span where two runs looked the same to it.
fn cut(span: StyleRun, runs: &[(u32, u32, SpanStyle)]) -> Vec<StyleRun> {
    let mut pieces = Vec::new();
    let mut at = span.start;
    let mut push = |start: u32, end: u32, style: SpanStyle| {
        if start < end {
            pieces.push(StyleRun { start, end, style });
        }
    };
    let first = runs.partition_point(|run| run.1 <= span.start);
    for (start, end, said) in runs[first..].iter().take_while(|run| run.0 < span.end) {
        let (from, to) = ((*start).max(at), (*end).min(span.end));
        if from < to {
            push(at, from, span.style.clone());
            let mut look = span.style.clone();
            complete_look(&mut look, said);
            push(from, to, look);
            at = to;
        }
    }
    push(at, span.end, span.style);
    pieces
}

#[cfg(test)]
#[path = "restored_looks_tests.rs"]
mod tests;
