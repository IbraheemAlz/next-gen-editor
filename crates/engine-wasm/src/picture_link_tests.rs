//! Issue #894 — the link of a picture (`<a:hlinkClick>` in its drawing) is
//! followed, shown, changed, removed and exported like one on text.

use super::pdf_semantics_tests::{engine_with, export, pdf_text};
use super::story_tab_tests::apply;
use super::*;
use bridge::{
    HeaderFooterArea as Area, ImageWrapMode as Wrap, LinkAddress, LinkDestination, LinkInfo,
};
use format_docx::test_fixtures::{PICTURE_LINKS, linked_pictures_docx};
use format_pdf::PdfProfile;

fn ok(e: &mut Engine, cmd: Command) -> Event {
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{evt:?}");
    evt
}

/// The fixture's page: a linked picture in the line, a floating one, one to a
/// place, one in a table and one in the header.
fn page() -> Engine {
    let archive = format_docx::read_docx(&linked_pictures_docx()).expect("reads");
    engine_with(archive.document)
}

fn cell() -> BridgeBlockPath {
    let mut path = BridgeBlockPath::top(3);
    path.steps.push(BridgePathStep::Cell { row: 0, col: 0 });
    path.steps.push(BridgePathStep::Block { idx: 0 });
    path
}

/// The pictures of the body, each with the link of its drawing.
fn places() -> [(BridgeBlockPath, u32, &'static str); 4] {
    let [line, float, place, in_cell, _] = PICTURE_LINKS;
    [
        (BridgeBlockPath::top(0), 8, line),
        (BridgeBlockPath::top(1), 0, float),
        (BridgeBlockPath::top(2), 3, place),
        (cell(), 5, in_cell),
    ]
}

fn select(e: &mut Engine, path: &BridgeBlockPath, at: u32) -> Event {
    ok(
        e,
        Command::SelectObject {
            path: path.clone(),
            at,
            story_area: None,
            story_rid: String::new(),
        },
    )
}

fn pictures(e: &mut Engine) -> Vec<bridge::ImageRect> {
    match ok(e, Command::GetImageRects) {
        Event::ImageRects { images } => images,
        other => panic!("{other:?}"),
    }
}

fn picture(e: &mut Engine, path: &BridgeBlockPath, at: u32) -> bridge::ImageRect {
    let all = pictures(e);
    let found = all.iter().find(|im| im.path == *path && im.at == at);
    found
        .unwrap_or_else(|| panic!("{path:?} {at}: {all:?}"))
        .clone()
}

fn shown(evt: &Event) -> Option<LinkInfo> {
    match evt {
        Event::SelectionChanged { link_at_caret, .. } => link_at_caret.clone(),
        other => panic!("a SelectionChanged: {other:?}"),
    }
}

fn is_object(evt: &Event) -> bool {
    matches!(
        evt,
        Event::SelectionChanged {
            selection_kind: bridge::SelectionKind::Object { .. },
            ..
        }
    )
}

/// The link at a point of the first page.
fn under(e: &mut Engine, x: f32, y: f32) -> Option<LinkInfo> {
    let at = BridgePoint { x, y };
    match ok(e, Command::ResolveLinkAtPoint { page: 0, at }) {
        Event::LinkTarget { link, .. } => link,
        other => panic!("{other:?}"),
    }
}

/// The address of the link at the middle of a picture.
fn on(e: &mut Engine, im: &bridge::ImageRect) -> Option<String> {
    let r = im.rect;
    under(e, r.x + r.w / 2.0, r.y + r.h / 2.0).map(|l| l.address)
}

/// The address of every link of the paragraph at `path` of the story being
/// edited, and whether it is in a drawing.
fn links(e: &Engine, path: &BridgeBlockPath) -> Vec<(String, bool)> {
    let path = bridge_to_engine_path(path.clone());
    e.with_selection_doc(|d| {
        let p = d.paragraph_at_path(&path).expect("a paragraph");
        let links = p.hyperlinks.iter();
        links.map(|h| (h.target.clone(), h.in_drawing)).collect()
    })
}

fn url(url: &str) -> Command {
    Command::SetLink {
        target: Some(LinkAddress::Url { url: url.into() }),
        text: None,
    }
}

fn saved(e: &mut Engine) -> DocumentTree {
    let cmd = Command::SaveDocument {
        format: DocFormat::Docx,
    };
    match ok(e, cmd) {
        Event::DocumentSaved { bytes, notes, .. } => {
            assert_eq!(notes, []);
            format_docx::read_docx(&bytes).expect("reads").document
        }
        other => panic!("{other:?}"),
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.5
}

/* ---- followed and shown --------------------------------------------- */

/// Ctrl+click on the picture finds its link, beside it there is none, and the
/// selected picture has it at its frame.
#[test]
fn the_link_of_a_picture_is_found_and_shown() {
    let mut e = page();
    for (path, at, address) in places() {
        let im = picture(&mut e, &path, at);
        assert_eq!(on(&mut e, &im).as_deref(), Some(address), "{path:?}");
        let r = im.rect;
        let beside = match im.floating {
            true => under(&mut e, r.x - 3.0, r.y + r.h / 2.0),
            false => under(&mut e, r.x + r.w + 3.0, r.y + r.h - 2.0),
        };
        assert_eq!(beside, None, "{path:?}");

        let evt = select(&mut e, &path, at);
        let link = shown(&evt).expect("its link");
        assert_eq!((link.start, link.end), (at, at + 3), "{path:?}");
        assert_eq!(link.address, address);
        assert_eq!(link.tooltip.as_deref(), Some("Tips & tricks"));
        let to = match address.strip_prefix('#') {
            Some(name) => LinkDestination::Place {
                name: name.into(),
                title: Some("The place".into()),
            },
            None => LinkDestination::Url {
                url: address.into(),
            },
        };
        assert_eq!(link.destination, to, "{path:?}");
        let rect = link.rect.expect("where the picture is");
        assert!(near(rect.x, r.x) && near(rect.y, r.y), "{rect:?} {r:?}");
        assert!(near(rect.w, r.w) && near(rect.h, r.h), "{rect:?} {r:?}");
    }
}

/// The header's picture, which has its relationship in the header's own part.
#[test]
fn a_picture_in_the_header_has_the_link_of_its_part() {
    let mut e = page();
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: Area::Header,
            slot: None,
        },
    );
    let im = (pictures(&mut e).into_iter())
        .find(|im| im.story_area == Some(Area::Header))
        .expect("the header's picture");
    assert_eq!(on(&mut e, &im).as_deref(), Some(PICTURE_LINKS[4]));
    let cmd = Command::SelectObject {
        path: im.path.clone(),
        at: im.at,
        story_area: im.story_area,
        story_rid: im.story_rid.clone(),
    };
    let link = shown(&ok(&mut e, cmd)).expect("its link");
    assert_eq!(link.address, PICTURE_LINKS[4]);
    assert!(near(link.rect.expect("a place").y, im.rect.y));

    ok(&mut e, url("https://changed.example/"));
    assert_eq!(
        links(&e, &im.path),
        [("https://changed.example/".to_string(), true)]
    );
    let back = saved(&mut e);
    let header = back.headers.values().next().expect("the header");
    let p = header[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.hyperlinks[0].target, "https://changed.example/");
    /* The body's picture named the same relationship id. */
    let p = back.blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.hyperlinks[0].target, PICTURE_LINKS[0]);
}

