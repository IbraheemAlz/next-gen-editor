//! Issue #1301 — the rules by which the styles of a copied text get a place in
//! another document. What stands for the file format hands the definitions over
//! as they are; the real one is tested where it is written
//! (`format-docx/src/clipboard/styles_tests.rs`).

use super::*;
use crate::html::{HtmlAdoption, from_html_blocks_into, to_clipboard_html_with};
use crate::html_object::{ObjectReader, PastedObject};
use crate::numbering::{ListSynthesisKind, LvlDef, NumFmt};
use crate::{
    Alignment, BlockPath, Field, FieldSource, ImageBlob, InlineObject, LogicalPos, NoteKind,
    Paragraph, SpanStyle, StyleRun, Table, TableCell, TableRow, TableStylePart, Vector,
};
use std::cell::Cell;

/// The definitions, handed over in memory: what is written names them.
#[derive(Default)]
struct Hands<'a> {
    from: Option<&'a DocumentTree>,
    read: Cell<usize>,
}

impl ObjectWriter for Hands<'_> {
    fn object(&self, _: &InlineObject) -> Option<Vec<u8>> {
        None
    }

    fn form(&self, _: &Field) -> Option<Vec<u8>> {
        None
    }

    fn styles(&self, ids: &BTreeSet<&str>) -> Option<Vec<u8>> {
        let ids: Vec<&str> = ids.iter().copied().collect();
        Some(ids.join("\n").into_bytes())
    }

    fn in_notes(&self, _: NoteKind) -> Box<dyn ObjectWriter + '_> {
        Box::new(Hands::default())
    }
}

impl ObjectReader for Hands<'_> {
    fn object(&self, _: &[u8], _: &dyn Fn(&str) -> bool) -> Option<PastedObject> {
        None
    }

    fn picture(&self, _: &[u8], _: &str, _: &ImageBlob) -> Option<InlineObject> {
        None
    }

    fn form(&self, _: &[u8]) -> Option<FieldSource> {
        None
    }

    fn styles(&self, bytes: &[u8]) -> Option<DocumentTree> {
        self.read.set(self.read.get() + 1);
        let from = self.from?;
        let ids: HashSet<&str> = std::str::from_utf8(bytes).ok()?.lines().collect();
        let mut out = DocumentTree::from_text("");
        out.numbering = from.numbering.clone();
        for style in from.styles.values() {
            if style.is_default || ids.contains(style.id.as_str()) {
                out.styles.insert(style.id.clone(), style.clone());
            }
        }
        for style in from.char_styles.values() {
            if style.is_default || ids.contains(style.id.as_str()) {
                out.char_styles.insert(style.id.clone(), style.clone());
            }
        }
        for style in from.table_styles.values() {
            if style.is_default || ids.contains(style.id.as_str()) {
                out.table_styles.insert(style.id.clone(), style.clone());
            }
        }
        Some(out)
    }
}

fn size(points: f32) -> SpanStyle {
    SpanStyle {
        font_size: Some(points),
        ..SpanStyle::default()
    }
}

fn style(id: &str, name: &str, points: f32) -> ParagraphStyle {
    ParagraphStyle {
        id: id.into(),
        name: name.into(),
        based_on: Some("Normal".into()),
        run: size(points),
        ..ParagraphStyle::default()
    }
}

fn define(doc: &mut DocumentTree, style: ParagraphStyle) {
    doc.styles.insert(style.id.clone(), style);
}

fn line(style: &str, text: &str) -> Block {
    Block::Paragraph(Paragraph {
        style_id: Some(style.into()),
        text: text.into(),
        ..Paragraph::default()
    })
}

/// A new document with `lines`, a style and a text each.
fn from_lines(lines: &[(&str, &str)]) -> DocumentTree {
    let mut doc = DocumentTree::new_document();
    doc.blocks = lines
        .iter()
        .map(|(style, text)| line(style, text))
        .collect();
    doc
}

/// What an opened file is, but for its parts.
fn from_a_file(mut doc: DocumentTree) -> DocumentTree {
    doc.source_package = Some(Arc::default());
    doc
}

fn copied(from: &DocumentTree) -> String {
    let blocks: Vec<Block> = from.blocks.iter().cloned().collect();
    let hands = Hands::default();
    to_clipboard_html_with(&blocks, from, &hands, &[], &|| from.note_markers()).html
}

