//! Issue #896 - alternative text and the decorative mark in an object's own
//! markup.

use super::*;
use crate::FloatAnchor;

const MARK: &str = r#"<a:ext uri="{C183D7F6-B498-43B3-948B-1728B52AA6E4}"><adec:decorative xmlns:adec="http://schemas.microsoft.com/office/drawing/2017/decorative" val="1"/></a:ext>"#;

fn object(source: Option<&str>, anchor: Option<Option<&str>>) -> InlineObject {
    InlineObject {
        at: 0,
        kind: InlineKind::Image {
            rel_id: "rId4".into(),
            width_emu: 914_400,
            height_emu: 914_400,
            media_key: None,
            framing: Default::default(),
        },
        anchor: anchor.map(|doc_pr| {
            Box::new(FloatAnchor {
                doc_pr_xml: doc_pr.map(str::to_string),
                ..FloatAnchor::default()
            })
        }),
        source_xml: source.map(|s| s.as_bytes().to_vec()),
        drawing: None,
        look: None,
    }
}

fn source(io: &InlineObject) -> &str {
    core::str::from_utf8(io.source_xml.as_deref().expect("has markup")).expect("is text")
}

fn anchor_doc_pr(io: &InlineObject) -> Option<&str> {
    io.anchor.as_ref()?.doc_pr_xml.as_deref()
}

fn says(text: &str, decorative: Option<bool>) -> Option<AltText> {
    Some(AltText {
        text: text.into(),
        decorative,
    })
}

/// One of Word's own in-line pictures, `props` being its `<wp:docPr>`.
fn picture(props: &str, copy: &str) -> String {
    format!(
        "<w:drawing><wp:inline distT=\"0\"><wp:extent cx=\"914400\" cy=\"914400\"/>{props}\
         <wp:cNvGraphicFramePr/><a:graphic xmlns:a=\"{NS_A}\"><a:graphicData uri=\"x\">\
         <pic:pic><pic:nvPicPr>{copy}<pic:cNvPicPr/></pic:nvPicPr></pic:pic>\
         </a:graphicData></a:graphic></wp:inline></w:drawing>"
    )
}

