//! Issues #630 / #432 acceptance — driven through real `Command`s on
//! `Engine::new_headless` (`fuzz-native`), on
//! `format_docx::test_fixtures::list_style_numbering_docx`:
//!
//! - #630: `ApplyStyle ListBullet` / `Heading1` lays the paragraph out
//!   WITH the style's list marker at once (it used to appear only after
//!   save + reopen), `ToggleList Off` on a style-bound item takes it out
//!   for good, and the session's layout — markers, geometry, every
//!   paragraph's properties — is the one `SaveDocx` + reopen produces.
//! - #432: a border set by `SetParagraphBorders` survives an `ApplyStyle`
//!   and a save + reopen (it is the paragraph's direct `<w:pBdr>` now).

use super::*;
use bridge::{BridgeBorderStroke, BridgeBorderStyle};
use format_docx::test_fixtures::{LIST_STYLE_TEXTS, list_style_numbering_docx};

fn top(idx: u32) -> BridgeBlockPath {
    BridgeBlockPath::top(idx)
}

fn range(block: u32) -> BridgeLogicalRange {
    let at = BridgeLogicalPos {
        path: top(block),
        offset: 0,
    };
    BridgeLogicalRange {
        start: at.clone(),
        end: at,
    }
}

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = e.apply_sync(cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = Engine::new_headless(DocumentTree::new());
    let evt = e.apply_sync(Command::OpenDocument {
        bytes,
        format: DocFormat::Docx,
        name: None,
        defaults: None,
        limits: None,
        password: None,
    });
    assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
    e
}

fn apply_style(e: &mut Engine, block: u32, style: &str) {
    ok(
        e,
        Command::ApplyStyle {
            range: Some(range(block)),
            style_id: Some(style.into()),
        },
    );
}

/// What the laid-out body shows per paragraph: its marker text and its
/// borders, in document order.
type Shown = Vec<(Option<String>, Option<engine::CellBorders>)>;

fn shown(e: &Engine) -> (Shown, u64, usize) {
    let (pages, ..) = e.build_pages(1.0, false, None).expect("layout");
    let mut out = Vec::new();
    for page in &pages {
        for b in &page.blocks {
            if let layout::LayoutBlock::Paragraph(p) = b {
                out.push((
                    p.marker.as_ref().map(|m| m.text.clone()),
                    p.borders.as_ref().map(|b| b.strokes.clone()),
                ));
            }
        }
    }
    (out, layout::geometry_fingerprint(&pages), pages.len())
}

fn all_props(
    doc: &DocumentTree,
) -> Vec<(String, engine::ParaProperties, Option<engine::ListItem>)> {
    let mut out = Vec::new();
    engine::for_each_paragraph_nested(doc.blocks.iter(), &mut |_, p| {
        out.push((p.text.clone(), p.props.clone(), p.list_item));
    });
    out
}

/// Save through the live editor's path and open the bytes again: the
/// re-opened document lays out exactly as the session did.
fn assert_reopens_identically(e: &mut Engine, what: &str) -> Engine {
    let session = shown(e);
    let Event::DocumentSaved { bytes, .. } = e.apply_sync(Command::SaveDocx) else {
        panic!("{what}: SaveDocx did not answer DocumentSaved");
    };
    let reopened = open(bytes);
    assert_eq!(
        all_props(reopened.undo.current()),
        all_props(e.undo.current()),
        "{what}: every paragraph re-reads to the properties and list it had"
    );
    let again = shown(&reopened);
    assert_eq!(again.0, session.0, "{what}: markers / borders moved");
    assert_eq!(again.2, session.2, "{what}: page count moved");
    assert_eq!(again.1, session.1, "{what}: the geometry moved");
    reopened
}

#[test]
fn a_list_style_shows_its_marker_at_once_and_reopens_identically() {
    let mut e = open(list_style_numbering_docx());
    let (before, ..) = shown(&e);
    assert_eq!(before.len(), LIST_STYLE_TEXTS.len());
    assert_eq!(before[0].0, None, "the introduction is no list item");
    assert_eq!(
        before[1].0.as_deref(),
        Some("1."),
        "Heading1 numbers itself"
    );
    apply_style(&mut e, 0, "ListBullet");
    apply_style(&mut e, 4, "Heading1");
    let (after, ..) = shown(&e);
    assert_eq!(
        after[0].0.as_deref(),
        Some("\u{2022}"),
        "ListBullet's bullet"
    );
    assert_eq!(after[4].0.as_deref(), Some("2."), "the second heading");
    assert_reopens_identically(&mut e, "ApplyStyle");
}

#[test]
fn list_off_on_a_style_item_stays_off_across_a_save() {
    let mut e = open(list_style_numbering_docx());
    ok(
        &mut e,
        Command::ToggleList {
            range: Some(range(3)),
            kind: bridge::ListKind::Off,
        },
    );
    ok(
        &mut e,
        Command::ChangeListLevel {
            range: Some(range(2)),
            delta: 1,
        },
    );
    let (after, ..) = shown(&e);
    assert_eq!(after[3].0, None, "the ListBullet paragraph left its list");
    assert_eq!(after[2].0.as_deref(), Some("o"), "level 2 of the bullets");
    let reopened = assert_reopens_identically(&mut e, "ToggleList Off");
    let p = reopened.undo.current().nth_paragraph(3).expect("paragraph");
    assert_eq!(p.style_id.as_deref(), Some("ListBullet"));
    assert_eq!(p.list_item, None);
}

fn bottom_rule() -> BridgeCellBorders {
    BridgeCellBorders {
        bottom: Some(BridgeBorderStroke {
            style: BridgeBorderStyle::Double,
            size_eighth_pt: 12,
            color: Some(Color {
                r: 0x1F,
                g: 0x4E,
                b: 0x79,
                a: 0xFF,
            }),
            ..Default::default()
        }),
        ..Default::default()
    }
}

#[test]
fn a_command_border_survives_a_restyle_and_a_save() {
    let mut e = open(list_style_numbering_docx());
    ok(
        &mut e,
        Command::SetParagraphBorders {
            range: Some(range(4)),
            borders: bottom_rule(),
            edges: None,
        },
    );
    apply_style(&mut e, 4, "Normal");
    let (after, ..) = shown(&e);
    let bottom = after[4].1.as_ref().and_then(|b| b.bottom.clone());
    assert_eq!(
        bottom.map(|s| (s.style, s.size_eighth_pt)),
        Some((engine::BorderStyle::Double, 12)),
        "ApplyStyle kept the paragraph's own border"
    );
    /* The style's top edge of `Boxed`, cleared through the command. */
    ok(
        &mut e,
        Command::SetParagraphBorders {
            range: Some(range(5)),
            borders: BridgeCellBorders::default(),
            edges: None,
        },
    );
    let (after, ..) = shown(&e);
    assert_eq!(after[5].1, None, "nothing is drawn");
    let model = e.undo.current().blocks[5]
        .as_paragraph()
        .expect("paragraph");
    let top = model.props.borders.as_ref().and_then(|b| b.top.clone());
    assert_eq!(top.map(|s| s.style), Some(engine::BorderStyle::None));
    assert_reopens_identically(&mut e, "SetParagraphBorders");
}
