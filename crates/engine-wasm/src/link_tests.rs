//! Links and the places they point to (issues #846 / #149 / #850), driven
//! through `Engine::apply`.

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
    block_on(e.apply(cmd))
}

fn heading(text: &str, level: u8) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        style_id: Some(format!("Heading{level}")),
        ..Default::default()
    })
}

fn body(text: &str) -> engine::Block {
    engine::Block::Paragraph(engine::Paragraph {
        text: text.into(),
        ..Default::default()
    })
}

/* ---- the document's outline ---------------------------------------- */

/// Issue #850 — one query lists the headings in document order (path,
/// level, text) and the bookmarks Word would list; it changes nothing.
#[test]
fn the_outline_query_lists_headings_and_visible_bookmarks() {
    let mut marked = engine::Paragraph {
        text: "Some text".into(),
        ..Default::default()
    };
    let start = |at, name: &str| {
        engine::SourceMarker::verbatim(
            at,
            format!(r#"<w:bookmarkStart w:id="1" w:name="{name}"/>"#).into_bytes(),
        )
    };
    marked.source_markup = Some(Box::new(engine::SourceMarkup {
        text_len: 9,
        markers: vec![start(0, "_GoBack"), start(5, "Budget")],
        ..Default::default()
    }));
    let mut e = tests::test_engine_with_doc(DocumentTree::from_blocks(vec![
        heading("Introduction", 1),
        engine::Block::Paragraph(marked),
        heading("Scope", 2),
        body("Not a heading"),
    ]));
    let (depth, seq) = (e.undo.depth(), e.mutation_seq);
    let Event::DocumentOutline {
        headings,
        bookmarks,
    } = apply(&mut e, Command::GetDocumentOutline)
    else {
        panic!("a DocumentOutline reply");
    };
    let headings: Vec<_> = headings
        .into_iter()
        .map(|h| (h.path, h.level, h.text, h.number))
        .collect();
    assert_eq!(
        headings,
        [
            (BridgeBlockPath::top(0), 1, "Introduction".into(), None),
            (BridgeBlockPath::top(2), 2, "Scope".into(), None),
        ]
    );
    assert_eq!(
        bookmarks,
        [bridge::OutlineBookmark {
            name: "Budget".into(),
            at: bpos_top(1, 5),
        }],
        "Word's hidden bookmarks are left out"
    );
    assert_eq!((e.undo.depth(), e.mutation_seq), (depth, seq));
}

/* ---- a document with links ----------------------------------------- */

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";

/// A `.docx` whose body is `body`, with Word's `Hyperlink` character style
/// and `rId9` → `https://example.com/a?b=1&c=2`.
fn docx(body: &str) -> Vec<u8> {
    docx_with(body, &[])
}

/// [`docx`] plus `(name, content type, relationship type, xml, its rels)`
/// story parts, `rId20` on.
fn docx_with(body: &str, stories: &[(&str, &str, &str, &str, &str)]) -> Vec<u8> {
    let mut types = String::from(concat!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>"#,
        r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">"#,
        r#"<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>"#,
        r#"<Default Extension="xml" ContentType="application/xml"/>"#,
        r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>"#,
        r#"<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    ));
    let link = |id: &str| {
        format!(
            r#"<Relationship Id="{id}" Type="{R}/hyperlink" Target="https://example.com/a?b=1&amp;c=2" TargetMode="External"/>"#
        )
    };
    let mut rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/styles" Target="styles.xml"/>{}"#,
        link("rId9")
    );
    let mut parts: Vec<(String, String)> = Vec::new();
    for (i, (name, content_type, rel_type, xml, part_rels)) in stories.iter().enumerate() {
        types.push_str(&format!(
            r#"<Override PartName="/word/{name}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.{content_type}+xml"/>"#
        ));
        rels.push_str(&format!(
            r#"<Relationship Id="rId{}" Type="{R}/{rel_type}" Target="{name}"/>"#,
            20 + i
        ));
        parts.push((format!("word/{name}"), (*xml).to_string()));
        if !part_rels.is_empty() {
            parts.push((format!("word/_rels/{name}.rels"), (*part_rels).to_string()));
        }
    }
    types.push_str("</Types>");
    rels.push_str("</Relationships>");
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#
    );
    let document = format!(
        r#"<w:document xmlns:w="{W}" xmlns:r="{R}"><w:body>{body}<w:sectPr/></w:body></w:document>"#
    );
    let dot_rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/officeDocument" Target="word/document.xml"/></Relationships>"#
    );
    parts.splice(
        0..0,
        [
            ("[Content_Types].xml".to_string(), types),
            ("_rels/.rels".to_string(), dot_rels),
            ("word/document.xml".to_string(), document),
            ("word/_rels/document.xml.rels".to_string(), rels),
            ("word/styles.xml".to_string(), styles),
        ],
    );
    let mut out = Vec::new();
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(&mut out));
    for (name, xml) in &parts {
        zip.start_file(name.as_str(), zip::write::SimpleFileOptions::default())
            .expect("a part");
        std::io::Write::write_all(&mut zip, xml.as_bytes()).expect("its bytes");
    }
    zip.finish().expect("a package");
    out
}

