//! Issues #289 / #290 — what stands around a table, between its rows, between
//! its cells and in their start tags is still there after an edit, in the body
//! and in a header.

use super::kept_markup_tests::{added, type_at};
use super::own_formatting_tests::{apply, open, part, save};
use super::part_root_tests::{enter, package, section};
use super::*;
use bridge::HeaderFooterArea as Area;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";

/// The story the table stands in.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Body,
    Header,
}

impl Place {
    /// A document with `story` in this place.
    fn docx(self, story: &str) -> Vec<u8> {
        let plain = "<w:p><w:r><w:t>plain</w:t></w:r></w:p>";
        let (body, header) = match self {
            Place::Body => (story, plain),
            Place::Header => (plain, story),
        };
        let root = |tag: &str, inner: &str| {
            format!("<w:{tag} xmlns:w=\"{W}\" xmlns:r=\"{R}\">{inner}</w:{tag}>")
        };
        let body = format!("{body}{}", section(""));
        package(&body, &root("hdr", header), &root("ftr", plain))
    }

    fn enter(self, e: &mut Engine) {
        if self == Place::Header {
            enter(e, 0, Area::Header);
        }
    }

    /// The markup of the story in the saved file.
    fn story(self, saved: &[u8]) -> String {
        let (name, start, end) = match self {
            Place::Body => ("word/document.xml", "<w:body>", "<w:sectPr>"),
            Place::Header => (
                "word/header1.xml",
                &*format!("xmlns:r=\"{R}\">"),
                "</w:hdr>",
            ),
        };
        let xml = part(saved, name);
        let from = xml.find(start).expect("a start") + start.len();
        let to = xml.rfind(end).expect("an end");
        xml[from..to].to_string()
    }
}

/// `offset` in block `block` of the story, or in the first paragraph of the
/// cell `cell` of that block.
fn at(block: u32, cell: Option<(u32, u32)>, offset: u32) -> BridgeLogicalPos {
    let mut steps = vec![BridgePathStep::Block { idx: block }];
    if let Some((row, col)) = cell {
        steps.push(BridgePathStep::Cell { row, col });
        steps.push(BridgePathStep::Block { idx: 0 });
    }
    BridgeLogicalPos {
        path: BridgeBlockPath { steps },
        offset,
    }
}

/// Type at each of `places`: the save is the source and what was typed, and
/// opens as what it was saved from.
fn typing_keeps(what: &str, story: &str, places: &[BridgeLogicalPos]) {
    for place in [Place::Body, Place::Header] {
        let file = place.docx(story);
        let mut e = open(file.clone());
        assert_eq!(
            place.story(&save(&mut e)),
            story,
            "{what}, {place:?}: unedited"
        );
        for pos in places {
            let mut e = open(file.clone());
            place.enter(&mut e);
            type_at(&mut e, pos.clone(), "X");
            let saved = save(&mut e);
            let out = place.story(&saved);
            let more = added(story, &out)
                .unwrap_or_else(|| panic!("{what}, {place:?}, {pos:?}:\n{story}\n{out}"));
            assert!(more.contains('X'), "{what}, {place:?}, {pos:?}: {more}");
            let again = place.story(&save(&mut open(saved)));
            assert_eq!(again, out, "{what}, {place:?}: saved again");
        }
    }
}

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

fn cell(content: &str) -> String {
    format!("<w:tc><w:tcPr><w:tcW w:w=\"3000\" w:type=\"dxa\"/></w:tcPr>{content}</w:tc>")
}

fn row(text: &str) -> String {
    format!("<w:tr>{}{}</w:tr>", cell(&p(text)), cell(&p("side")))
}

fn table(rows: &str) -> String {
    format!(
        "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid>\
         <w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/></w:tblGrid>{rows}</w:tbl>"
    )
}