/// A picture over the text answers before the text; behind it, the text's own
/// link comes first.
#[test]
fn a_picture_over_or_behind_linked_text() {
    let mut e = page();
    let (path, at) = (BridgeBlockPath::top(1), 0);
    let whole = "Beside the picture ".repeat(12);
    ok(
        &mut e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(1, 3),
                end: bpos_top(1, 21),
            },
            caret: bpos_top(1, 21),
        },
    );
    ok(
        &mut e,
        Command::SetLink {
            target: Some(LinkAddress::Url {
                url: "https://text.example/".into(),
            }),
            text: Some(whole.trim_end().into()),
        },
    );
    let mut at_wrap = |wrap: Wrap| {
        ok(
            &mut e,
            Command::SetImageWrap {
                path: path.clone(),
                at,
                wrap,
                story: vec![],
                place: None,
            },
        );
        let im = picture(&mut e, &path, at);
        assert!(im.floating && im.wrap == Some(wrap), "{im:?}");
        /* The second line of the text, under the picture. */
        under(&mut e, im.rect.x + 9.0, im.rect.y + 22.0).map(|l| l.address)
    };
    let picture_link = Some(PICTURE_LINKS[1].to_string());
    assert_eq!(at_wrap(Wrap::InFrontOfText), picture_link);
    assert_eq!(
        at_wrap(Wrap::BehindText).as_deref(),
        Some("https://text.example/")
    );
}