/// `See [the site] now`, the link as Word writes it.
const LINKED: &str = concat!(
    r#"<w:p><w:r><w:t xml:space="preserve">See </w:t></w:r>"#,
    r#"<w:hyperlink r:id="rId9" w:tooltip="Our site" w:history="1"><w:r><w:rPr><w:rStyle w:val="Hyperlink"/></w:rPr><w:t>the site</w:t></w:r></w:hyperlink>"#,
    r#"<w:r><w:t xml:space="preserve"> now</w:t></w:r></w:p>"#,
);

fn open(bytes: Vec<u8>) -> Engine {
    let mut e = tests::test_engine_with_doc(DocumentTree::from_text(""));
    let evt = apply(
        &mut e,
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
    e
}

fn run(e: &mut Engine, cmd: Command) -> Event {
    let name = format!("{cmd:?}");
    let evt = apply(e, cmd);
    assert!(!matches!(evt, Event::Error { .. }), "{name}: {evt:?}");
    evt
}

fn select(e: &mut Engine, block: u32, from: u32, to: u32) {
    run(
        e,
        Command::SetSelection {
            range: BridgeLogicalRange {
                start: bpos_top(block, from),
                end: bpos_top(block, to),
            },
            caret: bpos_top(block, to),
        },
    );
}

fn type_text(e: &mut Engine, text: &str) {
    run(
        e,
        Command::InsertText {
            text: text.into(),
            at: None,
        },
    );
}

fn para(e: &Engine, block: usize) -> engine::Paragraph {
    e.undo.current().blocks[block]
        .as_paragraph()
        .expect("a paragraph")
        .clone()
}

/// The text of each link of a paragraph with its target.
fn links(p: &engine::Paragraph) -> Vec<(String, String)> {
    p.hyperlinks
        .iter()
        .map(|h| {
            (
                p.text[h.start as usize..h.end as usize].to_string(),
                h.target.clone(),
            )
        })
        .collect()
}

const SITE: &str = "https://example.com/a?b=1&c=2";

/// Typing at either end of an opened document's link stays OUTSIDE it and
/// is plain text; inside it joins. Google Docs does the same at the end; Word
/// joins there (measured 2026-12-24) - the owner's rule keeps ours.
#[test]
fn typing_at_the_edges_of_a_link_stays_outside_it() {
    let mut e = open(docx(LINKED));
    assert_eq!(links(&para(&e, 0)), [("the site".into(), SITE.into())]);

    select(&mut e, 0, 12, 12);
    type_text(&mut e, "X");
    assert_eq!(para(&e, 0).text, "See the siteX now");
    assert_eq!(links(&para(&e, 0)), [("the site".into(), SITE.into())]);

    select(&mut e, 0, 4, 4);
    type_text(&mut e, "Y");
    assert_eq!(para(&e, 0).text, "See Ythe siteX now");
    assert_eq!(links(&para(&e, 0)), [("the site".into(), SITE.into())]);

    select(&mut e, 0, 8, 8);
    type_text(&mut e, "Z");
    assert_eq!(para(&e, 0).text, "See YtheZ siteX now");
    assert_eq!(links(&para(&e, 0)), [("theZ site".into(), SITE.into())]);

    let p = para(&e, 0);
    let looks_linked = |at: u32| {
        let s = p.style_at(at);
        s.char_style.is_some() || s.color.is_some() || s.underline.is_some()
    };
    let linked: String = (0..p.text.len() as u32)
        .filter(|&at| looks_linked(at))
        .map(|at| p.text.as_bytes()[at as usize] as char)
        .collect();
    assert_eq!(linked, "theZ site", "and only the link looks like one");
}

/* ---- the commands (issue #846) --------------------------------------- */

use bridge::{DocumentPlace, LinkAddress, LinkDestination};

fn url(url: &str) -> Option<LinkAddress> {
    Some(LinkAddress::Url { url: url.into() })
}

fn set_link(e: &mut Engine, target: Option<LinkAddress>, text: Option<&str>) -> Event {
    apply(
        e,
        Command::SetLink {
            target,
            text: text.map(Into::into),
        },
    )
}

fn caret_of(evt: &Event) -> (BridgeLogicalPos, bool) {
    match evt {
        Event::SelectionChanged { range, .. } => (range.end.clone(), range.start == range.end),
        other => panic!("a SelectionChanged: {other:?}"),
    }
}

/// The paragraph `block` of the tree the selection is in.
fn edited(e: &Engine, block: usize) -> engine::Paragraph {
    e.with_selection_doc(|d| d.blocks[block].as_paragraph().expect("a paragraph").clone())
}

#[test]
fn a_selection_becomes_a_link_in_one_undo_step() {
    let mut e = open(docx("<w:p><w:r><w:t>Read the manual now</w:t></w:r></w:p>"));
    select(&mut e, 0, 5, 15);
    let depth = e.undo.depth();
    let evt = set_link(&mut e, url("https://example.com"), None);
    assert_eq!(caret_of(&evt), (bpos_top(0, 15), true), "at the link's end");
    assert_eq!(e.undo.depth(), depth + 1);
    assert_eq!(
        links(&para(&e, 0)),
        [("the manual".into(), "https://example.com".into())]
    );
    assert_eq!(
        para(&e, 0).style_at(6).char_style.as_deref(),
        Some("Hyperlink")
    );
    /* The caret stands at the link's end, where typing continues outside. */
    type_text(&mut e, "s");
    let p = para(&e, 0);
    assert_eq!(p.text, "Read the manuals now");
    assert_eq!(links(&p)[0].0, "the manual");
    assert_eq!(p.style_at(15).char_style, None);
    run(&mut e, Command::Undo);
    run(&mut e, Command::Undo);
    assert_eq!(links(&para(&e, 0)), []);
    assert_eq!(para(&e, 0).style_at(6).char_style, None);
}

#[test]
fn a_link_at_the_caret_shows_its_text_or_its_address() {
    let mut e = open(docx("<w:p><w:r><w:t>See </w:t></w:r></w:p>"));
    select(&mut e, 0, 4, 4);
    let evt = set_link(&mut e, url("https://example.com"), Some("here"));
    assert_eq!(caret_of(&evt).0, bpos_top(0, 8));
    assert_eq!(para(&e, 0).text, "See here");
    let evt = set_link(&mut e, url("mailto:a@b.example"), Some(""));
    assert!(
        matches!(evt, Event::SelectionChanged { .. }),
        "at a link's end the link itself is edited: {evt:?}"
    );
    assert_eq!(
        links(&para(&e, 0)),
        [("here".into(), "mailto:a@b.example".into())]
    );
}

/// The dialog and the card read what the command acts on.
#[test]
fn the_context_and_the_caret_name_the_link() {
    let mut e = open(docx(LINKED));
    select(&mut e, 0, 6, 6);
    let Event::LinkContext { link, text } = apply(&mut e, Command::GetLinkContext) else {
        panic!("a LinkContext");
    };
    let link = link.expect("the link");
    assert_eq!((link.start, link.end), (4, 12));
    assert_eq!(link.address, SITE);
    assert_eq!(link.destination, LinkDestination::Url { url: SITE.into() });
    assert_eq!(link.tooltip.as_deref(), Some("Our site"));
    assert_eq!(text.as_deref(), Some("the site"));
    let Event::SelectionChanged { link_at_caret, .. } = e.selection_changed() else {
        panic!("a SelectionChanged");
    };
    let at_caret = link_at_caret.expect("the link");
    assert!(at_caret.rect.is_some_and(|r| r.w > 0.0 && r.h > 0.0));
    select(&mut e, 0, 1, 1);
    let Event::SelectionChanged { link_at_caret, .. } = e.selection_changed() else {
        panic!("a SelectionChanged");
    };
    assert_eq!(link_at_caret, None);
    /* A selection is what a new link would show. */
    select(&mut e, 0, 0, 3);
    let evt = apply(&mut e, Command::GetLinkContext);
    let Event::LinkContext { link: None, text } = evt else {
        panic!("no link: {evt:?}");
    };
    assert_eq!(text.as_deref(), Some("See"));
}

#[test]
fn an_unsafe_or_missing_address_is_refused_and_changes_nothing() {
    let mut e = open(docx(LINKED));
    select(&mut e, 0, 0, 3);
    let before = (e.undo.depth(), e.mutation_seq);
    let missing = LinkAddress::Place {
        place: DocumentPlace::Bookmark {
            name: "Nowhere".into(),
        },
    };
    let no_heading = LinkAddress::Place {
        place: DocumentPlace::Heading {
            path: BridgeBlockPath::top(9),
        },
    };
    for (target, kind) in [
        (url("javascript:alert(1)"), "InvalidArgument"),
        (url("file:///etc/passwd"), "InvalidArgument"),
        (url("/relative"), "InvalidArgument"),
        (None, "InvalidArgument"),
        (Some(missing), "NoSuchTarget"),
        (Some(no_heading), "NoSuchTarget"),
    ] {
        let label = format!("{target:?}");
        let evt = set_link(&mut e, target, None);
        let Event::Error { kind: Some(k), .. } = &evt else {
            panic!("{label}: {evt:?}");
        };
        assert_eq!(k.name(), kind, "{label}");
    }
    assert_eq!((e.undo.depth(), e.mutation_seq), before);
}

/// A link to a bookmark has the name the bookmark has, however it was typed:
/// other readers of the file compare names exactly.
#[test]
fn a_link_to_a_bookmark_takes_its_spelling() {
    let marked = concat!(
        r#"<w:p><w:bookmarkStart w:id="3" w:name="Budget"/>"#,
        r#"<w:r><w:t>Costs</w:t></w:r><w:bookmarkEnd w:id="3"/></w:p>"#,
    );
    let mut e = open(docx(&format!("{marked}{LINKED}")));
    select(&mut e, 1, 0, 3);
    let name = "BUDGET".to_string();
    let place = LinkAddress::Place {
        place: DocumentPlace::Bookmark { name },
    };
    let evt = set_link(&mut e, Some(place), None);
    assert!(matches!(evt, Event::SelectionChanged { .. }), "{evt:?}");
    let made = &links(&para(&e, 1))[0];
    assert_eq!(*made, ("See".to_string(), "#Budget".to_string()));
}

/// TEMPORARY probe of review finding links.md L5: writes what a save holds,
/// asserts nothing. To be removed.
#[test]
fn l5_probe() {
    use std::io::Read;
    let header = format!(
        r#"<w:hdr xmlns:w="{W}" xmlns:r="{R}"><w:p><w:hyperlink r:id="rId1"><w:r><w:t>the site</w:t></w:r></w:hyperlink></w:p></w:hdr>"#
    );
    let rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{R}/hyperlink" Target="https://a.example/" TargetMode="External"/></Relationships>"#
    );
    let two = r#"<w:p><w:pPr><w:sectPr><w:headerReference w:type="default" r:id="rId20"/></w:sectPr></w:pPr><w:r><w:t>One</w:t></w:r></w:p><w:p><w:r><w:t>Two</w:t></w:r></w:p>"#;
    let enter = || Command::EnterHeaderFooter {
        page: 1,
        area: bridge::HeaderFooterArea::Header,
        slot: None,
    };
    let part = ("header1.xml", "header", "header", &*header, &*rels);
    let mut e = open(docx_with(two, &[part]));
    let mut out = String::new();
    out += &format!("enter: {:?}\n", apply(&mut e, enter()));
    out += &format!("links inherited: {:?}\n", links(&edited(&e, 0)));
    apply(&mut e, Command::SetHeaderFooterLink { linked: false });
    out += &format!("links forked: {:?}\n", links(&edited(&e, 0)));
    let Event::DocumentSaved { bytes, .. } = apply(&mut e, Command::SaveDocx) else {
        panic!("SaveDocx");
    };
    let mut z = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
    for i in 0..z.len() {
        let mut f = z.by_index(i).expect("entry");
        let mut xml = String::new();
        let name = f.name().to_string();
        if name.contains("header") && f.read_to_string(&mut xml).is_ok() {
            out += &format!("{name}: {xml}\n");
        } else {
            out += &format!("{name}\n");
        }
    }
    let mut again = open(bytes);
    apply(&mut again, enter());
    out += &format!("links reopened: {:?}\n", links(&edited(&again, 0)));
    let to = "/tmp/claude-1000/s/964833777813/scratchpad/links/l5.txt";
    let _ = std::fs::write(to, out);
}