/// What may stand around a table.
#[test]
fn a_wrapper_around_a_table_outlives_an_edit_of_its_story() {
    let control = (
        "<w:sdt><w:sdtPr><w:alias w:val=\"Address\"/><w:id w:val=\"77\"/></w:sdtPr>\
         <w:sdtContent>",
        "</w:sdtContent></w:sdt>",
    );
    let custom = (
        "<w:customXml w:uri=\"urn:x\" w:element=\"box\"><w:customXmlPr>\
         <w:attr w:name=\"a\" w:val=\"b\"/></w:customXmlPr>",
        "</w:customXml>",
    );
    let (one, end) = (p("alpha"), p("omega"));
    let table = table(&(row("one") + &row("two")));
    let places = [at(0, None, 2), at(1, Some((1, 0)), 1), at(2, None, 5)];
    for (what, (open, close)) in [("a control", control), ("custom XML", custom)] {
        typing_keeps(what, &format!("{one}{open}{table}{close}{end}"), &places);
    }
    let ((a, b), (c, d)) = (control, custom);
    let both = format!("{one}{a}{c}{table}{d}{b}{end}");
    typing_keeps("a control around custom XML", &both, &places);
}

/// Elements the editor does not know, or knows only in a paragraph.
const FOREIGN: [&str; 8] = [
    "<!-- a note -->",
    "<?acme x?>",
    "<acme:empty xmlns:acme=\"urn:acme\" a=\"1\"/>",
    "<acme:note xmlns:acme=\"urn:acme\">said <acme:b>twice</acme:b></acme:note>",
    "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
     <mc:Choice xmlns:acme=\"urn:acme\" Requires=\"acme\"><acme:x/></mc:Choice><mc:Fallback/>\
     </mc:AlternateContent>",
    "<w:bookmarkStart w:id=\"4\" w:name=\"Here\"></w:bookmarkStart>",
    "<w:ins w:id=\"90\" w:author=\"Rana\" w:date=\"2026-12-24T09:00:00Z\"/>",
    "<m:oMath xmlns:m=\"http://schemas.openxmlformats.org/officeDocument/2006/math\"><m:r>\
     <m:t>x</m:t></m:r></m:oMath>",
];

#[test]
fn elements_between_rows_and_cells_stay_where_they_are() {
    let places = [at(0, Some((0, 0)), 1), at(0, Some((1, 1)), 2)];
    for x in FOREIGN {
        let (one, two) = (row("one"), row("two"));
        let (a, b) = (cell(&p("one")), cell(&p("side")));
        for (what, rows) in [
            ("in front of the rows", format!("{x}{one}{two}")),
            ("between two rows", format!("{one}\n  {x}\n  {two}")),
            ("behind the rows", format!("{one}{two}{x}\n")),
            ("between two cells", format!("<w:tr>{a}{x}{b}</w:tr>{two}")),
            ("behind the cells", format!("<w:tr>{a}{b} {x}</w:tr>{two}")),
            (
                "in a cell",
                format!(
                    "<w:tr>{}{b}</w:tr>{two}",
                    cell(&format!("{}{x}{}{x}", p("one"), p("more")))
                ),
            ),
        ] {
            let what = format!("{x}, {what}");
            typing_keeps(&what, &(table(&rows) + &p("omega")), &places);
        }
    }
}

/// The same between two paragraphs.
#[test]
fn elements_between_paragraphs_stay_where_they_are() {
    let (one, two) = (p("alpha"), p("omega"));
    let around = |inner: &str| {
        format!("<acme:g xmlns:acme=\"urn:acme\">\n<acme:h a='1'>{inner} </acme:h>\n</acme:g>")
    };
    let empty_run = "<w:r w:rsidR=\"00AA11BB\"><w:rPr><w:b/></w:rPr></w:r>";
    for x in FOREIGN.into_iter().chain([empty_run]) {
        for (what, story) in [
            ("in front of them", format!("{x}{one}{two}")),
            ("between them", format!("{one}\n  {x}\n  {two}")),
            ("behind them", format!("{one}{two}{x}")),
            (
                "in an element around one",
                format!("{one}{}", around(&format!("{x}{two}{x}"))),
            ),
        ] {
            typing_keeps(
                &format!("{x}, {what}"),
                &story,
                &[at(0, None, 2), at(1, None, 0)],
            );
        }
    }
}