/// `html`, a copy of `from`, pasted into `into`: the paragraphs, and the
/// document with what came along.
fn pasted(html: &str, from: &DocumentTree, into: &DocumentTree) -> (Vec<Block>, DocumentTree) {
    let hands = Hands {
        from: Some(from),
        ..Hands::default()
    };
    let mut target = HtmlTarget::new(into).with_object_reader(&hands);
    let blocks = from_html_blocks_into(html, &mut target);
    let HtmlAdoption {
        numbering, styled, ..
    } = target.finish();
    assert!(hands.read.get() <= 1, "read once");
    let mut doc = styled.unwrap_or_else(|| into.clone());
    if let Some(numbering) = numbering {
        doc.numbering = numbering;
    }
    (blocks, doc)
}

fn through(from: &DocumentTree, into: &DocumentTree) -> (Vec<Block>, DocumentTree) {
    pasted(&copied(from), from, into)
}

/// The names of the styles the pasted paragraphs are in.
fn names(blocks: &[Block], doc: &DocumentTree) -> Vec<String> {
    let of = |block: &Block| {
        let p = block.as_paragraph()?;
        let id = p.style_id.as_deref()?;
        Some(doc.styles.get(id)?.name.clone())
    };
    let said = blocks.iter().map(|b| of(b).unwrap_or_default());
    said.collect()
}

fn named<'a>(doc: &'a DocumentTree, name: &str) -> Vec<&'a ParagraphStyle> {
    doc.styles.values().filter(|s| s.name == name).collect()
}

#[test]
fn a_style_of_ones_own_comes_along_with_its_text() {
    let mut from = from_lines(&[("OfferHeading", "Our offer")]);
    define(&mut from, style("OfferHeading", "Offer heading", 20.0));
    let into = DocumentTree::new_document();
    let (blocks, doc) = through(&from, &into);
    assert_eq!(names(&blocks, &doc), ["Offer heading"]);
    let here = &doc.styles["OfferHeading"];
    assert_eq!(here.run.font_size, Some(20.0));
    assert_eq!(here.based_on.as_deref(), Some("Normal"));
    assert!(doc.styles_dirty, "it is saved");
    /* The text itself says nothing: it follows its style. */
    let p = blocks[0].as_paragraph().expect("a paragraph");
    let own = p.spans.iter().filter_map(|run| run.style.font_size);
    assert_eq!(own.count(), 0);
    /* The target's own Normal is untouched. */
    assert_eq!(doc.styles["Normal"], into.styles["Normal"]);
}

#[test]
fn the_name_decides_and_the_targets_style_wins() {
    let mut from = from_lines(&[("OfferHeading", "Our offer")]);
    define(&mut from, style("OfferHeading", "Offer heading", 20.0));
    let mut into = DocumentTree::new_document();
    define(&mut into, style("Style7", "offer HEADING", 9.0));
    let (blocks, doc) = through(&from, &into);
    let p = blocks[0].as_paragraph().expect("a paragraph");
    assert_eq!(p.style_id.as_deref(), Some("Style7"));
    assert_eq!(doc.styles.len(), into.styles.len(), "no second style");
    assert_eq!(doc.styles["Style7"], into.styles["Style7"]);
}

#[test]
fn two_styles_of_one_id_stay_two() {
    let mut from = from_lines(&[("Style1", "Our offer")]);
    define(&mut from, style("Style1", "Offer heading", 20.0));
    let mut into = from_lines(&[("Style1", "Minutes")]);
    define(&mut into, style("Style1", "Minutes heading", 9.0));
    let (blocks, doc) = through(&from, &into);
    assert_eq!(names(&blocks, &doc), ["Offer heading"]);
    assert_eq!(doc.styles["Style1"], into.styles["Style1"]);
    let came = named(&doc, "Offer heading");
    assert_eq!(came.len(), 1);
    assert_eq!(came[0].run.font_size, Some(20.0));
    assert_ne!(came[0].id, "Style1");
}

