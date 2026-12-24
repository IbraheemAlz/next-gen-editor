//! Issues #941 / #167 - shapes and text boxes that were resized, moved or
//! given another wrap, through a whole save: what the file says afterwards is
//! what the document says, in DrawingML and in VML, and every byte beside it
//! is the source's.

use crate::test_fixtures::{SHAPES_DOCUMENT_XML, docx_of};
use crate::{read_docx, save_docx};
use engine::{
    BlockPath, DocumentTree, FloatOffset, InlineKind, InlineObject, PictureWrap, WrapKind,
};

const PT: i64 = 12_700;

/// A document with `run` as the content of its first paragraph's only run.
pub(super) fn package(run: &str) -> (String, DocumentTree) {
    let root = SHAPES_DOCUMENT_XML
        .split_once("<w:body>")
        .expect("a body")
        .0;
    /* As Word declares it, in a document that uses it. */
    let w10 = match run.contains("<w10:") {
        true => " xmlns:w10=\"urn:schemas-microsoft-com:office:word\"",
        false => "",
    };
    let root = root.trim_end_matches('>').to_string() + w10 + ">";
    let xml = format!(
        "{root}<w:body><w:p><w:r>{run}</w:r></w:p><w:p><w:r><w:t>below</w:t></w:r></w:p>\
         <w:sectPr/></w:body></w:document>"
    );
    let doc = read_docx(&docx_of(&xml, &[], &[])).expect("reads").document;
    (xml, doc)
}

pub(super) fn the_object(doc: &DocumentTree) -> &InlineObject {
    let p = doc.paragraph_at_path(&BlockPath::top(0)).expect("it");
    p.inline_objects.first().expect("an object")
}

fn size(doc: &DocumentTree) -> (i64, i64) {
    match &the_object(doc).kind {
        InlineKind::Image {
            width_emu,
            height_emu,
            ..
        }
        | InlineKind::TextBox {
            width_emu,
            height_emu,
            ..
        } => (*width_emu, *height_emu),
        other => panic!("{other:?}"),
    }
}

/// Where it stands (from its column and paragraph), its wrap, behind the text.
type Place = ((FloatOffset, FloatOffset), WrapKind, bool);

fn place(doc: &DocumentTree) -> Option<Place> {
    let a = the_object(doc).anchor.as_deref()?;
    let at = (a.position_h.offset, a.position_v.offset);
    Some((at, a.wrap, a.behind_doc))
}

/// Saved and opened again: the document part, and the document, which has the
/// size and the place of `doc`.
#[track_caller]
pub(super) fn saved(doc: &DocumentTree) -> (String, DocumentTree) {
    let bytes = save_docx(doc).expect("saves");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("zip");
    let mut xml = String::new();
    let mut part = zip.by_name("word/document.xml").expect("part");
    std::io::Read::read_to_string(&mut part, &mut xml).expect("utf-8");
    let again = read_docx(&bytes).expect("reads again");
    assert!(again.warnings.is_empty(), "{:?}\n{xml}", again.warnings);
    assert_eq!(size(&again.document), size(doc), "{xml}");
    assert_eq!(place(&again.document), place(doc), "{xml}");
    (xml, again.document)
}

pub(super) fn resized(doc: &DocumentTree, (w, h): (i64, i64)) -> DocumentTree {
    doc.try_resize_inline_image_at(&BlockPath::top(0), 0, w, h)
        .expect("another size")
}

fn moved(doc: &DocumentTree, (h, v): (i64, i64)) -> DocumentTree {
    doc.try_move_floating_image_at(&BlockPath::top(0), 0, h, v)
        .expect("another place")
}

fn wrap(doc: &DocumentTree, wrap: PictureWrap) -> DocumentTree {
    doc.try_set_picture_wrap_at(&BlockPath::top(0), 0, wrap, (3 * PT, 4 * PT))
        .expect("another wrap")
}

fn floating(kind: WrapKind) -> PictureWrap {
    PictureWrap::Floating {
        wrap: kind,
        behind_doc: false,
    }
}

const BEHIND: PictureWrap = PictureWrap::Floating {
    wrap: WrapKind::None,
    behind_doc: true,
};

