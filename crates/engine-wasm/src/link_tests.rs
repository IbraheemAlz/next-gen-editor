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