/// An element nobody knows around rows, cells or a cell's text: they are
/// read, and it stays around them.
#[test]
fn an_unknown_element_around_rows_or_cells_stays_around_them() {
    let (start, end) = (
        "<acme:g xmlns:acme=\"urn:acme\">\n<acme:h a='1'>",
        "</acme:h></acme:g>",
    );
    let places = [at(0, Some((0, 0)), 1), at(0, Some((1, 1)), 2)];
    let (one, two) = (row("one"), row("two"));
    let (a, b) = (cell(&p("one")), cell(&p("side")));
    let inside = cell(&format!("{start}{}{end}", p("one")));
    for (what, rows) in [
        ("rows", format!("{start}{one}{two}{end}")),
        ("a cell", format!("<w:tr>{start}{a}{end}{b}</w:tr>{two}")),
        ("text", format!("<w:tr>{inside}{b}</w:tr>{two}")),
    ] {
        typing_keeps(what, &(table(&rows) + &p("omega")), &places);
    }
    /* What it holds may go, and rows may come; the element stays whole. */
    for place in [Place::Body, Place::Header] {
        let story = table(&format!("{one}{start}{two}{end}")) + &p("omega");
        let mut e = open(place.docx(&story));
        place.enter(&mut e);
        type_at(&mut e, at(0, Some((1, 0)), 1), "X");
        let row = Command::InsertRow {
            table_path: BridgeBlockPath::top(0),
            row: 1,
            side: bridge::InsertSide::After,
        };
        apply(&mut e, row);
        let out = place.story(&save(&mut e));
        assert_eq!(out.matches("<acme:g ").count(), 1, "{out}");
        assert_eq!(out.matches("</acme:g>").count(), 1, "{out}");
        assert_eq!(out.matches("<w:tr>").count(), 3, "{out}");
    }
}

/// White space and quotes in start tags (issue #290), at every level.
#[test]
fn start_tags_keep_their_spelling() {
    let words = "<w:p w:rsidR='00AA11BB' ><w:r  w:rsidRPr = \"00CC22DD\"\n><w:t  xml:space='preserve' >\
                 one</w:t>\n<w:tab />\n<w:t >two </w:t></w:r><w:hyperlink  w:anchor = 'x' w:history='1' ><w:r >\
                 <w:t >link</w:t></w:r></w:hyperlink></w:p >";
    let words = &words.replace("</w:p >", "</w:p>");
    let odd = |content: &str| {
        format!(
            "<w:tbl ><w:tblPr/><w:tblGrid><w:gridCol w:w=\"3000\"/><w:gridCol w:w=\"3000\"/>\
             </w:tblGrid><w:tr  w:rsidR = '00AA11BB' w:rsidTr=\"00AA11BB\"\t><w:tc >{content}</w:tc>\
             <w:tc\n>{}</w:tc></w:tr></w:tbl>",
            p("side")
        )
    };
    let places = [
        at(0, Some((0, 0)), 0),
        at(0, Some((0, 0)), 3),
        at(0, Some((0, 0)), 8),
        at(0, Some((0, 0)), 10),
        at(0, Some((0, 0)), 12),
        at(0, Some((0, 1)), 1),
    ];
    typing_keeps("a table", &(odd(words) + &p("omega")), &places);
    let places = [
        at(0, None, 0),
        at(0, None, 3),
        at(0, None, 10),
        at(0, None, 12),
    ];
    typing_keeps("a paragraph", &format!("{words}{}", p("omega")), &places);
}