/// The parent, the parent's parent and the next style, whatever they are
/// called here; a circle of them ends.
#[test]
fn what_a_style_leans_on_comes_along() {
    let mut from = from_lines(&[("C", "x")]);
    let leaning = |id: &str, name: &str, on: &str, next: &str| ParagraphStyle {
        based_on: Some(on.into()),
        next: Some(next.into()),
        ..style(id, name, 12.0)
    };
    define(&mut from, leaning("A", "Root", "Normal", "A"));
    define(&mut from, leaning("B", "Middle", "A", "C"));
    define(&mut from, leaning("C", "Leaf", "B", "D"));
    define(&mut from, leaning("D", "Behind", "D", "A"));
    define(&mut from, style("E", "Not asked for", 12.0));
    let mut into = DocumentTree::new_document();
    /* One of them is here already, under another id. */
    define(&mut into, style("Own", "root", 7.0));
    let (_, doc) = through(&from, &into);
    let of = |name: &str| named(&doc, name)[0].clone();
    assert_eq!(of("Middle").based_on.as_deref(), Some("Own"));
    assert_eq!(of("Middle").next, Some(of("Leaf").id));
    assert_eq!(of("Leaf").based_on, Some(of("Middle").id));
    assert_eq!(of("Leaf").next, Some(of("Behind").id));
    assert_eq!(of("Behind").next.as_deref(), Some("Own"));
    assert!(named(&doc, "Not asked for").is_empty());
    assert_eq!(doc.styles["Own"], into.styles["Own"]);
}

/// Word's own as Word has them say nothing: every document knows them.
#[test]
fn a_style_of_word_stays_behind() {
    let from = from_lines(&[("Heading1", "x"), ("Normal", "y")]);
    let (from, _) = from.with_style_for("Heading1");
    assert!(!copied(&from).contains(STYLES));
    let (blocks, doc) = through(&from, &DocumentTree::new_document());
    assert_eq!(names(&blocks, &doc), ["heading 1", "Normal"]);
}

/// A changed heading keeps its look in an opened file that has no such style;
/// a new document has Word's headings, as its style menu says.
#[test]
fn a_changed_heading_of_word() {
    let (mut from, _) = from_lines(&[("Heading1", "x")]).with_style_for("Heading1");
    if let Some(heading) = from.styles.get_mut("Heading1") {
        heading.run.font_size = Some(33.0);
    }
    let new = DocumentTree::new_document();
    let (_, doc) = through(&from, &new);
    assert_ne!(doc.styles["Heading1"].run.font_size, Some(33.0));
    let (blocks, doc) = through(&from, &from_a_file(new));
    assert_eq!(doc.styles["Heading1"].run.font_size, Some(33.0));
    assert_eq!(names(&blocks, &doc), ["heading 1"]);
}

/// The default style of a document in another language is this one's.
#[test]
fn the_default_style_is_the_targets() {
    let mut from = from_lines(&[("a", "x"), ("Mine", "y")]);
    from.styles.clear();
    let standard = ParagraphStyle {
        id: "a".into(),
        name: "Normal".into(),
        is_default: true,
        run: size(40.0),
        ..ParagraphStyle::default()
    };
    define(&mut from, standard);
    let mine = ParagraphStyle {
        based_on: Some("a".into()),
        ..style("Mine", "Mine", 12.0)
    };
    define(&mut from, mine);
    let into = DocumentTree::new_document();
    let (blocks, doc) = through(&from, &into);
    assert_eq!(names(&blocks, &doc), ["Normal", "Mine"]);
    assert_eq!(doc.styles["Mine"].based_on.as_deref(), Some("Normal"));
    assert_eq!(doc.styles["Normal"], into.styles["Normal"]);
}

#[test]
fn a_character_style_comes_along() {
    let key = CharacterStyle {
        id: "KeyWord".into(),
        name: "Key word".into(),
        run: SpanStyle {
            color: Some([192, 0, 0, 255]),
            ..SpanStyle::default()
        },
        ..CharacterStyle::default()
    };
    let mut from = DocumentTree::new_document();
    from.char_styles.insert(key.id.clone(), key.clone());
    from.blocks = std::iter::once(Block::Paragraph(Paragraph {
        text: "a word".into(),
        spans: std::iter::once(StyleRun {
            start: 2,
            end: 6,
            style: SpanStyle::char_style_patch(Some("KeyWord")),
        })
        .collect(),
        ..Paragraph::default()
    }))
    .collect();
    let style_of = |blocks: &[Block]| {
        let p = blocks[0].as_paragraph().expect("a paragraph");
        let run = p.spans.iter().find(|run| run.start == 2).expect("the word");
        assert_eq!(run.style.color, None, "its style's");
        run.style.char_style.clone().expect("a style")
    };
    let (blocks, doc) = through(&from, &DocumentTree::new_document());
    let here = &doc.char_styles[&style_of(&blocks)];
    assert_eq!((here.name.as_str(), &here.run), ("Key word", &key.run));
    /* The target's of that name, whatever its id, and no second one. */
    let mut into = DocumentTree::new_document();
    let own = CharacterStyle {
        id: "Style3".into(),
        name: "KEY WORD".into(),
        run: size(8.0),
        ..CharacterStyle::default()
    };
    into.char_styles.insert(own.id.clone(), own);
    let (blocks, doc) = through(&from, &into);
    assert_eq!(style_of(&blocks), "Style3");
    assert_eq!(doc.char_styles, into.char_styles);
}