/// The acceptance of #941: an oval keeps its new size, and nothing else of the
/// file moves.
#[test]
fn a_vml_oval_keeps_its_new_size() {
    let oval = r##"<w:pict><v:oval style="width:80pt;height:40pt" fillcolor="#92d050" strokeweight="2pt"/></w:pict>"##;
    let (xml, doc) = package(oval);
    assert_eq!(saved(&doc).0, xml, "untouched, it is the source's");
    let (new, _) = saved(&resized(&doc, (100 * PT, 60 * PT + 3)));
    assert_eq!(
        new,
        xml.replace("width:80pt;height:40pt", "width:100pt;height:60.0002pt")
    );
    /* And back: the source's bytes but for the spelling of the number. */
    let back = resized(&resized(&doc, (100 * PT, 40 * PT)), (80 * PT, 40 * PT));
    assert_eq!(saved(&back).0, xml);
}

/// The units of the file stay, and so does what an OLE object carries beside
/// its shape.
#[test]
fn an_ole_object_and_other_units() {
    let ole = concat!(
        r##"<w:object w:dxaOrig="1440" w:dyaOrig="1440"><v:shape id="_x0000_i1025" type="#_x0000_t75" "##,
        r##"style="width:1in;height:2.54cm" o:ole=""/><o:OLEObject Type="Embed" ProgID="Equation.3" "##,
        r#"ShapeID="_x0000_i1025" DrawAspect="Content" ObjectID="_1"/></w:object>"#
    );
    let (xml, doc) = package(ole);
    assert_eq!(size(&doc), (914_400, 914_400));
    let (new, _) = saved(&resized(&doc, (1_371_600, 180_001)));
    let style = "width:1.5in;height:0.500003cm";
    assert_eq!(new, xml.replace("width:1in;height:2.54cm", style));
}

/// A shape that closes itself opens for its `<w10:wrap>`, whose namespace the
/// file did not know: the element brings it along.
#[test]
fn a_vml_shape_leaves_the_line_and_goes_back() {
    let (xml, doc) = package(
        r##"<w:pict><v:rect id="r1" style="width:80pt;height:40pt" fillcolor="#92d050"/></w:pict>"##,
    );
    let out = wrap(&doc, floating(WrapKind::Square));
    let (new, again) = saved(&out);
    for part in [
        "position:absolute;margin-left:3pt;margin-top:4pt;width:80pt;height:40pt;z-index:",
        "mso-wrap-distance-left:9pt",
        "mso-position-horizontal-relative:text;mso-position-vertical-relative:text\"",
        concat!(
            r##"fillcolor="#92d050"><w10:wrap xmlns:w10="urn:schemas-microsoft-com:office:word" type="square"/>"##,
            "</v:rect></w:pict>"
        ),
    ] {
        assert!(new.contains(part), "{part} in {new}");
    }
    let next = moved(&again, (30 * PT, -5 * PT));
    let (_, again) = saved(&next);
    let (behind, again) = saved(&wrap(&again, BEHIND));
    assert!(behind.contains("z-index:-") && !behind.contains("<w10:wrap"));
    let (inline, _) = saved(&wrap(&again, PictureWrap::InLine));
    assert!(
        inline.contains(
            r##"<v:rect id="r1" style="width:80pt;height:40pt" fillcolor="#92d050"></v:rect>"##
        ),
        "{inline}"
    );
    assert_eq!(
        xml.matches("<w:p>").count(),
        inline.matches("<w:p>").count()
    );
}

