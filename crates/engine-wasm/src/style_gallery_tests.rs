//! Issue #658 — `Command::GetStyleGallery` through `Engine::apply`: the
//! style menu's list for a document read from `.docx`, and the latent
//! built-ins of an engine-authored one. The order / filter rules
//! themselves are pinned in `engine::style_gallery_tests`.

use super::*;
use format_docx::test_fixtures::styles_patch_docx;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn gallery(e: &mut Engine) -> Vec<bridge::StyleGalleryEntry> {
    match block_on(e.apply(Command::GetStyleGallery)) {
        Event::StyleGallery {
            paragraph_styles, ..
        } => paragraph_styles,
        other => panic!("expected StyleGallery, got {other:?}"),
    }
}

/// `styles_patch_docx`: `Normal` (default, qFormat), `Heading1`
/// (`heading 1`, uiPriority 9, qFormat, 16 pt, a colour), the custom
/// `Quote2` (`Zitat & Quelle`, no qFormat, italic). The menu lists the
/// quick styles first — the latent `No Spacing`, `Heading 2` / `Heading 3`,
/// `Title`, `Subtitle`, quotes and `List Paragraph` among them (#1016) — then
/// "More": the latent `Heading 4`–`9` and the custom style.
#[test]
fn a_word_document_lists_its_styles_quick_first_with_display_names() {
    let doc = format_docx::read_docx(&styles_patch_docx())
        .expect("read")
        .document;
    let mut e = crate::tests::test_engine_with_doc(doc);
    let rows = gallery(&mut e);
    let listed: Vec<(&str, &str, bool, bool)> = rows
        .iter()
        .map(|r| (r.id.as_str(), r.name.as_str(), r.quick, r.latent))
        .collect();
    assert_eq!(
        listed,
        [
            ("Normal", "Normal", true, false),
            ("NoSpacing", "No Spacing", true, true),
            ("Heading1", "Heading 1", true, false),
            ("Heading2", "Heading 2", true, true),
            ("Heading3", "Heading 3", true, true),
            ("Title", "Title", true, true),
            ("Subtitle", "Subtitle", true, true),
            ("Quote", "Quote", true, true),
            ("IntenseQuote", "Intense Quote", true, true),
            ("ListParagraph", "List Paragraph", true, true),
            ("Heading4", "Heading 4", false, true),
            ("Heading5", "Heading 5", false, true),
            ("Heading6", "Heading 6", false, true),
            ("Heading7", "Heading 7", false, true),
            ("Heading8", "Heading 8", false, true),
            ("Heading9", "Heading 9", false, true),
            ("Quote2", "Zitat & Quelle", false, false),
        ]
    );
    assert!(rows[0].is_default && rows.iter().skip(1).all(|r| !r.is_default));
    let heading = rows[2].preview.as_ref().expect("a defined style previews");
    assert_eq!(heading.font_size_pt, Some(16.0));
    assert!(
        heading
            .color
            .is_some_and(|c| (c.r, c.g, c.b) == (0x2F, 0x54, 0x96))
    );
    let quote = rows[16].preview.as_ref().expect("preview");
    assert!(quote.italic && !quote.bold && !quote.underline);
    assert_eq!(
        quote.font_size_pt,
        Some(11.0),
        "docDefaults' 22 half-points"
    );
    /* #785 — a latent entry previews Word's definition: Heading 2, 16 pt. */
    let latent = rows[3].preview.as_ref().expect("a latent entry previews");
    assert_eq!(latent.font_size_pt, Some(16.0));
}

/// The query is read-only: the document's mutation counter and the undo
/// depth do not move, and asking twice answers the same list.
#[test]
fn the_query_changes_nothing() {
    let doc = format_docx::read_docx(&styles_patch_docx())
        .expect("read")
        .document;
    let mut e = crate::tests::test_engine_with_doc(doc);
    let before = e.document_mutation_seq();
    let depth = e.undo.depth();
    let first = gallery(&mut e);
    let second = gallery(&mut e);
    assert_eq!(e.document_mutation_seq(), before);
    assert_eq!(e.undo.depth(), depth);
    let ids =
        |rows: &[bridge::StyleGalleryEntry]| rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids(&first), ids(&second));
}

/// An engine-authored document (no style table): the latent built-ins,
/// `Normal` standing in as the default.
#[test]
fn the_seeded_document_offers_the_latent_built_ins() {
    let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("seed"));
    let rows = gallery(&mut e);
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "Normal",
            "NoSpacing",
            "Heading1",
            "Heading2",
            "Heading3",
            "Title",
            "Subtitle",
            "Quote",
            "IntenseQuote",
            "ListParagraph",
            "Heading4",
            "Heading5",
            "Heading6",
            "Heading7",
            "Heading8",
            "Heading9",
        ]
    );
    assert!(rows[0].is_default && rows.iter().all(|r| r.latent));
    assert!(rows[..10].iter().all(|r| r.quick) && rows[10..].iter().all(|r| !r.quick));
}

/// Issue #801 — the character styles ride the same reply, the default one
/// (applying it clears) first, each with the look a row is drawn in.
#[test]
fn the_reply_lists_the_character_styles_too() {
    let mut e = crate::tests::test_engine_with_doc(DocumentTree::from_text("seed"));
    let rows = match block_on(e.apply(Command::GetStyleGallery)) {
        Event::StyleGallery {
            character_styles, ..
        } => character_styles,
        other => panic!("expected StyleGallery, got {other:?}"),
    };
    let ids: Vec<&str> = rows.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "DefaultParagraphFont",
            "SubtleEmphasis",
            "Emphasis",
            "IntenseEmphasis",
            "Strong",
            "SubtleReference",
            "IntenseReference",
            "BookTitle",
        ]
    );
    assert!(rows[0].is_default && rows[1..].iter().all(|r| r.quick && r.latent));
    let look = |i: usize| rows[i].preview.as_ref().expect("a preview");
    assert!(look(2).italic && !look(2).bold);
    assert!(look(4).bold && !look(4).small_caps);
    assert!(look(6).bold && look(6).small_caps && !look(6).caps && !look(6).strike);
}
