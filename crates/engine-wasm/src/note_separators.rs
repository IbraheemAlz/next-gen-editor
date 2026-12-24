//! Issue #928 — the separators over a document's notes.
//!
//! They are ordinary paragraphs of the notes part, laid out through the same
//! pipeline as the notes themselves: a separator in the older template's
//! "Normal" takes its 10 pt after and its 1.15 lines, one in a right-to-left
//! style has its line on the right, an indented one is indented. A document
//! that has none gets the one the writer saves with it.

use super::*;
use engine::{NoteKind, NoteType};
use layout::{NoteSeparator, NoteSeparators};

/// The separators of `doc`, in layout units; `None` for a document without
/// notes.
pub(super) fn of_document(
    doc: &DocumentTree,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
    cache: &mut LayoutCache,
) -> Option<NoteSeparators> {
    let has_notes = [NoteKind::Footnote, NoteKind::Endnote]
        .iter()
        .flat_map(|&kind| doc.note_stories(kind).values())
        .any(|s| s.note_type == NoteType::Normal);
    if !has_notes {
        return None;
    }
    let mut pair = |kind| {
        [NoteType::Separator, NoteType::ContinuationSeparator].map(|note_type| {
            let story = doc.special_note(kind, note_type);
            separator(doc, story, fonts, cfg, scale, sctx, cache)
        })
    };
    Some(NoteSeparators {
        footnotes: pair(NoteKind::Footnote),
        endnotes: pair(NoteKind::Endnote),
    })
}

fn separator(
    doc: &DocumentTree,
    story: Option<&engine::NoteStory>,
    fonts: &FontStack,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
    cache: &mut LayoutCache,
) -> NoteSeparator {
    let own;
    let body: &[engine::Block] = match story {
        Some(s) => &s.body,
        None => {
            own = [engine::Block::Paragraph(written_separator(doc))];
            &own
        }
    };
    /* Its lines are empty: the width decides nothing. */
    let width = engine::PageGeometry::a4().content_width() * scale;
    let laid = layout_note_blocks(body, width, fonts, cfg, scale, sctx, cache, None);
    let height = layout::boxes::stacked_height(&laid);
    let first = laid.first().map_or(0.0, |b| b.origin().y + b.size().height);
    let ((insets, left_share), exact) = match body.first() {
        Some(engine::Block::Paragraph(p)) => {
            let exact = match p.props.line_height {
                Some(engine::LineHeight::Exact { twips }) => Some(twips_to_layout_px(twips, 1.0)),
                _ => None,
            };
            (side(p, cfg, scale, sctx), exact)
        }
        _ => (((0.0, 0.0), 0.0), None),
    };
    NoteSeparator {
        height,
        rise: story
            .is_none_or(holds_its_line)
            .then_some(height - first + layout::note_rule_rise(exact) * scale),
        insets,
        left_share,
    }
}

/// The separator a document without one is saved with (`format_docx`,
/// `notes_part_xml`): it looks the same before and after.
fn written_separator(doc: &DocumentTree) -> engine::Paragraph {
    let mut p = doc.new_paragraph();
    p.direct_overrides.spacing_zero.after = true;
    p.direct_overrides.line_height = Some(engine::LineHeight::Auto { twips: 240 });
    doc.style_cascade().recompute(&mut p, &doc.style_defaults);
    p
}

/// Where the paragraph puts its line: the indents on the page's left and
/// right, and how much of the room between them lies to the line's left.
fn side(
    p: &engine::Paragraph,
    cfg: &RenderConfig,
    scale: f32,
    sctx: StyleContext,
) -> ((f32, f32), f32) {
    let rtl = resolve_base_direction(p, cfg, sctx) == ShapingDirection::Rtl;
    let (start, end, first_line, hanging) = effective_layout_indents(p, scale);
    let start = start + first_line - hanging;
    let insets = if rtl { (end, start) } else { (start, end) };
    let share = match p.props.alignment.map_or(cfg.alignment, layout_align) {
        Alignment::Center => 0.5,
        Alignment::End => f32::from(u8::from(!rtl)),
        Alignment::Start | Alignment::Justify => f32::from(u8::from(rtl)),
    };
    (insets, share)
}

/// Whether the story still has the line in it (`<w:separator/>`,
/// `<w:continuationSeparator/>`): a document may have taken it out, and then
/// nothing stands between the text and the notes but the paragraph.
fn holds_its_line(story: &engine::NoteStory) -> bool {
    let Some(xml) = story.source_xml.as_deref() else {
        return true;
    };
    let xml = String::from_utf8_lossy(xml);
    /* The element, not the `w:type` of the story, which has the same name. */
    ["separator", "continuationSeparator"].iter().any(|name| {
        xml.match_indices(name).any(|(at, _)| {
            xml[..at].ends_with([':', '<'])
                && xml[at + name.len()..].starts_with(['/', '>', ' ', '\t', '\r', '\n'])
        })
    })
}