/// A turned picture is hit where it is seen, and its box is around all of it.
#[test]
fn a_turned_picture_is_hit_on_its_frame() {
    let mut e = page();
    let (path, at) = (BridgeBlockPath::top(1), 0);
    let before = picture(&mut e, &path, at);
    ok(
        &mut e,
        Command::SetImageFraming {
            path: path.clone(),
            at,
            framing: bridge::PictureFraming {
                rotation: 90 * 60_000,
                ..before.framing
            },
            size: None,
            offset: None,
            story: vec![],
        },
    );
    let im = picture(&mut e, &path, at);
    assert!(near(im.rotation_deg, 90.0), "{im:?}");
    let r = im.rect;
    let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
    let at_point = |e: &mut Engine, x: f32, y: f32| under(e, x, y).map(|l| l.address);
    /* 72 x 36 points, turned: 36 wide and 72 high. */
    assert_eq!(
        at_point(&mut e, cx, cy + 30.0).as_deref(),
        Some(PICTURE_LINKS[1])
    );
    assert_eq!(at_point(&mut e, cx + 30.0, cy), None);
    let rect = shown(&select(&mut e, &path, at)).and_then(|l| l.rect);
    let rect = rect.expect("its box");
    assert!(near(rect.w, r.h) && near(rect.h, r.w), "{rect:?} {r:?}");
}

/* ---- changed and removed -------------------------------------------- */

/// What the dialog and the card do with a selected picture: the drawing's own
/// link changes, goes and comes back, one step each, and the picture stays
/// selected. In review mode too.
#[test]
fn the_link_of_a_selected_picture_is_changed_and_removed() {
    for review in [false, true] {
        for (path, at, address) in places() {
            let mut e = page();
            ok(&mut e, Command::ToggleTrackChanges { enabled: review });
            select(&mut e, &path, at);
            let Event::LinkContext { link, text, .. } = ok(&mut e, Command::GetLinkContext) else {
                panic!("a LinkContext");
            };
            assert_eq!(link.expect("its link").address, address);
            assert_eq!(text, None, "a picture has no text to show");

            let depth = e.undo.depth();
            let evt = ok(&mut e, url("https://new.example/?a=1&b=2"));
            let named = format!("{path:?}, review mode {review}");
            assert!(is_object(&evt), "{named}: {evt:?}");
            assert_eq!(
                shown(&evt).expect("the new link").address,
                "https://new.example/?a=1&b=2",
                "{named}"
            );
            let new = [("https://new.example/?a=1&b=2".to_string(), true)];
            assert_eq!(links(&e, &path), new, "{named}");
            assert_eq!(e.undo.depth(), depth + 1, "{named}: one step");
            ok(&mut e, url("https://new.example/?a=1&b=2"));
            assert_eq!(e.undo.depth(), depth + 1, "{named}: nothing changed");

            let evt = ok(&mut e, Command::RemoveLink);
            assert!(is_object(&evt), "{named}: {evt:?}");
            assert_eq!(shown(&evt), None, "{named}");
            assert_eq!(links(&e, &path), [], "{named}");
            let im = picture(&mut e, &path, at);
            assert_eq!(on(&mut e, &im), None, "{named}");

            let evt = ok(&mut e, Command::Undo);
            assert!(is_object(&evt), "{named}: {evt:?}");
            assert_eq!(links(&e, &path), new, "{named}");
            ok(&mut e, Command::Undo);
            assert_eq!(links(&e, &path), [(address.to_string(), true)], "{named}");
        }
    }
}

/// A picture without a link gets Word's `<w:hyperlink>` around it, which is
/// shown and followed the same way.
#[test]
fn a_link_put_on_a_picture_is_shown_at_the_picture() {
    let mut e = page();
    let path = BridgeBlockPath::top(1);
    select(&mut e, &path, 0);
    ok(&mut e, Command::RemoveLink);
    let link = shown(&ok(&mut e, url("https://around.example/"))).expect("the link");
    assert_eq!(
        links(&e, &path),
        [("https://around.example/".to_string(), false)]
    );
    let im = picture(&mut e, &path, 0);
    let rect = link.rect.expect("its place");
    assert!(
        near(rect.x, im.rect.x) && near(rect.w, im.rect.w),
        "{rect:?}"
    );
    assert_eq!(on(&mut e, &im).as_deref(), Some("https://around.example/"));
}

