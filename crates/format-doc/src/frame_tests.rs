//! Frames and drop caps (issue #1161), over files built in memory. Every
//! document is saved as a `.docx` and read again too.

use engine::page_decor::drop_cap_from_bag;
use engine::{Block, DocumentTree, DropCapKind, GrabBag, Paragraph};

use crate::describe::assert_survives_a_save;
use crate::test_builder::{DocSpec, Para, StyleSheetSpec, StyleSpec, build, run, sprm};
use crate::{NotImported, read_doc};

/// The document as it is after a save.
#[track_caller]
fn saved(spec: &DocSpec) -> DocumentTree {
    let import = read_doc(&build(spec)).expect("the built document imports");
    assert_eq!(import.not_imported, Vec::<NotImported>::new());
    assert_survives_a_save(&import.document)
}

fn paragraphs(blocks: impl Iterator<Item = Block>) -> Vec<Paragraph> {
    let own = |b: Block| b.as_paragraph().cloned();
    blocks.filter_map(own).collect()
}

/// The frame a paragraph stands in, as the file spells it.
fn frame(p: &Paragraph) -> Option<String> {
    let bag = GrabBag::fragments_of(&p.direct_overrides.grab_bag);
    let mut texts = bag.iter().map(|f| String::from_utf8_lossy(f).into_owned());
    texts.find(|f| f.starts_with("<w:framePr"))
}

fn framed(text: &str, sprms: &[Vec<u8>]) -> Para {
    Para::new(vec![run(text, Vec::new())], sprms.concat())
}

/// What LibreOffice writes for a letter three lines high, and one in the
/// margin.
#[test]
fn a_drop_cap_stays_one() {
    let cap = |kind, lines| [sprm::frame_from(0, 2), sprm::drop_cap(kind, lines)];
    let spec = DocSpec::new(vec![
        framed(
            "D",
            &[&cap(1, 3)[..], &[sprm::frame_wrap(2, 0, 0)]].concat(),
        ),
        Para::plain("rop"),
        framed(
            "M",
            &[&cap(2, 31)[..], &[sprm::frame_wrap(2, 72, 0)]].concat(),
        ),
        Para::plain("argin"),
    ]);
    let d = saved(&spec);
    let ps = paragraphs(d.blocks.iter().cloned());
    let caps: Vec<_> = ps
        .iter()
        .map(|p| drop_cap_from_bag(&p.props.grab_bag))
        .map(|cap| cap.map(|c| (c.kind, c.lines, c.h_space_pt)))
        .collect();
    let (drop, margin) = (DropCapKind::Drop, DropCapKind::Margin);
    assert_eq!(
        caps,
        [Some((drop, 3, 0.0)), None, Some((margin, 10, 3.6)), None]
    );
    assert_eq!(
        frame(&ps[0]).as_deref(),
        Some(
            r#"<w:framePr w:dropCap="drop" w:lines="3" w:wrap="around" w:vAnchor="text" w:hAnchor="text"/>"#
        )
    );
}

/// The number Word puts into a footer, an address at a place of the page, a
/// frame that says nothing but how it is aligned.
#[test]
fn a_frame_keeps_its_place_and_its_size() {
    let number = [
        sprm::frame_from(1, 2),
        sprm::frame_at(-4, 1),
        sprm::frame_wrap(2, 0, 0),
    ];
    let address = [
        sprm::frame_from(2, 1),
        sprm::frame_at(7200, 2400),
        sprm::frame_size(3000, 1200),
        sprm::frame_wrap(1, 180, 90),
    ];
    let aligned = [sprm::frame_at(-16, -20), sprm::frame_size(0, 0x8000 | 400)];
    let mut spec = DocSpec::new(vec![
        framed("an address", &address),
        framed("aligned", &aligned),
        framed(
            "nothing",
            &[
                sprm::frame_from(3, 3),
                sprm::frame_at(0, 0),
                sprm::frame_size(0, 0),
            ],
        ),
    ]);
    spec.headers = vec![Vec::new(); 9];
    spec.headers.push(vec![framed("1", &number)]);
    let d = saved(&spec);
    let ps = paragraphs(d.blocks.iter().cloned());
    let found: Vec<_> = ps.iter().map(frame).collect();
    let expected = [
        Some(
            r#"<w:framePr w:w="3000" w:h="1200" w:vSpace="90" w:hSpace="180" w:wrap="notBeside" w:vAnchor="page" w:hAnchor="page" w:x="7200" w:y="2400" w:hRule="exact"/>"#,
        ),
        Some(
            r#"<w:framePr w:h="400" w:wrap="auto" w:vAnchor="margin" w:hAnchor="text" w:xAlign="outside" w:yAlign="outside" w:hRule="atLeast"/>"#,
        ),
        None,
    ];
    assert_eq!(found, expected.map(|f| f.map(str::to_owned)));
    let footer = d.footers.values().next().expect("a footer");
    let ps = paragraphs(footer.iter().cloned());
    assert_eq!(
        frame(&ps[0]).as_deref(),
        Some(
            r#"<w:framePr w:wrap="around" w:vAnchor="text" w:hAnchor="margin" w:xAlign="center" w:y="1"/>"#
        )
    );
}

/// The styles of the model know no frame: a paragraph says its style's, and
/// what it says itself wins.
#[test]
fn a_paragraph_stands_in_the_frame_of_its_style() {
    let place = [
        sprm::frame_from(2, 0),
        sprm::frame_at(-4, -12),
        sprm::frame_size(7920, 1980),
    ];
    let normal = StyleSpec::paragraph(0, "Normal", 0xFFF, Vec::new(), Vec::new());
    let address = StyleSpec::paragraph(36, "envelope address", 0, place.concat(), Vec::new());
    let mut spec = DocSpec::new(vec![
        Para::plain("of the style").styled(1),
        framed("its own", &[sprm::frame_at(500, 0)]).styled(1),
        Para::plain("text"),
    ]);
    spec.styles = Some(StyleSheetSpec::new(vec![Some(normal), Some(address)]));
    let ps = paragraphs(saved(&spec).blocks.iter().cloned());
    let rest = r#"w:hRule="exact"/>"#;
    let head =
        r#"<w:framePr w:w="7920" w:h="1980" w:wrap="auto" w:vAnchor="margin" w:hAnchor="page""#;
    assert_eq!(
        ps.iter().map(frame).collect::<Vec<_>>(),
        [
            Some(format!(
                r#"{head} w:xAlign="center" w:yAlign="bottom" {rest}"#
            )),
            Some(format!(r#"{head} w:x="500" {rest}"#)),
            None,
        ]
    );
}