#[test]
fn a_table_style_comes_along() {
    let mut from = DocumentTree::new_document();
    let offer = TableStyle {
        id: "OfferTable".into(),
        name: "Offer table".into(),
        parts: std::iter::once((
            crate::TableRegion::FirstRow,
            TableStylePart {
                shading: Some([1, 2, 3, 255]),
                ..TableStylePart::default()
            },
        ))
        .collect(),
        ..TableStyle::default()
    };
    from.table_styles.insert(offer.id.clone(), offer.clone());
    let mut table = Table {
        grid: vec![2000],
        rows: Vector::from(vec![TableRow {
            cells: vec![TableCell::default()],
            ..TableRow::default()
        }]),
        ..Table::default()
    };
    table.props.table_style_id = Some("OfferTable".into());
    from.blocks = std::iter::once(Block::Table(table)).collect();
    let style_of = |blocks: &[Block]| match &blocks[0] {
        Block::Table(t) => t.props.table_style_id.clone(),
        Block::Paragraph(_) => None,
    };
    let (blocks, doc) = through(&from, &DocumentTree::new_document());
    let here = &doc.table_styles[&style_of(&blocks).expect("in a style")];
    assert_eq!((&here.name, &here.parts), (&offer.name, &offer.parts));
    /* The target's wins here too. */
    let mut into = DocumentTree::new_document();
    let own = TableStyle {
        id: "Style5".into(),
        name: "OFFER table".into(),
        ..TableStyle::default()
    };
    into.table_styles.insert(own.id.clone(), own);
    let (blocks, doc) = through(&from, &into);
    assert_eq!(style_of(&blocks).as_deref(), Some("Style5"));
    assert_eq!(doc.table_styles, into.table_styles);
}

/// What the text in a cell says against the table's style stays said: where it
/// was copied, and where the style came along with it.
#[test]
fn text_in_a_cell_keeps_what_it_is_not() {
    let says = |on: bool, color: [u8; 4]| SpanStyle {
        bold: Some(on),
        bold_cs: Some(on),
        italic: Some(on),
        italic_cs: Some(on),
        color: Some(color),
        ..SpanStyle::default()
    };
    let head = TableStylePart {
        run: says(true, [255; 4]),
        ..TableStylePart::default()
    };
    let loud = TableStyle {
        id: "OfferTable".into(),
        name: "Offer table".into(),
        parts: std::iter::once((crate::TableRegion::FirstRow, head)).collect(),
        ..TableStyle::default()
    };
    let quiet = StyleRun {
        start: 0,
        end: 5,
        style: says(false, crate::text_ground::AUTOMATIC),
    };
    let total = Paragraph {
        text: "Total".into(),
        spans: std::iter::once(quiet).collect(),
        ..Paragraph::default()
    };
    let cell = TableCell {
        blocks: vec![Block::Paragraph(total.clone())],
        ..TableCell::default()
    };
    let mut table = Table {
        grid: vec![2000],
        rows: Vector::from(vec![TableRow {
            cells: vec![cell],
            ..TableRow::default()
        }]),
        ..Table::default()
    };
    table.props.table_style_id = Some(loud.id.clone());
    let mut from = DocumentTree::new_document();
    from.table_styles.insert(loud.id.clone(), loud);
    from.blocks = std::iter::once(Block::Table(table)).collect();
    for into in [from.clone(), DocumentTree::new_document()] {
        let (blocks, _) = through(&from, &into);
        let Block::Table(t) = &blocks[0] else {
            panic!("a table");
        };
        let p = t.rows[0].cells[0].blocks[0].as_paragraph().expect("text");
        assert_eq!((&p.text, &p.spans), (&total.text, &total.spans));
    }
}