/// Word's own spelling: aligned places, shares of the page, the packed
/// DrawingML copy, an anchor lock.
#[test]
fn the_words_that_would_win_over_the_new_ones_go() {
    let (_, doc) = package(concat!(
        r##"<w:pict><v:shape id="s1" type="#_x0000_t202" alt="A &quot;b&quot;" style="position:absolute;margin-left:0;"##,
        r#"margin-top:0;width:100pt;height:50pt;z-index:251659264;visibility:visible;mso-width-percent:400;"#,
        r#"mso-position-horizontal:center;mso-position-horizontal-relative:margin;mso-position-vertical:absolute;"#,
        r#"mso-position-vertical-relative:text;font-family:&quot;A&quot;" o:gfxdata="UEsDBBQ" o:allowincell="f">"#,
        r#"<v:textbox><w:txbxContent><w:p><w:r><w:t>in it</w:t></w:r></w:p></w:txbxContent></v:textbox>"#,
        r#"<w10:wrap type="tight" anchorx="margin"/></v:shape></w:pict>"#
    ));
    let (new, _) = saved(&moved(
        &resized(&doc, (90 * PT, 50 * PT)),
        (10 * PT, 20 * PT),
    ));
    assert!(
        new.contains(concat!(
            r##"<v:shape id="s1" type="#_x0000_t202" alt="A &quot;b&quot;" style="position:absolute;margin-left:10pt;"##,
            r#"margin-top:20pt;width:90pt;height:50pt;z-index:251659264;visibility:visible;"#,
            r#"mso-position-horizontal:absolute;mso-position-horizontal-relative:margin;mso-position-vertical:absolute;"#,
            r#"mso-position-vertical-relative:text;font-family:&quot;A&quot;" o:allowincell="f">"#
        )),
        "{new}"
    );
    assert!(
        new.contains(r#"<w10:wrap type="tight" anchorx="margin"/></v:shape>"#),
        "{new}"
    );
    assert!(new.contains("<w:t>in it</w:t>"));
}

/// A line, a polyline and a curve are as large as their points reach.
#[test]
fn what_is_drawn_by_points_is_moved_by_them() {
    let style = "position:absolute;z-index:3";
    for (shape, wanted) in [
        (
            r#"<v:line style="S" from="10pt,20pt" to="110pt,60pt" strokecolor="red"/>"#,
            r#"<v:line style="S" from="5pt,6pt" to="205pt,26pt" strokecolor="red"/>"#,
        ),
        /* From the lower left to the upper right, and a level one. */
        (
            r#"<v:line style="S" from="10pt,60pt" to="110pt,20pt"/>"#,
            r#"<v:line style="S" from="5pt,26pt" to="205pt,6pt"/>"#,
        ),
        (
            r#"<v:line style="S" from="10pt,20pt" to="110pt,20pt"/>"#,
            r#"<v:line style="S" from="5pt,6pt" to="205pt,26pt"/>"#,
        ),
        (
            r#"<v:polyline style="S" points="10pt,20pt,60pt,60pt,110pt,20pt"/>"#,
            r#"<v:polyline style="S" points="5pt,6pt,105pt,26pt,205pt,6pt"/>"#,
        ),
        (
            r#"<v:curve style="S" from="10pt,20pt" control1="60pt,20pt" control2="60pt,60pt" to="110pt,60pt"/>"#,
            r#"<v:curve style="S" from="5pt,6pt" control1="105pt,6pt" control2="105pt,26pt" to="205pt,26pt"/>"#,
        ),
    ] {
        let run = |s: &str| format!("<w:pict>{}</w:pict>", s.replace('S', style));
        let (_, doc) = package(&run(shape));
        let (new, _) = saved(&moved(
            &resized(&doc, (200 * PT, 20 * PT)),
            (5 * PT, 6 * PT),
        ));
        assert!(new.contains(&run(wanted)), "{wanted} in {new}");
        /* Moved alone, it keeps its size to the point. */
        saved(&moved(&doc, (0, 0)));
    }
}

/// A group is as large as its style says; its members keep their numbers.
#[test]
fn a_vml_group_is_scaled_by_its_style() {
    let group = r##"<w:pict><v:group style="width:200pt;height:100pt" coordsize="2000,1000"><v:rect style="position:absolute;left:0;top:0;width:900;height:900"/><v:oval style="position:absolute;left:1000;top:0;width:900;height:900"/></v:group></w:pict>"##;
    let (xml, doc) = package(group);
    let (new, _) = saved(&resized(&doc, (100 * PT, 50 * PT)));
    assert_eq!(
        new,
        xml.replace("width:200pt;height:100pt", "width:100pt;height:50pt")
    );
}

fn story(text: &str) -> String {
    format!("<w:txbxContent><w:p><w:r><w:t>{text}</w:t></w:r></w:p></w:txbxContent>")
}

/// Word's text box: the shape, and its twin for Word 2007.
fn word_box(place: &str, twin: &str) -> String {
    format!(
        concat!(
            r#"<mc:AlternateContent><mc:Choice Requires="wps"><w:drawing>{place}<a:graphic>"#,
            r#"<a:graphicData uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp>"#,
            r#"<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="1270000" cy="635000"/></a:xfrm>"#,
            r#"<a:prstGeom prst="rect"><a:avLst/></a:prstGeom></wps:spPr><wps:txbx>{story}</wps:txbx><wps:bodyPr/></wps:wsp>"#,
            r#"</a:graphicData></a:graphic>{close}</w:drawing></mc:Choice><mc:Fallback><w:pict>"#,
            r##"<v:shape id="b" o:spid="_x0000_s1026" type="#_x0000_t202" style="{twin}" o:gfxdata="UEsDB">"##,
            r#"<v:textbox>{story}</v:textbox>{lock}</v:shape></w:pict></mc:Fallback></mc:AlternateContent>"#
        ),
        place = place,
        story = story("old"),
        close = if place.contains("<wp:anchor") {
            "</wp:anchor>"
        } else {
            "</wp:inline>"
        },
        twin = twin,
        lock = if twin.contains("position") {
            r#"<w10:wrap type="square"/>"#
        } else {
            "<w10:anchorlock/>"
        },
    )
}

const FLOATING_BOX: &str = concat!(
    r#"<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" relativeHeight="251659264" "#,
    r#"behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1"><wp:simplePos x="0" y="0"/>"#,
    r#"<wp:positionH relativeFrom="column"><wp:posOffset>127000</wp:posOffset></wp:positionH>"#,
    r#"<wp:positionV relativeFrom="paragraph"><wp:posOffset>254000</wp:posOffset></wp:positionV>"#,
    r#"<wp:extent cx="1270000" cy="635000"/><wp:effectExtent l="0" t="0" r="0" b="0"/>"#,
    r#"<wp:wrapSquare wrapText="bothSides"/><wp:docPr id="4" name="Text Box 4" descr="Kept"/><wp:cNvGraphicFramePr/>"#
);
const INLINE_BOX: &str = concat!(
    r#"<wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="1270000" cy="635000"/>"#,
    r#"<wp:effectExtent l="0" t="0" r="0" b="0"/><wp:docPr id="4" name="Text Box 4" descr="Kept"/><wp:cNvGraphicFramePr/>"#
);
const FLOATING_TWIN: &str = "position:absolute;margin-left:10pt;margin-top:20pt;width:100pt;height:50pt;\
     z-index:251659264;visibility:visible;mso-position-horizontal-relative:text;\
     mso-position-vertical-relative:text;v-text-anchor:top";
const INLINE_TWIN: &str = "width:100pt;height:50pt;visibility:visible;mso-left-percent:-10001;mso-top-percent:-10001;v-text-anchor:top";

/// `saved`, and the twin as Word 2007 reads it: the same size and place.
#[track_caller]
fn saved_box(doc: &DocumentTree) -> (String, DocumentTree) {
    let (xml, again) = saved(doc);
    let twin = xml.split_once("<mc:Fallback>").expect("a twin").1;
    let twin = twin.split_once("</mc:Fallback>").expect("a twin").0;
    assert!(!twin.contains("gfxdata"), "{twin}");
    let (_, old_word) = package(twin);
    assert_eq!(size(&old_word), size(doc), "{twin}");
    assert_eq!(place(&old_word), place(doc), "{twin}");
    assert!(matches!(
        the_object(&again).kind,
        InlineKind::TextBox { .. }
    ));
    assert!(xml.contains(r#"descr="Kept""#), "{xml}");
    (xml, again)
}

/// Every edit of a box through both of its spellings, in Word's markup.
#[test]
fn a_text_box_and_its_twin_say_the_same() {
    let (_, doc) = package(&word_box(FLOATING_BOX, FLOATING_TWIN));
    let (_, doc) = saved_box(&resized(&doc, (150 * PT, 80 * PT)));
    let (_, doc) = saved_box(&moved(&doc, (-7 * PT, 33 * PT)));
    let (xml, doc) = saved_box(&wrap(&doc, floating(WrapKind::TopAndBottom)));
    assert!(xml.contains("<wp:wrapTopAndBottom/>") && xml.contains(r#"type="topAndBottom""#));
    let (_, doc) = saved_box(&wrap(&doc, BEHIND));
    let (xml, doc) = saved_box(&wrap(&doc, PictureWrap::InLine));
    assert!(xml.contains("<wp:inline ") && !xml.contains("position:absolute"));
    let (_, doc) = saved_box(&wrap(&doc, floating(WrapKind::Tight)));
    assert_eq!(size(&doc), (150 * PT, 80 * PT));

    let (_, doc) = package(&word_box(INLINE_BOX, INLINE_TWIN));
    let (xml, _) = saved_box(&wrap(&doc, floating(WrapKind::Square)));
    assert!(
        !xml.contains("anchorlock") && !xml.contains("-10001"),
        "{xml}"
    );
    let (xml, _) = saved_box(&resized(&doc, (150 * PT, 50 * PT)));
    assert!(
        xml.contains("anchorlock"),
        "in line, it is still locked there"
    );
}

/// Typing into a box that was moved writes both; typing alone leaves the
/// numbers of the twin, which Word rounded its own way.
#[test]
fn a_box_is_moved_and_typed_into() {
    let twin = FLOATING_TWIN.replace("margin-left:10pt", "margin-left:10.05pt");
    let (xml, doc) = package(&word_box(FLOATING_BOX, &twin));
    let typed = |doc: &DocumentTree| {
        doc.with_text_box_story_edit(&[(BlockPath::top(0), 0)], |s| {
            s.insert_text(
                engine::LogicalPos {
                    path: BlockPath::top(0),
                    offset: 0,
                },
                "new ",
            )
        })
        .expect("typed")
    };
    let (new, _) = saved(&typed(&doc));
    let both = xml.replace(
        "<w:t>old</w:t>",
        "<w:t xml:space=\"preserve\">new old</w:t>",
    );
    assert_eq!(new.matches("new old").count(), 2);
    assert_eq!(
        new.replace(" xml:space=\"preserve\"", ""),
        both.replace(" xml:space=\"preserve\"", ""),
        "no number moved"
    );
    let (new, _) = saved_box(&typed(&moved(&doc, (0, 0))));
    assert_eq!(new.matches("new old").count(), 2, "{new}");
}

/// Right after a file was read every drawing, text box and VML object of it
/// says what its bytes say: an edit beside one leaves the bytes alone.
#[test]
fn what_was_just_read_is_current() {
    use crate::test_fixtures as fx;
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .expect("fixtures")
        .map(|f| f.expect("a file").path())
        .filter(|p| p.extension().is_some_and(|e| e == "docx"))
        .map(|p| (p.display().to_string(), std::fs::read(&p).expect("reads")))
        .collect();
    files.push(("shapes".into(), fx::shapes_docx()));
    files.push(("pictures".into(), fx::framed_pictures_docx()));
    files.push(("charts".into(), fx::charts_docx()));
    let mut seen = 0;
    let mut stale = Vec::new();
    for (name, bytes) in files {
        let Ok(archive) = read_docx(&bytes) else {
            continue;
        };
        let doc = &archive.document;
        for story in doc.story_refs() {
            let blocks = doc.story_blocks(&story).expect("a story");
            engine::for_each_paragraph_nested(&blocks, &mut |_, p| {
                for io in &p.inline_objects {
                    let src = match &io.kind {
                        InlineKind::Image { .. } => io.source_xml.as_deref(),
                        InlineKind::TextBox { story, .. } => {
                            story.source_xml.as_deref().map(str::as_bytes)
                        }
                        _ => None,
                    };
                    let Some(src) = src else {
                        continue;
                    };
                    seen += 1;
                    if !super::drawing_patch::is_current(io, src) {
                        let xml = String::from_utf8_lossy(src);
                        stale.push(format!("{name} {story:?}: {:?}\n{xml:.900}", io.anchor));
                    }
                }
            });
        }
    }
    assert!(stale.is_empty(), "{}", stale.join("\n\n"));
    assert!(seen > 60, "{seen} objects");
}