/// Into the text, out of it, through a save and through a recovery.
#[test]
fn the_link_stays_with_its_picture() {
    let mut e = page();
    let wrap = |path: &BridgeBlockPath, at, wrap| Command::SetImageWrap {
        path: path.clone(),
        at,
        wrap,
        story: vec![],
        place: None,
    };
    let (line, float) = (BridgeBlockPath::top(0), BridgeBlockPath::top(1));
    ok(&mut e, wrap(&line, 8, Wrap::Square));
    ok(&mut e, wrap(&float, 0, Wrap::Inline));
    let expected = [
        (line.clone(), 8, PICTURE_LINKS[0]),
        (float.clone(), 0, PICTURE_LINKS[1]),
    ];
    for (path, at, address) in &expected {
        let im = picture(&mut e, path, *at);
        assert_eq!(on(&mut e, &im).as_deref(), Some(*address));
    }
    let back = saved(&mut e);
    for (path, at, address) in &expected {
        let p = back.paragraph_at_path(&bridge_to_engine_path(path.clone()));
        let link = &p.expect("a paragraph").hyperlinks[0];
        assert_eq!((link.start, link.target.as_str()), (*at, *address));
        assert!(link.in_drawing);
    }
    let bytes = e.snapshot_bytes().expect("a snapshot");
    let mut again = page();
    again.restore_from_bytes(&bytes).expect("restores");
    for (path, _, address) in &expected {
        assert_eq!(links(&again, path), [(address.to_string(), true)]);
    }
}

/// A copied picture is pasted with its link, once, into this document and into
/// another one; the `.docx` flavour has it in the drawing.
#[test]
fn a_copied_picture_takes_its_link_along() {
    for (block, at, address) in [(0, 8, PICTURE_LINKS[0]), (1, 0, PICTURE_LINKS[1])] {
        let mut e = page();
        select(&mut e, &BridgeBlockPath::top(block), at);
        let include_docx = Some(true);
        let evt = ok(&mut e, Command::GetSelectionAsClipboard { include_docx });
        let Event::ClipboardPayload {
            html,
            docx_fragment,
            ..
        } = evt
        else {
            panic!("a payload");
        };
        let part = format_docx::read_docx(&docx_fragment).expect("reads");
        let p = part.document.blocks[0].as_paragraph().expect("a paragraph");
        assert_eq!(p.hyperlinks.len(), 1, "{address}");
        assert_eq!(p.hyperlinks[0].target, address);
        assert!(p.hyperlinks[0].in_drawing, "{address}");

        let empty = DocumentTree::from_paragraphs([String::new()]);
        for (mut target, block) in [(e, 4), (engine_with(empty), 0)] {
            let end = bpos_top(block, 0);
            ok(
                &mut target,
                Command::SetSelection {
                    range: BridgeLogicalRange {
                        start: end.clone(),
                        end: end.clone(),
                    },
                    caret: end,
                },
            );
            let html = html.clone();
            ok(
                &mut target,
                Command::PasteHtml {
                    html,
                    media: Vec::new(),
                },
            );
            let path = BridgeBlockPath::top(block);
            let made = links(&target, &path);
            assert_eq!(made.len(), 1, "{address}: {made:?}");
            assert_eq!(made[0].0, address);
            let back = saved(&mut target);
            let p = back.blocks[block as usize].as_paragraph();
            let p = p.expect("a paragraph");
            assert_eq!(p.inline_objects.len(), 1, "{address}");
            assert_eq!(p.hyperlinks.len(), 1, "{address}: {:?}", p.hyperlinks);
            assert_eq!(p.hyperlinks[0].target, address);
        }
    }
}

/* ---- exported ------------------------------------------------------- */

/// `/Rect` of the annotations that open `uri`, or of all that go to a place.
fn rects(pdf: &str, what: &str) -> Vec<[f32; 4]> {
    (pdf.match_indices(what))
        .map(|(at, _)| {
            let rect = pdf[..at].rfind("/Rect [").expect("a rectangle");
            let rect = &pdf[rect + "/Rect [".len()..];
            let numbers = rect[..rect.find(']').expect("closed")].split_whitespace();
            let numbers: Vec<f32> = numbers.map(|n| n.parse().expect("a number")).collect();
            numbers.try_into().expect("four numbers")
        })
        .collect()
}

