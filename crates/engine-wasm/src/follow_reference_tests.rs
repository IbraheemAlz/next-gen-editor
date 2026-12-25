//! Issue #1035 - a cross-reference is followed like a link, and no link command
//! touches it. The browser's half: `ts/e2e/follow-references.spec.ts`.

use super::*;
use bridge::{A11yLink, LinkDestination, LinkInfo};

fn apply(e: &mut Engine, cmd: Command) -> Event {
    use std::task::{Context, Poll, Waker};
    let mut fut = Box::pin(e.apply(cmd));
    match fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("Engine::apply suspended in a native test"),
    }
}

/// "See Figure 1, page 2 and Figure 9." with three references, the last one to
/// a figure that is gone, and the caption they name.
fn referring() -> DocumentTree {
    let field = |start, end, code: &str| engine::Field {
        start,
        end,
        instruction: code.into(),
        span: None,
        source: None,
    };
    let text = engine::Paragraph {
        text: "See Figure 1, page 2 and Figure 9.".into(),
        fields: vec![
            field(4, 12, r" REF _Ref1 \h "),
            field(19, 20, r" PAGEREF _Ref1 \h "),
            field(25, 33, r" REF _Ref9 \h "),
        ],
        ..Default::default()
    };
    let caption = engine::Paragraph {
        text: "Figure 1 Cats".into(),
        bookmarks: vec![engine::Bookmark {
            name: "_Ref1".into(),
            id: None,
        }],
        ..Default::default()
    };
    DocumentTree::from_blocks(vec![
        engine::Block::Paragraph(text),
        engine::Block::Paragraph(caption),
    ])
}

fn caret_at(e: &mut Engine, offset: u32) -> Option<LinkInfo> {
    let at = bpos_top(0, offset);
    let evt = apply(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: at.clone(),
                end: at.clone(),
            },
            caret: at,
        },
    );
    let Event::SelectionChanged { link_at_caret, .. } = evt else {
        panic!("a SelectionChanged: {evt:?}");
    };
    link_at_caret
}

fn cats() -> LinkDestination {
    LinkDestination::Place {
        name: "_Ref1".into(),
        title: Some("Figure 1 Cats".into()),
    }
}

#[test]
fn the_pointer_and_the_caret_find_a_reference() {
    let mut e = tests::test_engine_with_doc(referring());
    let link = caret_at(&mut e, 12).expect("the reference the caret touches");
    assert!(link.reference);
    assert_eq!((link.start, link.end), (4, 12));
    assert_eq!(link.destination, cats());
    let r = link.rect.expect("its place on the page");

    assert_eq!(caret_at(&mut e, 0), None);
    let mut under = |x: f32| {
        let at = BridgePoint {
            x,
            y: r.y + r.h / 2.0,
        };
        let evt = apply(&mut e, Command::ResolveLinkAtPoint { page: 0, at });
        let Event::LinkTarget { link, .. } = evt else {
            panic!("a LinkTarget: {evt:?}");
        };
        link.map(|l| (l.reference, l.destination))
    };
    assert_eq!(under(r.x + r.w / 2.0), Some((true, cats())));
    assert_eq!(under(r.x - 4.0), None);

    let gone = caret_at(&mut e, 33).expect("a reference to a figure that is gone");
    assert!(gone.reference);
    assert_eq!(gone.destination, LinkDestination::Missing);
}

/// Alt+Enter follows the reference; the dialog, asking the same question,
/// makes a new link there, and Remove finds none.
#[test]
fn a_reference_is_followed_from_the_keyboard_and_never_edited() {
    let mut e = tests::test_engine_with_doc(referring());
    caret_at(&mut e, 20);
    let evt = apply(&mut e, Command::GetLinkContext);
    let Event::LinkContext {
        link: None,
        text: Some(text),
        reference: Some(reference),
    } = evt
    else {
        panic!("a reference, and no link: {evt:?}");
    };
    assert_eq!((text.as_str(), reference.destination), ("", cats()));

    let depth = e.undo.depth();
    apply(&mut e, Command::RemoveLink);
    assert_eq!(e.undo.depth(), depth);
    let p = e.undo.current().blocks[0].as_paragraph().unwrap().clone();
    assert_eq!(p.fields.len(), 3);

    let place = bridge::DocumentPlace::Bookmark {
        name: "_Ref1".into(),
    };
    let to = Command::GoToPlace {
        place,
        select: false,
    };
    let Event::SelectionChanged { range, .. } = apply(&mut e, to) else {
        panic!("a SelectionChanged");
    };
    assert_eq!(range.start, bpos_top(1, 0));
}

#[test]
fn a_reference_is_a_link_to_a_screen_reader_and_in_the_pdf() {
    let doc = referring();
    let p = doc.blocks[0].as_paragraph().unwrap();
    let to = |name: &str| {
        Some(A11yLink::Place {
            name: name.into(),
            tip: None,
        })
    };
    let runs = a11y_runs(p, &[], None, &[]).into_iter();
    let links: Vec<_> = runs.filter(|r| r.link.is_some()).collect();
    let links: Vec<_> = links.into_iter().map(|r| (r.text, r.link)).collect();
    assert_eq!(
        links,
        [
            ("Figure 1".to_owned(), to("_Ref1")),
            ("2".to_owned(), to("_Ref1")),
            ("Figure 9".to_owned(), to("_Ref9")),
        ]
    );

    let e = tests::test_engine_with_doc(doc);
    let evt = e.do_export_pdf(format_pdf::PdfProfile::A2u);
    let Event::PdfExported { bytes, .. } = evt else {
        panic!("a PDF: {evt:?}");
    };
    let pdf = String::from_utf8_lossy(&bytes);
    /* The one that leads nowhere is text, as such a link is. */
    assert_eq!(pdf.matches("/Subtype /Link").count(), 2);
    assert!(pdf.contains("/Contents (Figure 1)"), "what it says");
}