/// A description goes behind the name, where Word writes it, and into the
/// picture's copy only where that has one; every other byte stays.
#[test]
fn a_description_is_written_into_the_objects_own_markup() {
    let mut io = object(
        Some(&picture(
            r#"<wp:docPr id="7" name="Picture 7" title="t"/>"#,
            r#"<pic:cNvPr id="7" name="Picture 7"/>"#,
        )),
        None,
    );
    assert_eq!(io.alt_text(), says("", Some(false)));
    assert!(io.set_alt_text("A cat & \"its\" <box>", false));
    let described = r#"<wp:docPr id="7" name="Picture 7" descr="A cat &amp; &quot;its&quot; &lt;box&gt;" title="t"/>"#;
    assert_eq!(
        source(&io),
        picture(described, r#"<pic:cNvPr id="7" name="Picture 7"/>"#)
    );
    assert_eq!(io.alt_text(), says("A cat & \"its\" <box>", Some(false)));
    assert_eq!(
        io.image_label(),
        Some((
            Some("Picture 7".into()),
            Some("A cat & \"its\" <box>".into())
        ))
    );
    assert!(
        !io.set_alt_text("A cat & \"its\" <box>", false),
        "no change"
    );

    let copied = |descr: &str| {
        picture(
            &format!("<wp:docPr id=\"7\" name=\"P\"{descr}/>"),
            &format!("<pic:cNvPr id=\"7\" name=\"P\"{descr}/>"),
        )
    };
    let mut io = object(Some(&copied(" descr=\"old\"")), None);
    assert!(io.set_alt_text("new", false));
    assert_eq!(source(&io), copied(" descr=\"new\""));
    assert!(io.set_alt_text("  ", false), "blanks describe nothing");
    assert_eq!(source(&io), copied(""));
}

/// Line breaks survive the attribute, whatever kind was typed, and nothing
/// that XML cannot carry gets into it.
#[test]
fn a_description_keeps_its_lines() {
    let mut io = object(None, None);
    assert!(io.set_alt_text(
        "one\r\ntwo\rthree\u{2028}four\u{C}\u{E}\u{1}\u{FFFC}\tfive",
        false
    ));
    assert_eq!(
        source(&io),
        "<wp:docPr id=\"1\" name=\"Picture\" \
         descr=\"one&#xA;two&#xA;three&#xA;four&#xA;&#xA;&#x9;five\"/>"
    );
    assert_eq!(
        io.alt_text().unwrap().text,
        "one\ntwo\nthree\nfour\n\n\tfive"
    );
    /* Office's own "Description automatically generated". */
    let mut io = object(
        Some(&picture(
            "<wp:docPr id=\"1\" name=\"P\" descr=\"A cat&#xD;&#xA;&#xA;generated\"/>",
            "",
        )),
        None,
    );
    assert_eq!(io.alt_text().unwrap().text, "A cat\n\ngenerated");
    assert!(!io.set_alt_text("A cat\n\ngenerated", false));
}

/// The mark is an extension of the `<wp:docPr>`, the last thing in it, and is
/// switched where it stands once it is there.
#[test]
fn an_object_is_marked_as_decorative() {
    let mut io = object(Some(&picture(r#"<wp:docPr id="1" name="P"/>"#, "")), None);
    assert!(io.set_alt_text("", true));
    assert!(io.is_decorative());
    let list = |mark: &str| format!("<a:extLst xmlns:a=\"{NS_A}\">{mark}</a:extLst>");
    let marked = |mark: &str| format!("<wp:docPr id=\"1\" name=\"P\">{}</wp:docPr>", list(mark));
    assert_eq!(source(&io), picture(&marked(MARK), ""));
    assert!(io.set_alt_text("", false));
    assert!(!io.is_decorative());
    let off = MARK.replace("val=\"1\"", "val=\"0\"");
    assert_eq!(source(&io), picture(&marked(&off), ""));

    /* Behind the link, and in the list that is there. */
    let props = |inside: &str| {
        format!("<wp:docPr id=\"1\" name=\"P\"><a:hlinkClick r:id=\"rId9\"/>{inside}</wp:docPr>")
    };
    let mut io = object(Some(&picture(&props(""), "")), None);
    assert!(io.set_alt_text("", true));
    assert_eq!(source(&io), picture(&props(&list(MARK)), ""));
    let other = "<a:ext uri=\"{28A0092B}\"/>";
    let mut io = object(Some(&picture(&props(&list(other)), "")), None);
    assert!(io.set_alt_text("kept beside the mark", true));
    assert_eq!(
        io.alt_text(),
        says("kept beside the mark", Some(true)),
        "the text stays for the day the mark goes"
    );
    let both = props(&list(&format!("{other}{MARK}")))
        .replace("name=\"P\"", "name=\"P\" descr=\"kept beside the mark\"");
    assert_eq!(source(&io), picture(&both, ""));
    /* An empty list is opened, in the prefix it has. */
    let mut io = object(Some(&picture(&props("<d:extLst/>"), "")), None);
    assert!(io.set_alt_text("", true));
    let own_prefix = MARK
        .replace("<a:ext", "<d:ext")
        .replace("</a:ext", "</d:ext");
    assert_eq!(
        source(&io),
        picture(&props(&format!("<d:extLst>{own_prefix}</d:extLst>")), "")
    );
}

/// A Strict document names the drawing namespace otherwise.
#[test]
fn the_mark_is_written_in_the_objects_own_namespace() {
    const STRICT: &str = "http://purl.oclc.org/ooxml/drawingml/main";
    let xml = picture(r#"<wp:docPr id="1" name="P"/>"#, "").replace(NS_A, STRICT);
    let mut io = object(Some(&xml), None);
    assert!(io.set_alt_text("", true));
    assert!(source(&io).contains(&format!("<a:extLst xmlns:a=\"{STRICT}\">")));
    assert!(!source(&io).contains(NS_A));
}

/// The two copies of a floating object's `<wp:docPr>` go together.
#[test]
fn a_floating_object_keeps_its_two_copies_alike() {
    let props = r#"<wp:docPr id="3" name="Photo" descr="old"/>"#;
    let float = |props: &str| {
        format!(
            "<w:drawing><wp:anchor behindDoc=\"0\"><wp:wrapNone/>{props}<wp:cNvGraphicFramePr/>\
             </wp:anchor></w:drawing>"
        )
    };
    let mut io = object(Some(&float(props)), Some(Some(props)));
    assert!(io.set_alt_text("new", true));
    let copy = anchor_doc_pr(&io).expect("has one").to_string();
    assert!(copy.starts_with(r#"<wp:docPr id="3" name="Photo" descr="new"><a:extLst"#));
    assert_eq!(source(&io), float(&copy));

    /* Without markup the anchor's copy is the only one. */
    let mut io = object(None, Some(None));
    assert_eq!(io.alt_text(), says("", Some(false)));
    assert!(io.set_alt_text("made here", false));
    assert_eq!(io.source_xml, None);
    assert_eq!(
        anchor_doc_pr(&io),
        Some("<wp:docPr id=\"1\" name=\"Picture\" descr=\"made here\"/>")
    );
    /* A drawing that lacks the element gets it, at its place. */
    let mut io = object(Some(&float("")), Some(None));
    assert!(io.set_alt_text("late", false));
    let made = "<wp:docPr id=\"1\" name=\"Picture\" descr=\"late\"/>";
    assert_eq!(source(&io), float(made));
    assert_eq!(anchor_doc_pr(&io), Some(made));
}

/// Every branch of an `mc:AlternateContent` describes the same object; what
/// stands inside a text or a group is another one.
#[test]
fn every_branch_says_the_same_and_nothing_inside_does() {
    let branches = |own: &str, alt: &str| {
        format!(
            "<mc:AlternateContent><mc:Choice Requires=\"wps\"><w:drawing><wp:inline>\
             <wp:docPr id=\"1\" name=\"Shape\"{own}/><a:graphic><wps:wsp><wps:txbx>\
             <w:txbxContent><w:drawing><wp:inline><wp:docPr id=\"2\" name=\"Inner\"/></wp:inline>\
             </w:drawing><w:pict><v:shape id=\"i\"/></w:pict></w:txbxContent></wps:txbx></wps:wsp>\
             </a:graphic></wp:inline></w:drawing></mc:Choice><mc:Fallback><w:pict>\
             <v:shapetype id=\"t\"/><v:group id=\"g\"{alt}><v:rect id=\"r\"/></v:group></w:pict>\
             </mc:Fallback></mc:AlternateContent>"
        )
    };
    let mut io = object(Some(&branches("", "")), None);
    assert!(io.set_alt_text("A star", false));
    assert_eq!(
        source(&io),
        branches(" descr=\"A star\"", " alt=\"A star\"")
    );
}

/// A VML picture has a description and no room for the mark.
#[test]
fn a_vml_picture_is_described_by_its_alt() {
    let vml = |alt: &str| {
        format!(
            "<w:pict><v:shapetype id=\"t\" alt=\"no\"/><v:shape id=\"s\"{alt} style=\"x\">\
             <v:imagedata r:id=\"rId4\"/></v:shape></w:pict>"
        )
    };
    let mut io = object(Some(&vml(" alt=\"Scan\"")), None);
    assert_eq!(io.alt_text(), says("Scan", None));
    assert_eq!(io.image_label(), Some((None, Some("Scan".into()))));
    assert!(!io.set_alt_text("Scan", true), "it cannot be marked");
    assert!(io.set_alt_text("Page 1", true));
    assert_eq!(source(&io), vml(" alt=\"Page 1\""));
    assert_eq!(io.alt_text(), says("Page 1", None));
    /* A drawing made in its place keeps saying it. */
    assert_eq!(
        io.doc_pr_xml(),
        "<wp:docPr id=\"1\" name=\"Picture\" descr=\"Page 1\"/>"
    );
    assert!(io.set_alt_text("", false));
    assert_eq!(source(&io), vml(""));
    assert_eq!(io.doc_pr_xml(), STOCK_DOC_PR);
}

/// A quoted `>` ends no tag, and a longer element name is another element.
#[test]
fn a_label_is_read_out_of_awkward_markup() {
    let io = object(
        Some(&picture(
            r#"<wp:docPrX name="no"/><wp:docPr id="1" name="a > b" descr='2 > 1'/>"#,
            "",
        )),
        None,
    );
    assert_eq!(
        io.image_label(),
        Some((Some("a > b".into()), Some("2 > 1".into())))
    );
    for broken in [
        "<wp:docPr",
        "<wp:docPr name=\"x",
        "<w:drawing><wp:inline>",
        "",
        "<v:shape",
        "<",
    ] {
        let mut io = object(Some(broken), None);
        let was = io.clone();
        /* Never a panic, and no change where there is no place for one. */
        if !io.set_alt_text("described", true) {
            assert_eq!(io, was, "{broken}");
        }
        let _ = (io.image_label(), io.doc_pr_xml());
    }
}

/// Only what can be described is.
#[test]
fn a_note_mark_is_not_described() {
    let mut io = object(None, None);
    io.kind = InlineKind::NoteSelfRef {
        kind: crate::NoteKind::Footnote,
    };
    assert_eq!(io.alt_text(), None);
    assert!(!io.set_alt_text("x", true));
    assert_eq!(io.source_xml, None);
}

/// The edit at an address: one changed paragraph, or none.
#[test]
fn a_document_edit_changes_one_picture_and_only_when_it_says_something_new() {
    let mut p = crate::Paragraph {
        text: "a\u{FFFC}b\u{FFFC}".into(),
        ..Default::default()
    };
    for at in [1, 5] {
        let mut io = object(None, None);
        io.at = at;
        p.inline_objects.push(io);
    }
    let doc = DocumentTree {
        blocks: vec![crate::Block::Paragraph(p)].into(),
        ..Default::default()
    };
    let path = BlockPath::top(0);
    let next = doc
        .try_set_alt_text_at(&path, 5, "second", false)
        .expect("changes it");
    let texts = |d: &DocumentTree| -> Vec<String> {
        d.paragraph_at_path(&path)
            .unwrap()
            .inline_objects
            .iter()
            .map(|o| o.alt_text().unwrap().text)
            .collect()
    };
    assert_eq!(texts(&next), ["", "second"]);
    assert!(next.paragraph_at_path(&path).unwrap().dirty);
    assert!(
        next.try_set_alt_text_at(&path, 5, "second", false)
            .is_none()
    );
    assert!(
        doc.try_set_alt_text_at(&path, 0, "nothing there", false)
            .is_none()
    );
}

/// A copied picture says the same after a paste, and a picture from a web
/// page brings its own `alt`.
#[test]
fn a_description_crosses_the_clipboard() {
    let mut io = object(None, None);
    io.set_alt_text("Fish & \"chips\"\nfor two", true);
    let p = crate::Paragraph {
        text: "\u{FFFC}".into(),
        inline_objects: vec![io],
        ..Default::default()
    };
    let html = crate::html::to_html(&[p]);
    let back = crate::html::from_html(&html);
    assert_eq!(
        back[0].inline_objects[0].alt_text(),
        says("Fish & \"chips\"\nfor two", Some(true)),
        "{html}"
    );
    let web = "<p><img data-rel-id=\"rId4\" alt='Our &quot;logo&quot;'></p>";
    assert_eq!(
        crate::html::from_html(web)[0].inline_objects[0].alt_text(),
        says("Our \"logo\"", Some(false))
    );
    let silent = "<p><img data-rel-id=\"rId4\" alt=\"\"></p>";
    assert_eq!(
        crate::html::from_html(silent)[0].inline_objects[0].source_xml,
        None
    );
}
