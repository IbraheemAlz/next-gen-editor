//! Issue #662 — every paragraph-level command made with review mode on
//! records the paragraph's `<w:pPrChange>` (the ONE recorder,
//! `DocumentTree::paragraph_command`, reached through `fold_changed_pieces`), the
//! record survives `SaveDocx` + reopen, accepting keeps the change and
//! rejecting gives the paragraph back. Issue #677 — Enter typed in an
//! empty heading records the next-style switch, so Reject All restores the
//! heading.
//!
//! The tests drive real `Command`s through `Engine::apply`.

use super::*;

fn block_on<F: std::future::Future>(fut: F) -> F::Output {
    use std::task::{Context, Poll, Waker};
    let mut cx = Context::from_waker(Waker::noop());
    let mut fut = Box::pin(fut);
    match fut.as_mut().poll(&mut cx) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

fn apply(e: &mut Engine, cmd: Command) -> Event {
    let evt = block_on(e.apply(cmd));
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

fn two() -> DocumentTree {
    let mut doc = DocumentTree::from_paragraphs(["one".to_string(), "two".to_string()]);
    for (id, next) in [("Heading1", Some("Normal")), ("Normal", None)] {
        doc.styles.insert(
            id.into(),
            engine::ParagraphStyle {
                id: id.into(),
                name: id.into(),
                next: next.map(str::to_owned),
                para: engine::ParaProperties {
                    keep_next: Some(id == "Heading1"),
                    ..engine::ParaProperties::default()
                },
                ..engine::ParagraphStyle::default()
            },
        );
    }
    doc
}

fn tracking(doc: DocumentTree) -> Engine {
    let mut e = tests::test_engine_with_doc(doc);
    e.tracking_changes = true;
    e
}

fn range(block: u32) -> BridgeLogicalRange {
    BridgeLogicalRange {
        start: bpos_top(block, 0),
        end: bpos_top(block, 0),
    }
}

fn props_rows(e: &Engine) -> usize {
    e.undo
        .current()
        .revision_entries()
        .iter()
        .filter(|r| r.at.slot == engine::RevisionSlot::Props)
        .count()
}

/// The paragraph's style, direct properties (record left out) and list
/// binding — what a rejection must give back.
fn state(
    e: &Engine,
    block: u32,
) -> (
    Option<String>,
    engine::ParaProperties,
    Option<engine::ListItem>,
) {
    let p = e
        .undo
        .current()
        .nth_paragraph(block)
        .expect("paragraph")
        .clone();
    let mut direct = p.direct_overrides;
    direct.change = None;
    (p.style_id, direct, p.list_item)
}

fn stroke() -> bridge::BridgeBorderStroke {
    bridge::BridgeBorderStroke {
        style: bridge::BridgeBorderStyle::Single,
        size_eighth_pt: 8,
        color: None,
    }
}

/// Every paragraph command of the toolbar / ruler / style gallery, aimed
/// at `block`.
fn commands(block: u32) -> Vec<(&'static str, Command)> {
    vec![
        (
            "align",
            Command::SetParagraphAlign {
                range: Some(range(block)),
                align: BridgeAlignment::Center,
            },
        ),
        (
            "direction",
            Command::SetParagraphDirection {
                range: Some(range(block)),
                direction: Direction::Rtl,
            },
        ),
        (
            "indent",
            Command::SetParagraphIndent {
                range: Some(range(block)),
                start_pt: Some(36.0),
                end_pt: Some(0.0),
                first_line_pt: Some(0.0),
            },
        ),
        (
            "line spacing",
            Command::SetLineSpacing {
                range: Some(range(block)),
                multiplier: 2.0,
            },
        ),
        (
            "spacing",
            Command::SetParagraphSpacing {
                range: Some(range(block)),
                before_pt: Some(12.0),
                after_pt: Some(0.0),
            },
        ),
        (
            "style",
            Command::ApplyStyle {
                range: Some(range(block)),
                style_id: Some("Heading1".into()),
            },
        ),
        (
            "tab stops",
            Command::SetTabStops {
                range: Some(range(block)),
                stops: vec![bridge::BridgeTabStop {
                    position_pt: 144.0,
                    kind: bridge::BridgeTabKind::Right,
                    leader: None,
                }],
            },
        ),
        (
            "shading",
            Command::SetParagraphShading {
                range: Some(range(block)),
                color: Some(Color {
                    r: 255,
                    g: 255,
                    b: 0,
                    a: 255,
                }),
            },
        ),
        (
            "borders",
            Command::SetParagraphBorders {
                range: Some(range(block)),
                borders: bridge::BridgeCellBorders {
                    top: Some(stroke()),
                    left: None,
                    bottom: Some(stroke()),
                    right: None,
                },
            },
        ),
        (
            "list",
            Command::ToggleList {
                range: Some(range(block)),
                kind: bridge::ListKind::Bullet,
            },
        ),
    ]
}

#[test]
fn every_paragraph_command_records_a_change_that_reject_undoes() {
    for (name, cmd) in commands(0) {
        let mut e = tracking(two());
        let before = state(&e, 0);
        apply(&mut e, cmd);
        assert_ne!(
            state(&e, 0),
            before,
            "{name}: the command changed the paragraph"
        );
        let p = e.undo.current().nth_paragraph(0).expect("paragraph");
        let change = p
            .props_change()
            .unwrap_or_else(|| panic!("{name}: recorded"));
        assert_eq!(change.revision.author, e.review_author, "{name}");
        assert_eq!(props_rows(&e), 1, "{name}: one row");
        assert!(
            e.undo
                .current()
                .nth_paragraph(1)
                .unwrap()
                .props_change()
                .is_none(),
            "{name}: the other paragraph records nothing"
        );
        let changed = state(&e, 0);
        let mut accepted = tracking(e.undo.current().clone());
        apply(&mut accepted, Command::AcceptAllRevisions);
        assert_eq!(state(&accepted, 0), changed, "{name}: accept keeps");
        assert_eq!(props_rows(&accepted), 0, "{name}");
        apply(&mut e, Command::RejectAllRevisions);
        assert_eq!(state(&e, 0), before, "{name}: reject restores");
        assert_eq!(props_rows(&e), 0, "{name}");
    }
}

#[test]
fn the_list_level_and_list_off_are_recorded_too() {
    let mut e = tests::test_engine_with_doc(two());
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(range(0)),
            kind: bridge::ListKind::Number,
        },
    );
    e.tracking_changes = true;
    for (name, cmd) in [
        (
            "level",
            Command::ChangeListLevel {
                range: Some(range(0)),
                delta: 1,
            },
        ),
        (
            "off",
            Command::ToggleList {
                range: Some(range(0)),
                kind: bridge::ListKind::Off,
            },
        ),
    ] {
        let mut t = tracking(e.undo.current().clone());
        let before = state(&t, 0);
        apply(&mut t, cmd);
        assert_eq!(props_rows(&t), 1, "{name}");
        apply(&mut t, Command::RejectAllRevisions);
        assert_eq!(state(&t, 0), before, "{name}: reject restores the list");
    }
}