/// Every story: a link is made, read back, changed and removed where the caret
/// is, and the caret can be sent back to a place in the body.
#[test]
fn links_work_in_every_story() {
    use bridge::HeaderFooterArea as Area;
    for area in [
        Area::Header,
        Area::Footer,
        Area::Footnote,
        Area::Endnote,
        Area::TextBox,
    ] {
        let mut e = tests::test_engine_with_doc(DocumentTree::from_blocks(vec![
            heading("Scope", 1),
            body("body text"),
        ]));
        select(&mut e, 1, 4, 4);
        let at = bpos_top(1, 4);
        let enter = match area {
            Area::Header | Area::Footer => Command::EnterHeaderFooter {
                page: 0,
                area,
                slot: None,
            },
            Area::Footnote => Command::InsertFootnote { at },
            Area::Endnote => Command::InsertEndnote { at },
            Area::TextBox => Command::InsertTextBox {
                at,
                width_emu: 1_371_600,
                height_emu: 685_800,
            },
        };
        run(&mut e, enter);
        let place = LinkAddress::Place {
            place: DocumentPlace::Heading {
                path: BridgeBlockPath::top(0),
            },
        };
        let evt = set_link(&mut e, Some(place), None);
        assert!(
            matches!(evt, Event::SelectionChanged { .. }),
            "{area:?}: {evt:?}"
        );
        let made = links(&edited(&e, 0));
        assert_eq!(made.len(), 1, "{area:?}");
        assert_eq!(made[0].0, "Scope", "{area:?}: a heading's own text");
        assert!(made[0].1.starts_with("#_Hlk"), "{area:?}: {}", made[0].1);
        assert!(
            e.undo.current().link_style().is_some(),
            "{area:?}: the style a save writes"
        );
        let Event::SelectionChanged {
            link_at_caret: Some(link),
            ..
        } = &evt
        else {
            panic!("{area:?}: the link at the caret");
        };
        assert_eq!(
            link.destination,
            LinkDestination::Place {
                name: made[0].1[1..].to_string(),
                title: Some("Scope".into()),
            },
            "{area:?}"
        );
        run(
            &mut e,
            Command::SetLink {
                target: url("https://example.com"),
                text: Some("the site".into()),
            },
        );
        assert_eq!(
            links(&edited(&e, 0)),
            [("the site".into(), "https://example.com".into())],
            "{area:?}"
        );
        run(&mut e, Command::RemoveLink);
        let p = edited(&e, 0);
        assert_eq!(links(&p), [], "{area:?}");
        assert!(p.text.ends_with("the site"), "{area:?}: {}", p.text);
        let evt = run(
            &mut e,
            Command::GoToPlace {
                place: DocumentPlace::Heading {
                    path: BridgeBlockPath::top(0),
                },
            },
        );
        assert_eq!(caret_of(&evt), (bpos_top(0, 0), true), "{area:?}");
        assert!(!e.story_active(), "{area:?}: back in the body");
    }
}

