//! The sprms of tracked changes ([MS-DOC] 2.6), for [`super::DocSpec`]: an
//! author is an index into [`super::DocSpec::reviewers`], a time a `DTTM`
//! ([`super::stories::dttm`]).

use super::sprm::{self, prl};
use super::stories::dttm;
use super::{DocSpec, Para, Tc, run, styled_sample};

/// The authors of [`reviewed_sample`]; the first one is nobody known.
pub const SAMPLE_REVIEWERS: [&str; 3] = ["Unknown", "First", "Zweiter"];

/// A reviewed document (issue #1081) in the styles of [`styled_sample`]: one
/// author's text deleted and another's in its place, a paragraph inserted, one
/// deleted, one made a heading, text made bold, a table with a row inserted, a
/// row deleted and other formatting, a changed header, a page turned on its
/// side.
pub fn reviewed_sample() -> DocSpec {
    let cat = |v: &[Vec<u8>]| v.concat();
    let day = |n| dttm(2003, 12, n, 6, 18);
    let (gone, new) = (deleted(1, day(3)), inserted(2, day(4)));
    let changed = |text: &str| {
        let runs = vec![
            run(text, Vec::new()),
            run("May", gone.clone()),
            run("June", new.clone()),
        ];
        Para::new(runs, Vec::new())
    };
    let whole = |text: &str, chpx: &Vec<u8>| Para {
        mark_chpx: chpx.clone(),
        ..Para::new(vec![run(text, chpx.clone())], Vec::new())
    };
    let row = |text: &str, chpx: &Vec<u8>| {
        let cell = Para {
            mark_chpx: chpx.clone(),
            runs: vec![run(text, chpx.clone())],
            ..Para::cell("", Vec::new())
        };
        let tap = cat(&[
            sprm::def_table(&[0, 4000], &[Tc::default()]),
            row_wall(true),
            sprm::def_table(&[0, 2000], &[Tc::default()]),
            row_changed(1, day(3)),
        ]);
        let end = Para {
            mark_chpx: chpx.clone(),
            ..Para::row_end(tap)
        };
        [cell, end]
    };
    let bold = cat(&[
        sprm::italic(true),
        text_wall(true),
        sprm::bold(true),
        text_changed(1, day(3)),
    ]);
    let heading = cat(&[
        sprm::space_after(480),
        sprm::jc(1),
        paragraph_wall(true),
        sprm::paragraph_style(1),
        paragraph_changed(2, day(4)),
    ]);
    let mut paragraphs = vec![
        changed("It ends in "),
        whole("inserted", &new),
        whole("deleted", &gone),
        Para::new(vec![run("Chapter", Vec::new())], heading),
        Para::new(vec![run("bold now", bold)], Vec::new()),
    ];
    for (text, chpx) in [("stays", &Vec::new()), ("goes", &gone), ("comes", &new)] {
        paragraphs.extend(row(text, chpx));
    }
    paragraphs.push(Para::plain("end"));
    let mut spec = DocSpec {
        reviewers: SAMPLE_REVIEWERS.map(String::from).to_vec(),
        paragraphs,
        headers: vec![Vec::new(); 12],
        ..styled_sample()
    };
    spec.headers[7] = vec![changed("Header of ")];
    let page = cat(&[
        sprm::page_size(12240, 15840),
        section_wall(true),
        sprm::page_size(15840, 12240),
        section_changed(1, day(3)),
    ]);
    spec.sections = vec![(spec.ccp_text(), page)];
    spec
}

/// The mark of a change: whether, who, when. The sprms of an insertion and of
/// a deletion differ.
fn mark([on, who, at]: [u16; 3], author: u16, when: u32) -> Vec<u8> {
    let mut v = prl(on, &[1]);
    v.extend(prl(who, &author.to_le_bytes()));
    v.extend(prl(at, &when.to_le_bytes()));
    v
}

/// `sprmCFRMarkIns`, `sprmCIbstRMark`, `sprmCDttmRMark`: inserted text, or on
/// a mark an inserted paragraph or table row.
pub fn inserted(author: u16, when: u32) -> Vec<u8> {
    mark([0x0801, 0x4804, 0x6805], author, when)
}

/// `sprmCFRMarkDel`, `sprmCIbstRMarkDel`, `sprmCDttmRMarkDel`: deleted text.
pub fn deleted(author: u16, when: u32) -> Vec<u8> {
    mark([0x0800, 0x4863, 0x6864], author, when)
}

/// A `PropRMarkOperand` (2.9.218) of the sprm `op`.
fn property_mark(op: u16, author: u16, when: u32) -> Vec<u8> {
    let mut v = vec![7, 1];
    v.extend(author.to_le_bytes());
    v.extend(when.to_le_bytes());
    prl(op, &v)
}

/// `sprmCPropRMark`: who changed the formatting of text.
pub fn text_changed(author: u16, when: u32) -> Vec<u8> {
    property_mark(0xCA89, author, when)
}

/// `sprmPPropRMark`: who changed that of a paragraph.
pub fn paragraph_changed(author: u16, when: u32) -> Vec<u8> {
    property_mark(0xC66F, author, when)
}

/// `sprmSPropRMark`: who changed a section.
pub fn section_changed(author: u16, when: u32) -> Vec<u8> {
    property_mark(0xD243, author, when)
}

/// `sprmTPropRMark`: who changed the formatting of a table row.
pub fn row_changed(author: u16, when: u32) -> Vec<u8> {
    property_mark(0xD667, author, when)
}

/// `sprmPWall`: what stands in front of it is how the paragraph was.
pub fn paragraph_wall(on: bool) -> Vec<u8> {
    prl(0x2664, &[u8::from(on)])
}

/// `sprmCWall`: the same of text.
pub fn text_wall(on: bool) -> Vec<u8> {
    prl(0x2A83, &[u8::from(on)])
}

/// `sprmSWall`: the same of a section.
pub fn section_wall(on: bool) -> Vec<u8> {
    prl(0x3239, &[u8::from(on)])
}

/// `sprmTWall`: the same of a table row.
pub fn row_wall(on: bool) -> Vec<u8> {
    prl(0x3668, &[u8::from(on)])
}

/// `sprmPIstdPermute`: `styles` in the place of `first` and those after it.
pub fn permute_paragraph_styles(first: u16, styles: &[u16]) -> Vec<u8> {
    prl(0xC601, &permutation(first, styles))
}

/// `sprmCIstdPermute`.
pub fn permute_character_styles(first: u16, styles: &[u16]) -> Vec<u8> {
    prl(0xCA31, &permutation(first, styles))
}

/// An `SPPOperand` (2.9.257).
fn permutation(first: u16, styles: &[u16]) -> Vec<u8> {
    let last = first + styles.len() as u16 - 1;
    let mut v = vec![0];
    for n in [first, last].iter().chain(styles) {
        v.extend(n.to_le_bytes());
    }
    v.insert(0, v.len() as u8);
    v
}