/// The list of a style is a list more here, bound to the styles that came
/// with it; one that stays behind takes nothing.
#[test]
fn a_style_brings_its_list() {
    let mut from = from_lines(&[("Clause", "one"), ("Part", "two")]);
    let level = |ilvl: u8, text: &str, style: &str| LvlDef {
        ilvl,
        num_fmt: NumFmt::UpperRoman,
        lvl_text: text.into(),
        style: Some(style.into()),
        ..LvlDef::default()
    };
    let levels = vec![level(0, "%1)", "Clause"), level(1, "%1.%2)", "Part")];
    let list = Arc::make_mut(&mut from.numbering).start_own_list(levels);
    let numbered = |id: &str, name: &str, ilvl: u8| {
        let mut style = style(id, name, 12.0);
        let item = ListItem { num_id: list, ilvl };
        style.para.list_item = Some(item.into());
        style
    };
    define(&mut from, numbered("Clause", "Clause", 0));
    define(&mut from, numbered("Part", "Part of a clause", 1));
    let mut into = DocumentTree::new_document();
    /* A number that is taken here. */
    let taken = Arc::make_mut(&mut into.numbering).start_own_list(vec![LvlDef::default()]);
    assert_eq!(taken, list, "the same number says another list");
    let (_, doc) = through(&from, &into);
    let item = |name: &str| {
        let item = named(&doc, name)[0].para.list_item.expect("in a list");
        (item.num_id.expect("a list"), item.ilvl.expect("a level"))
    };
    let (clause, part) = (item("Clause"), item("Part of a clause"));
    assert_eq!((clause.0, clause.1, part.1), (part.0, 0, 1), "one list");
    assert_ne!(clause.0, taken);
    let level = doc.numbering.level_for(clause.0, 0).expect("a level");
    assert_eq!(level.lvl_text, "%1)");
    assert_eq!(level.style, Some(named(&doc, "Clause")[0].id.clone()));
    /* The target has the style: it has no use for the list. */
    let mut into = DocumentTree::new_document();
    define(&mut into, style("K", "clause", 8.0));
    define(&mut into, style("L", "PART of a clause", 8.0));
    let (_, doc) = through(&from, &into);
    assert_eq!(doc.numbering, into.numbering);
}

/// What its style numbered is numbered by its style here, or not at all: the
/// target's wins. A number given by hand goes along, and so does "none".
#[test]
fn a_number_is_that_of_the_style_here() {
    let at = |n: u32| LogicalPos::new(BlockPath::top(n), 0);
    let clauses = |numbered: bool| {
        let mut doc = from_lines(&[("Normal", "one"), ("Normal", "two")]);
        let mut clause = style("Clause", "Clause", 12.0);
        if numbered {
            let level = LvlDef {
                num_fmt: NumFmt::UpperRoman,
                style: Some("Clause".into()),
                ..LvlDef::default()
            };
            let num_id = Arc::make_mut(&mut doc.numbering).start_own_list(vec![level]);
            clause.para.list_item = Some(ListItem { num_id, ilvl: 0 }.into());
        }
        define(&mut doc, clause);
        doc.set_paragraph_style(at(0), at(1), Some("Clause".into()))
    };
    let items = |blocks: &[Block]| {
        let paragraphs = blocks.iter().filter_map(Block::as_paragraph);
        let lists = paragraphs.map(|p| (p.list_item, p.direct_overrides.list_item));
        lists.collect::<Vec<_>>()
    };
    let (plain, roman) = (clauses(false), clauses(true));
    let its = roman.blocks[0].as_paragraph().and_then(|p| p.list_item);
    assert!(its.is_some());
    let (blocks, doc) = through(&roman, &plain);
    assert_eq!(items(&blocks), [(None, None); 2]);
    assert_eq!(doc.numbering, plain.numbering);
    let (blocks, _) = through(&plain, &roman);
    assert_eq!(items(&blocks), [(its, None); 2]);
    let one_without = roman.clear_list_item_on_range(at(0), at(0));
    let (blocks, _) = through(&one_without, &roman);
    assert_eq!(items(&blocks), [(None, Some(NumPr::NO_LIST)), (its, None)]);
    let one_by_hand = plain.toggle_list_on_range(at(0), at(0), ListSynthesisKind::Number);
    let (blocks, _) = through(&one_by_hand, &plain);
    let [first, second] = items(&blocks)[..] else {
        panic!("two paragraphs");
    };
    assert!(first.0.is_some() && first.1.is_some(), "{first:?}");
    assert_eq!(second, (None, None));
}