/// Review mode records a changed link as a replacement; reject brings the
/// original back.
#[test]
fn a_link_edit_is_recorded_in_review_mode() {
    let mut e = open(docx(LINKED));
    run(&mut e, Command::ToggleTrackChanges { enabled: true });
    select(&mut e, 0, 6, 6);
    run(&mut e, Command::RemoveLink);
    let p = para(&e, 0);
    assert_eq!(p.text, "See the sitethe site now");
    assert_eq!(links(&p), [("the site".into(), SITE.into())]);
    assert!(!p.revisions.is_empty());
    run(&mut e, Command::RejectAllRevisions);
    let p = para(&e, 0);
    assert_eq!(p.text, "See the site now");
    assert_eq!(links(&p), [("the site".into(), SITE.into())]);
}

/// Following a link to a place on a page that was not laid out yet lays it out
/// and shows the caret there.
#[test]
fn a_far_place_is_laid_out_and_reached() {
    let mut blocks: Vec<engine::Block> = (0..1500).map(|i| body(&format!("line {i}"))).collect();
    blocks.push(heading("The end", 1));
    let mut e = tests::test_engine_with_doc(DocumentTree::from_blocks(blocks));
    let laid = |e: &Engine| {
        let snap = e.layout_snapshot.borrow();
        snap.as_ref().map_or(0, |s| s.pages.len())
    };
    select(&mut e, 0, 0, 0);
    let before = laid(&e);
    let evt = run(
        &mut e,
        Command::GoToPlace {
            place: DocumentPlace::Heading {
                path: BridgeBlockPath::top(1500),
            },
        },
    );
    assert!(laid(&e) > before, "{before} -> {}", laid(&e));
    let Event::SelectionChanged { range, caret, .. } = evt else {
        panic!("a SelectionChanged");
    };
    assert_eq!(range.start, bpos_top(1500, 0));
    assert!(
        caret.y > 5000.0,
        "the real place, not a fallback: {caret:?}"
    );
}