#[test]
fn without_review_mode_nothing_is_recorded() {
    for (name, cmd) in commands(0) {
        let mut e = tests::test_engine_with_doc(two());
        apply(&mut e, cmd);
        assert!(!e.undo.current().has_revisions(), "{name}");
    }
}

#[test]
fn a_second_change_keeps_the_original_and_going_back_drops_it() {
    let mut e = tracking(two());
    let before = state(&e, 0);
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range(0)),
            align: BridgeAlignment::Center,
        },
    );
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range(0)),
            align: BridgeAlignment::End,
        },
    );
    assert_eq!(props_rows(&e), 1, "one record, the original");
    let change = e
        .undo
        .current()
        .nth_paragraph(0)
        .and_then(|p| p.props_change().cloned())
        .expect("recorded");
    assert_eq!(change.props.alignment, None);
    /* An indent changed and changed back: still the alignment's record,
    and dropping the record needs every property back. */
    apply(
        &mut e,
        Command::SetParagraphIndent {
            range: Some(range(0)),
            start_pt: Some(18.0),
            end_pt: Some(0.0),
            first_line_pt: Some(0.0),
        },
    );
    apply(
        &mut e,
        Command::SetParagraphIndent {
            range: Some(range(0)),
            start_pt: Some(0.0),
            end_pt: Some(0.0),
            first_line_pt: Some(0.0),
        },
    );
    assert_eq!(props_rows(&e), 1);
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(state(&e, 0), before);
}