/// In a PDF every picture is clickable where it is, also the floating one and
/// the header's.
#[test]
fn a_linked_picture_is_clickable_in_the_pdf() {
    let mut e = page();
    let float = picture(&mut e, &BridgeBlockPath::top(1), 0).rect;
    for profile in [PdfProfile::A1b, PdfProfile::A2u, PdfProfile::Ua1] {
        let pdf = pdf_text(&export(&e, profile));
        for address in PICTURE_LINKS {
            let place = address.starts_with('#');
            let what = match place {
                true => "/Dest [".to_string(),
                false => format!("/URI ({address})"),
            };
            let found = rects(&pdf, &what);
            assert_eq!(found.len(), 1, "{profile:?} {address}: {found:?}");
            let [x0, y0, x1, y1] = found[0];
            assert!(near(x1 - x0, 72.0), "{profile:?} {address}: {found:?}");
            assert!(y1 - y0 >= 35.5, "{profile:?} {address}: {found:?}");
            if address == PICTURE_LINKS[1] {
                assert!(near(x0, float.x), "{found:?} {float:?}");
                let top = 841.9 - float.y;
                assert!((y1 - top).abs() < 1.0, "{found:?} {float:?}");
            }
        }
    }
    assert!(!pdf_text(&export(&e, PdfProfile::X3)).contains("/Annots"));
}

/// A floating picture anchored in the header is clickable on every page.
#[test]
fn a_floating_picture_of_the_header_is_clickable_in_the_pdf() {
    let mut e = page();
    ok(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: Area::Header,
            slot: None,
        },
    );
    let im = (pictures(&mut e).into_iter())
        .find(|im| im.story_area == Some(Area::Header))
        .expect("the header's picture");
    ok(
        &mut e,
        Command::SetImageWrap {
            path: im.path.clone(),
            at: im.at,
            wrap: Wrap::InFrontOfText,
            story: vec![],
            place: None,
        },
    );
    for profile in [PdfProfile::A1b, PdfProfile::Ua1] {
        let pdf = pdf_text(&export(&e, profile));
        let found = rects(&pdf, &format!("/URI ({})", PICTURE_LINKS[4]));
        assert_eq!(found.len(), 1, "{profile:?}");
        let [x0, y0, x1, y1] = found[0];
        assert!(near(x1 - x0, 72.0) && near(y1 - y0, 36.0), "{found:?}");
    }
}

/// An exported web page has every picture inside its link.
#[test]
fn a_linked_picture_is_a_link_in_the_web_page() {
    let mut e = page();
    let cmd = Command::SaveDocument {
        format: DocFormat::Html,
    };
    let Event::DocumentSaved { bytes, .. } = ok(&mut e, cmd) else {
        panic!("a saved document");
    };
    let html = String::from_utf8(bytes).expect("text");
    for address in &PICTURE_LINKS[..4] {
        let href = format!("href=\"{}\"", address.replace('&', "&amp;"));
        let found = html.match_indices(&href).filter(|(at, _)| {
            let rest = &html[*at..];
            let end = rest.find("</a>").expect("closed");
            rest[..end].contains("<img ")
        });
        assert_eq!(found.count(), 1, "{address}: {html}");
    }
}

/// The screen reader's copy says that the picture is a link, where to, and
/// its tip.
#[test]
fn the_mirror_names_the_link_of_a_picture() {
    let e = page();
    let text = format!("{:?}", e.build_a11y_nodes());
    for address in PICTURE_LINKS {
        let link = match address.strip_prefix('#') {
            Some(name) => format!("Place {{ name: {name:?}"),
            None => format!("Url {{ url: {address:?}"),
        };
        let link = format!("alt: Some(\"A flag\") }}), link: Some({link}, tip: ");
        assert!(text.contains(&link), "{link}: {text}");
    }
    assert!(text.contains("tip: Some(\"Tips & tricks\")"), "{text}");
}

/// Where only recorded changes are allowed, the link of a picture stays: it is
/// changed in place, and no record would say so.
#[test]
fn where_changes_must_be_recorded_the_link_of_a_picture_stays() {
    let archive = format_docx::read_docx(&linked_pictures_docx()).expect("reads");
    let mut doc = archive.document;
    doc.settings.protection = Some(engine::DocumentProtection {
        edit: Some(engine::ProtectionEdit::TrackedChanges),
        enforcement: true,
        ..Default::default()
    });
    let mut e = engine_with(doc);
    let [(path, at, address), ..] = places();
    for cmd in [url("https://example.com/"), Command::RemoveLink] {
        select(&mut e, &path, at);
        let evt = apply(&mut e, cmd);
        let refused = Some(bridge::ErrorKind::Protected);
        assert!(
            matches!(&evt, Event::Error { kind, .. } if *kind == refused),
            "{evt:?}"
        );
        assert_eq!(links(&e, &path), [(address.to_owned(), true)]);
    }
}