/// A point on a link's text answers the link; beside it, below the line and in
/// the margin there is none, and the caret stays.
#[test]
fn the_link_under_a_point_is_found_without_moving_the_caret() {
    let mut e = open(docx(LINKED));
    select(&mut e, 0, 6, 6);
    let Event::SelectionChanged {
        link_at_caret: Some(link),
        ..
    } = e.selection_changed()
    else {
        panic!("the link");
    };
    let r = link.rect.expect("its place");
    select(&mut e, 0, 0, 0);
    let mut at = |x: f32, y: f32| {
        let evt = apply(
            &mut e,
            Command::ResolveLinkAtPoint {
                page: 0,
                at: BridgePoint { x, y },
            },
        );
        let Event::LinkTarget { link } = evt else {
            panic!("a LinkTarget: {evt:?}");
        };
        link.map(|l| l.address)
    };
    let mid = r.y + r.h / 2.0;
    assert_eq!(at(r.x + r.w / 2.0, mid).as_deref(), Some(SITE));
    assert_eq!(at(r.x + 1.0, mid).as_deref(), Some(SITE));
    assert_eq!(at(r.x - 4.0, mid), None);
    assert_eq!(at(r.x + r.w + 4.0, mid), None);
    assert_eq!(at(r.x + r.w / 2.0, r.y + r.h + 40.0), None);
    let caret = e.selection.clone().expect("a selection").caret;
    assert_eq!(caret, bpos_top(0, 0));
}