/// Review on, centre a paragraph, `SaveDocx`, reopen: one "Paragraph
/// formatted" row; accept keeps the centring, reject restores the start
/// alignment.
#[test]
fn the_change_survives_save_and_reopen() {
    let mut e = tracking(two());
    apply(
        &mut e,
        Command::SetParagraphAlign {
            range: Some(range(0)),
            align: BridgeAlignment::Center,
        },
    );
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("SaveDocx did not answer DocumentSaved");
    };
    let reopen = |bytes: Vec<u8>| {
        let mut r = tests::test_engine_with_doc(DocumentTree::from_text("seed"));
        let evt = apply(
            &mut r,
            Command::OpenDocument {
                bytes,
                format: DocFormat::Docx,
                name: None,
                defaults: None,
                limits: None,
                password: None,
            },
        );
        assert!(matches!(evt, Event::DocumentLoaded { .. }), "{evt:?}");
        r
    };
    let mut accepted = reopen(bytes.clone());
    assert_eq!(props_rows(&accepted), 1, "one Paragraph formatted row");
    let p = accepted.undo.current().nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(engine::Alignment::Center));
    apply(&mut accepted, Command::AcceptAllRevisions);
    let p = accepted.undo.current().nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, Some(engine::Alignment::Center));
    assert!(!accepted.undo.current().has_revisions());
    let mut rejected = reopen(bytes);
    apply(&mut rejected, Command::RejectAllRevisions);
    let p = rejected.undo.current().nth_paragraph(0).unwrap();
    assert_eq!(p.props.alignment, None);
    assert!(!rejected.undo.current().has_revisions());
}

/// Enter in an EMPTY list item leaves the list with review mode on too
/// (it used to fall back to a tracked split): the numbering change is the
/// paragraph's recorded change, so reject puts it back in the list.
#[test]
fn enter_in_an_empty_list_item_records_leaving_the_list() {
    let mut doc = two();
    doc.blocks
        .push_back(engine::Block::Paragraph(engine::Paragraph::default()));
    let mut e = tests::test_engine_with_doc(doc);
    apply(
        &mut e,
        Command::ToggleList {
            range: Some(range(2)),
            kind: bridge::ListKind::Bullet,
        },
    );
    e.tracking_changes = true;
    let before = state(&e, 2);
    assert!(before.2.is_some(), "an empty list item");
    apply(
        &mut e,
        Command::SetSelection {
            range: range(2),
            caret: bpos_top(2, 0),
        },
    );
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.undo.current().paragraph_count(), 3, "no split");
    assert_eq!(state(&e, 2).2, None, "out of the list");
    assert_eq!(props_rows(&e), 1);
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(state(&e, 2), before);
}

/// Issue #677 — the empty heading through the editor: Enter with review
/// mode on, then Reject All, is one empty Heading 1 again.
#[test]
fn reject_all_after_enter_in_an_empty_heading_restores_it() {
    let mut doc = two();
    doc.blocks
        .push_back(engine::Block::Paragraph(engine::Paragraph::default()));
    let mut e = tests::test_engine_with_doc(doc);
    apply(
        &mut e,
        Command::ApplyStyle {
            range: Some(range(2)),
            style_id: Some("Heading1".into()),
        },
    );
    e.tracking_changes = true;
    let before = state(&e, 2);
    apply(
        &mut e,
        Command::SetSelection {
            range: range(2),
            caret: bpos_top(2, 0),
        },
    );
    apply(&mut e, Command::SplitParagraph { at: None });
    assert_eq!(e.undo.current().paragraph_count(), 4);
    assert_eq!(
        state(&e, 3).0.as_deref(),
        Some("Normal"),
        "the new paragraph takes the next style"
    );
    apply(&mut e, Command::RejectAllRevisions);
    assert_eq!(e.undo.current().paragraph_count(), 3);
    assert_eq!(state(&e, 2), before, "one empty Heading 1 again");
}

