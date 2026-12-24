//! Issue #1237 - `Command::ReplacePicture`: what stays of a picture and what
//! goes when another file takes its place, in every story, and what of the
//! old file is in the package afterwards.

use super::picture_command_tests::{apply, every_place, send, text_doc, the_picture, undo_depth};
use super::*;
use bridge::{ErrorKind, ImageRect, PictureFraming};
use format_docx::test_fixtures::{self as fixtures, FRAMED_EXTENT, PictureRow};
use std::io::Read;

const IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const LINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";
const OLD: &str = "word/media/image1.png";

/// A picture twice as high as it is wide.
fn tall() -> BridgeImageBlob {
    BridgeImageBlob {
        bytes: format_pdf::test_images::png_rgba(10, 20, &[120; 800]),
        mime: "image/png".into(),
        width: 10,
        height: 20,
    }
}

fn replace(im: &ImageRect) -> Command {
    Command::ReplacePicture {
        path: im.path.clone(),
        at: im.at,
        image: tall(),
        story: im.story.clone(),
    }
}

fn pictures(e: &mut Engine) -> Vec<ImageRect> {
    match apply(e, Command::GetImageRects) {
        Event::ImageRects { images } => images,
        other => panic!("{other:?}"),
    }
}

fn open(bytes: Vec<u8>) -> Engine {
    let doc = format_docx::read_docx(&bytes).expect("read").document;
    tests::test_engine_with_doc(tests::with_config_look(doc))
}

fn save(e: &mut Engine) -> Vec<u8> {
    let format = bridge::DocFormat::Docx;
    match apply(e, Command::SaveDocument { format }) {
        Event::DocumentSaved { bytes, .. } => bytes,
        other => panic!("{other:?}"),
    }
}

/// The parts of a package, the XML ones as text.
struct Package(Vec<(String, Vec<u8>)>);

impl Package {
    fn of(bytes: Vec<u8>) -> Self {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
        let parts = (0..zip.len()).map(|i| {
            let mut part = zip.by_index(i).expect("a part");
            let mut bytes = Vec::new();
            part.read_to_end(&mut bytes).expect("its bytes");
            (part.name().to_string(), bytes)
        });
        Self(parts.collect())
    }

    fn text(&self, name: &str) -> String {
        let part = self.0.iter().find(|(n, _)| n == name);
        String::from_utf8(part.expect(name).1.clone()).expect("text")
    }

    fn pictures(&self) -> Vec<&str> {
        let names = self.0.iter().map(|(n, _)| n.as_str());
        names.filter(|n| n.starts_with("word/media/")).collect()
    }
}

#[test]
fn another_file_takes_the_place_in_every_story() {
    for (place, mut e) in every_place() {
        let was = the_picture(&mut e);
        let depth = undo_depth(&e);
        assert!(was.can_replace, "{place}");
        apply(&mut e, replace(&was));

        let now = the_picture(&mut e);
        let address = |im: &ImageRect| format!("{:?}", (&im.path, im.at, &im.story, &im.story_rid));
        assert_eq!(address(&now), address(&was), "{place}");
        assert_eq!(now.width_emu, was.width_emu, "{place}: its width stays");
        assert_eq!(
            now.height_emu,
            2 * was.width_emu,
            "{place}: its proportions"
        );
        let shown = |e: &Engine, im: &ImageRect| {
            let blob = e.undo.current().media.get(&im.media_key);
            blob.expect("the file").data.to_vec()
        };
        assert!(shown(&e, &now) == tall().bytes, "{place}");
        assert_eq!(undo_depth(&e), depth + 1, "{place}: one step");

        apply(&mut e, Command::Undo);
        let back = the_picture(&mut e);
        assert_eq!(back.media_key, was.media_key, "{place}");
        assert_eq!(back.height_emu, was.height_emu, "{place}");
        apply(&mut e, Command::Redo);
        assert_eq!(the_picture(&mut e).media_key, now.media_key, "{place}");
    }
}