/// Two halves of a linked style are one here too; a stranger's half is not
/// taken for one.
#[test]
fn a_linked_style_brings_its_other_half() {
    let mut from = from_lines(&[("Offer", "x")]);
    let mut offer = style("Offer", "Offer", 20.0);
    offer.link = Some("OfferChar".into());
    define(&mut from, offer);
    let half = CharacterStyle {
        id: "OfferChar".into(),
        name: "Offer Char".into(),
        link: Some("Offer".into()),
        run: size(20.0),
        ..CharacterStyle::default()
    };
    from.char_styles.insert(half.id.clone(), half.clone());
    let (_, doc) = through(&from, &DocumentTree::new_document());
    let here = named(&doc, "Offer")[0];
    let other = here.link.as_deref().expect("a half");
    assert_eq!(doc.char_styles[other].link.as_ref(), Some(&here.id));
    let mut into = DocumentTree::new_document();
    let stranger = CharacterStyle { link: None, ..half };
    into.char_styles
        .insert(stranger.id.clone(), stranger.clone());
    let (_, doc) = through(&from, &into);
    assert_eq!(named(&doc, "Offer")[0].link, None);
    assert_eq!(doc.char_styles["OfferChar"], stranger);
}

/// What a page that is no copy of ours says does not get far: an endless
/// chain ends, a name no file can have makes no style, and without the
/// definitions all is as if they had never been spoken of.
#[test]
fn what_is_too_much_stays_out() {
    let mut from = from_lines(&[("S0", "x"), ("Bad", "y")]);
    for n in 0..2 * MAX_STYLES {
        let mut link = style(&format!("S{n}"), &format!("Link {n}"), 12.0);
        link.based_on = Some(format!("S{}", n + 1));
        define(&mut from, link);
    }
    define(&mut from, style("Bad", "a\u{7}bell", 12.0));
    let into = DocumentTree::new_document();
    let html = copied(&from);
    let (_, doc) = pasted(&html, &from, &into);
    assert!(doc.styles.len() <= MAX_STYLES + 2, "{}", doc.styles.len());
    assert!(named(&doc, "a\u{7}bell").is_empty());
    /* The definitions are not to be read. */
    let (blocks, doc) = pasted(&html, &DocumentTree::default(), &into);
    assert_eq!(names(&blocks, &doc), ["", ""]);
    assert_eq!(doc.styles, into.styles);
    /* Nor is what is no base64. */
    let at = html.find(STYLES).expect("they are there") + STYLES.len() + 2;
    let broken = [&html[..at], "?", &html[at..]].concat();
    let (_, doc) = pasted(&broken, &from, &into);
    assert_eq!(doc.styles, into.styles);
}

/// The first element carries them, whatever it is, and nothing else does.
#[test]
fn a_copy_says_them_once() {
    let mut from = from_lines(&[("Offer", "x"), ("Offer", "y")]);
    define(&mut from, style("Offer", "Offer", 20.0));
    let html = copied(&from);
    assert_eq!(html.matches(STYLES).count(), 1);
    assert!(html[..html.find('>').expect("a tag")].contains(STYLES));
    /* A style of nobody's text does not go along. */
    from.blocks = std::iter::once(line("Normal", "z")).collect();
    assert!(!copied(&from).contains(STYLES));
}

/// Pasted back into its own document nothing changes.
#[test]
fn a_copy_comes_home() {
    let mut from = from_lines(&[("Offer", "x")]);
    let mut offer = style("Offer", "Offer", 20.0);
    offer.para.alignment = Some(Alignment::Center);
    define(&mut from, offer);
    let (blocks, doc) = through(&from, &from);
    assert_eq!(names(&blocks, &doc), ["Offer"]);
    assert_eq!(
        (&doc.styles, doc.styles_dirty),
        (&from.styles, from.styles_dirty)
    );
}