/// Issue #662 × #731 — Arabic typed into an EMPTY paragraph with review
/// mode on makes it explicitly RTL in the same step; that stamp is a
/// paragraph-property change like the toolbar's, so Reject All removes the
/// text AND gives the paragraph its (unset) direction back, and Accept All
/// keeps both.
#[test]
fn the_typed_rtl_stamp_is_recorded_in_review_mode() {
    let mut doc = two();
    doc.blocks
        .push_back(engine::Block::Paragraph(engine::Paragraph::default()));
    let mut e = tracking(doc);
    let before = state(&e, 2);
    assert_eq!(before.1.direction, None);
    apply(
        &mut e,
        Command::SetSelection {
            range: range(2),
            caret: bpos_top(2, 0),
        },
    );
    apply(
        &mut e,
        Command::InsertText {
            at: None,
            text: "مرحبا".into(),
        },
    );
    let p = e.undo.current().nth_paragraph(2).unwrap();
    assert_eq!(p.props.direction, Some(engine::TextDirection::Rtl));
    let change = p.props_change().expect("the direction stamp is recorded");
    assert_eq!(change.props.direction, None);
    assert_eq!(props_rows(&e), 1);
    let mut accepted = tracking(e.undo.current().clone());
    apply(&mut accepted, Command::AcceptAllRevisions);
    let p = accepted.undo.current().nth_paragraph(2).unwrap();
    assert_eq!(
        (p.text.as_str(), p.props.direction),
        ("مرحبا", Some(engine::TextDirection::Rtl))
    );
    apply(&mut e, Command::RejectAllRevisions);
    let p = e.undo.current().nth_paragraph(2).unwrap();
    assert_eq!(p.text, "");
    assert_eq!(state(&e, 2), before, "the paragraph is as it was");
}

/// Issue #662 × #747 — through the editor: a paragraph typed at 28 pt,
/// review mode on, `ApplyStyle` Heading 1 (which resets the 28 pt), then
/// Reject All: the style AND the 28 pt come back; Accept All keeps the
/// heading without the size.
#[test]
fn reject_all_after_a_tracked_style_application_restores_the_reset_size() {
    let mut e = tests::test_engine_with_doc(two());
    apply(
        &mut e,
        Command::ApplyFormatting {
            range: Some(BridgeLogicalRange {
                start: bpos_top(0, 0),
                end: bpos_top(0, 3),
            }),
            attrs: TextAttrsPatch {
                bold: None,
                italic: None,
                underline: None,
                strike: None,
                font_family: None,
                font_size: Some(28.0),
                color: None,
                bg_color: None,
                script: None,
                language: None,
                caps: None,
                small_caps: None,
                font_slot: None,
                effects: None,
            },
        },
    );
    let size_at = |e: &Engine| {
        e.undo
            .current()
            .nth_paragraph(0)
            .map(|p| p.style_at(1).font_size)
            .unwrap_or_default()
    };
    assert_eq!(size_at(&e), Some(28.0));
    e.tracking_changes = true;
    apply(
        &mut e,
        Command::ApplyStyle {
            range: Some(range(0)),
            style_id: Some("Heading1".into()),
        },
    );
    assert_eq!(size_at(&e), None, "the style application reset the size");
    let mut accepted = tracking(e.undo.current().clone());
    apply(&mut accepted, Command::AcceptAllRevisions);
    assert_eq!(size_at(&accepted), None);
    assert_eq!(state(&accepted, 0).0.as_deref(), Some("Heading1"));
    apply(&mut e, Command::RejectAllRevisions);
    assert!(!e.undo.current().has_revisions());
    assert_eq!(size_at(&e), Some(28.0), "reject gives the 28 pt back");
    assert_eq!(state(&e, 0).0, None, "and the style");
}