/// A floating picture with all somebody can give it.
fn dressed(blip: &str) -> String {
    let (cx, cy) = FRAMED_EXTENT;
    format!(
        "<w:r><w:drawing><wp:anchor distT=\"0\" distB=\"0\" distL=\"114300\" distR=\"114300\" \
         simplePos=\"0\" relativeHeight=\"2\" behindDoc=\"0\" locked=\"0\" layoutInCell=\"1\" \
         allowOverlap=\"1\"><wp:simplePos x=\"0\" y=\"0\"/><wp:positionH relativeFrom=\"margin\">\
         <wp:align>right</wp:align></wp:positionH><wp:positionV relativeFrom=\"paragraph\">\
         <wp:posOffset>25400</wp:posOffset></wp:positionV><wp:extent cx=\"{cx}\" cy=\"{cy}\"/>\
         <wp:effectExtent l=\"0\" t=\"0\" r=\"0\" b=\"0\"/><wp:wrapSquare wrapText=\"bothSides\"/>\
         <wp:docPr id=\"7\" name=\"Picture 7\" title=\"Our flag\" descr=\"A flag\">\
         <a:hlinkClick r:id=\"rId8\"/></wp:docPr><wp:cNvGraphicFramePr/><a:graphic>\
         <a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/picture\"><pic:pic>\
         <pic:nvPicPr><pic:cNvPr id=\"7\" name=\"flag.png\"/><pic:cNvPicPr/></pic:nvPicPr>\
         <pic:blipFill>{blip}<a:srcRect l=\"25000\"/><a:stretch><a:fillRect/></a:stretch>\
         </pic:blipFill><pic:spPr><a:xfrm rot=\"10800000\"><a:off x=\"0\" y=\"0\"/>\
         <a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>\
         <a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"C00000\"/></a:solidFill></a:ln></pic:spPr>\
         </pic:pic></a:graphicData></a:graphic></wp:anchor></w:drawing></w:r>"
    )
}

/// `body` of them in the body, `head` in the header, whose own list of files
/// names the picture only then: a file that a part names stays.
fn dressed_package(body: usize, head: usize) -> Vec<u8> {
    let blip = "<a:blip r:embed=\"rId5\" cstate=\"print\"><a:extLst><a:ext uri=\"{28A0092B-C50C-407E-A947-70E740481C1C}\"/></a:extLst></a:blip>";
    let line =
        |n: usize| format!("<w:p>{}<w:r><w:t>beside</w:t></w:r></w:p>", dressed(blip)).repeat(n);
    let rows: [PictureRow<'_>; 2] = [
        ("rId5", IMAGE, "media/image1.png", false),
        ("rId8", LINK, "https://pictures.example/flag", true),
    ];
    let of_header = if head > 0 { &rows[..] } else { &[] };
    let header = format!("{}<w:p/>", line(head));
    fixtures::pictures_package(&line(body), &header, &rows, of_header)
}

#[test]
fn what_somebody_gave_it_stays_and_what_the_old_file_had_goes() {
    let mut e = open(dressed_package(1, 0));
    let was = the_picture(&mut e);
    assert_eq!(was.framing.crop_left, 25_000);
    apply(&mut e, replace(&was));
    let now = the_picture(&mut e);
    let turned = PictureFraming {
        rotation: 180 * 60_000,
        ..Default::default()
    };
    assert_eq!(now.framing, turned, "whole, and turned as it was");
    assert_eq!(
        (now.floating, now.aligned_h, &now.wrap),
        (true, true, &was.wrap)
    );

    let saved = save(&mut e);
    let package = Package::of(saved.clone());
    let xml = package.text("word/document.xml");
    for kept in [
        "<wp:align>right</wp:align>",
        "<wp:posOffset>25400</wp:posOffset>",
        "<wp:wrapSquare wrapText=\"bothSides\"/>",
        "title=\"Our flag\"",
        "<a:hlinkClick r:id=\"rId8\"/>",
        "rot=\"10800000\"",
        "<a:ln w=\"25400\"><a:solidFill><a:srgbClr val=\"C00000\"/></a:solidFill></a:ln>",
        "<wp:extent cx=\"1828800\" cy=\"3657600\"/>",
        "<a:ext cx=\"1828800\" cy=\"3657600\"/>",
    ] {
        assert!(xml.contains(kept), "{kept} is gone: {xml}");
    }
    for gone in ["descr=", "l=\"25000\"", "cstate", "<a:ext uri=", "rId5"] {
        assert!(!xml.contains(gone), "{gone} is still there: {xml}");
    }
    assert!(
        !package
            .text("word/_rels/document.xml.rels")
            .contains("rId5")
    );
    let [new] = package.pictures()[..] else {
        panic!("{:?}", package.pictures());
    };
    assert_ne!(new, OLD, "nobody shows the old file");

    let again = the_picture(&mut open(saved));
    assert_eq!((again.width_emu, again.height_emu), (1_828_800, 3_657_600));
    assert_eq!(again.framing, turned);
}

/// The old file is the package's as long as a picture shows it, in whatever
/// part that one stands.
#[test]
fn the_old_file_goes_with_the_last_picture_that_shows_it() {
    let mut e = open(dressed_package(2, 1));
    let shows_old = |e: &mut Engine| Package::of(save(e)).pictures().contains(&OLD);
    let first = pictures(&mut e)[0].clone();
    apply(&mut e, replace(&first));
    assert!(shows_old(&mut e), "the second one does");
    let second = pictures(&mut e)[1].clone();
    apply(&mut e, replace(&second));
    assert!(shows_old(&mut e), "the header does");

    apply(
        &mut e,
        Command::EnterHeaderFooter {
            page: 0,
            area: bridge::HeaderFooterArea::Header,
            slot: None,
        },
    );
    let logo = pictures(&mut e)
        .into_iter()
        .find(|im| im.story_area.is_some())
        .expect("the one in the header");
    apply(&mut e, replace(&logo));
    let package = Package::of(save(&mut e));
    assert!(
        !package.pictures().contains(&OLD),
        "{:?}",
        package.pictures()
    );
    assert!(!package.text("word/_rels/header1.xml.rels").contains("rId5"));
    assert!(
        package
            .text("word/header1.xml")
            .contains("title=\"Our flag\"")
    );

    apply(&mut e, Command::Undo);
    assert!(shows_old(&mut e), "it is back");
}

/// Issue #225 - the frame of a picture that is only linked gets a file, and
/// the address leaves the document.
#[test]
fn a_linked_picture_gets_a_file() {
    let address = "file:///C:\\Users\\writer\\flag.png";
    let body = format!("<w:p>{}</w:p>", dressed("<a:blip r:link=\"rId5\"/>"));
    let rows: [PictureRow<'_>; 2] = [
        ("rId5", IMAGE, address, true),
        ("rId8", LINK, "https://pictures.example/flag", true),
    ];
    let mut e = open(fixtures::pictures_package(&body, "<w:p/>", &rows, &[]));
    let was = the_picture(&mut e);
    assert_eq!((was.media_key.as_str(), was.can_replace), ("", true));
    apply(&mut e, replace(&was));
    let now = the_picture(&mut e);
    assert_ne!(now.media_key, "");
    assert_eq!((now.width_emu, now.height_emu), (1_828_800, 3_657_600));

    let package = Package::of(save(&mut e));
    let xml = package.text("word/document.xml");
    assert!(
        !xml.contains("r:link") && xml.contains("title=\"Our flag\""),
        "{xml}"
    );
    let rels = package.text("word/_rels/document.xml.rels");
    assert!(!rels.contains("writer") && rels.contains("rId8"), "{rels}");
}

#[test]
fn review_mode_records_nothing_and_other_objects_refuse() {
    let mut e = open(dressed_package(1, 0));
    apply(&mut e, Command::ToggleTrackChanges { enabled: true });
    let was = the_picture(&mut e);
    apply(&mut e, replace(&was));
    assert!(e.undo.current().revision_entries().is_empty());

    let mut e = tests::test_engine_with_doc(text_doc());
    apply(&mut e, Command::InsertHorizontalLine);
    let line = pictures(&mut e)[0].clone();
    assert!(!line.can_replace);
    let depth = undo_depth(&e);
    let mut nowhere = line.clone();
    nowhere.at += 1;
    for im in [line, nowhere] {
        let evt = send(&mut e, replace(&im));
        let kind = ErrorKind::NoSuchTarget;
        assert!(
            matches!(&evt, Event::Error { kind: Some(k), .. } if *k == kind),
            "{evt:?}"
        );
    }
    assert_eq!(undo_depth(&e), depth);
}

/// Issue #1237 — a picture whose markup names its file by the part's name
/// (`r:embed="/word/media/image1.png"`), with a border, leaves no old file
/// and no unused relationship behind when another file takes its place.
#[test]
fn pasted_picture_with_border_leaves_no_old_file() {
    let blip = "<a:blip r:embed=\"/word/media/image1.png\"/>";
    let body = format!("<w:p>{}</w:p>", dressed(blip));
    let rows: [PictureRow<'_>; 2] = [
        ("rId5", IMAGE, "media/image1.png", false),
        ("rId8", LINK, "https://pictures.example/flag", true),
    ];
    let mut e = open(fixtures::pictures_package(&body, "<w:p/>", &rows, &[]));
    let was = the_picture(&mut e);
    apply(&mut e, replace(&was));

    let package = Package::of(save(&mut e));
    assert_eq!(package.pictures().len(), 1, "{:?}", package.pictures());
    assert!(!package.pictures().contains(&OLD), "{:?}", package.pictures());
    let rels = package.text("word/_rels/document.xml.rels");
    assert_eq!(rels.matches(IMAGE).count(), 1, "{rels}");
    assert!(!rels.contains("media/image1.png"), "{rels}");
    let xml = package.text("word/document.xml");
    assert!(!xml.contains("/word/media/image1.png"), "{xml}");
}
