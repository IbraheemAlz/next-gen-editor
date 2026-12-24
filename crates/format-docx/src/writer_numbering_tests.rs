//! Issues #765 / #746 / #803 — what a save does to `word/numbering.xml`.

use super::*;
use crate::opc::archive::{DocxArchive, NUMBERING_XML};
use crate::test_fixtures::{
    RICH_NUMBERING_XML, docx_with_body, list_document, rich_numbering_docx, web_numbering_docx,
    web_numbering_xml,
};
use crate::{build_clipboard_fragment_docx, build_minimal_docx, read_docx, save_docx, write_docx};
use engine::numbering::ListSynthesisKind::{self, Bullet, Number};
use engine::numbering::{LvlAlign, LvlSuffix, NumFmt};
use engine::{BlockPath, LogicalPos};

pub(super) fn at(paragraph: u32) -> LogicalPos {
    LogicalPos::new(BlockPath::top(paragraph), 0)
}

pub(super) fn toggled(doc: &DocumentTree, paragraph: u32, kind: ListSynthesisKind) -> DocumentTree {
    doc.toggle_list_on_range(at(paragraph), at(paragraph), kind)
}

pub(super) fn markers(doc: &DocumentTree) -> String {
    let marker = |b: &engine::Block| Some(b.as_paragraph()?.resolved_marker.clone());
    let all: Vec<_> = doc.blocks.iter().filter_map(marker).collect();
    all.iter()
        .map(|m| m.as_deref().unwrap_or("-"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn part_of(archive: &DocxArchive) -> Option<String> {
    let entry = archive
        .other_entries
        .iter()
        .find(|(name, _)| name == NUMBERING_XML)?;
    Some(String::from_utf8(entry.1.clone()).expect("utf8"))
}

/// The numbering part a save of `doc` writes. Both save paths write the
/// same package, and it re-reads with the markers the editor showed.
pub(super) fn saved(archive: &DocxArchive, doc: &DocumentTree) -> String {
    let bytes = write_docx(archive, doc).expect("write");
    assert_eq!(save_docx(doc).expect("UI save"), bytes);
    let again = read_docx(&bytes).expect("re-read");
    assert!(again.warnings.is_empty(), "{:?}", again.warnings);
    assert_eq!(markers(&again.document), markers(doc));
    part_of(&again).expect("a numbering part")
}

/// The definition a new numbered list gets, as the part holds it.
fn stock_numbers(id: u32) -> String {
    let formats = ["decimal", "lowerLetter", "lowerRoman"];
    let levels: String = (0..9)
        .map(|l| {
            format!(
                "<w:lvl w:ilvl=\"{l}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{}\"/>\
                 <w:lvlText w:val=\"%{}.\"/><w:pPr><w:ind w:start=\"{}\" w:hanging=\"360\"/></w:pPr></w:lvl>",
                formats[l % 3],
                l + 1,
                720 + 360 * l
            )
        })
        .collect();
    format!(
        "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>\
         {levels}</w:abstractNum>"
    )
}

/// `source` with `text` in front of the first `before`.
fn with(source: &str, before: &str, text: &str) -> String {
    let at = source.find(before).unwrap_or_else(|| panic!("{before}"));
    format!("{}{text}{}", &source[..at], &source[at..])
}

/// Issue #765 — a new list in a document Word wrote: its definition goes in
/// behind the last `<w:abstractNum>`, its num behind the last `<w:num>`, and
/// every byte Word wrote stays, in both of its spellings.
#[test]
fn a_new_list_is_added_and_every_source_byte_stays() {
    for (package, source, behind_the_nums) in [
        (
            rich_numbering_docx(),
            RICH_NUMBERING_XML.to_owned(),
            "<w:numIdMacAtCleanup",
        ),
        (web_numbering_docx(), web_numbering_xml(), "</w:numbering>"),
    ] {
        let archive = read_docx(&package).expect("read");
        assert_eq!(part_of(&archive).as_deref(), Some(source.as_str()));
        let doc = toggled(&archive.document, 7, Number);
        let part = saved(&archive, &doc);
        let want = with(&source, "<w:num ", &stock_numbers(0));
        let want = with(
            &want,
            behind_the_nums,
            "<w:num w:numId=\"4\"><w:abstractNumId w:val=\"0\"/></w:num>",
        );
        assert_eq!(part, want);
    }
}

/// Issue #746 — what no paragraph uses is not saved: a list switched on and
/// off again, twenty times over, leaves the part as it was; what is left on
/// is one definition and one num.
#[test]
fn a_list_switched_off_again_leaves_nothing_behind() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let mut doc = archive.document.clone();
    for kind in [Number, Bullet].repeat(10) {
        doc = toggled(&doc, 7, kind);
    }
    let off = doc.clear_list_item_on_range(at(7), at(7));
    assert!(off.numbering.dirty && off.numbering.num_instances.len() > 20);
    assert_eq!(saved(&archive, &off), RICH_NUMBERING_XML);
    let part = saved(&archive, &doc);
    let count = |what: &str| part.matches(what).count() - RICH_NUMBERING_XML.matches(what).count();
    assert_eq!((count("<w:num "), count("<w:abstractNum ")), (1, 1));

    /* A package that never had the part does not get one for nothing: no
    part, no relationship, no content type. What stays is the definition of
    "List Paragraph", as in a file Word saves (#932). */
    let plain = docx_with_body("<w:p><w:r><w:t>one</w:t></w:r></w:p>");
    let archive = read_docx(&plain).expect("read");
    let on = toggled(&archive.document, 0, Number);
    let off = on.clear_list_item_on_range(at(0), at(0));
    assert!(off.numbering.dirty);
    let mut unlisted = off.clone();
    unlisted.styles.clone_from(&archive.document.styles);
    unlisted
        .char_styles
        .clone_from(&archive.document.char_styles);
    unlisted.styles_dirty = false;
    let zero_edit = write_docx(&archive, &archive.document).expect("write");
    assert_eq!(write_docx(&archive, &unlisted).expect("write"), zero_edit);
    let package = write_docx(&archive, &off).expect("write");
    let again = read_docx(&package).expect("read");
    assert!(again.document.styles.contains_key("ListParagraph"));
    assert_eq!(again.document.nth_paragraph(0).unwrap().style_id, None);
    assert_eq!(
        saved(&archive, &on).matches("<w:num ").count(),
        1,
        "and gets it for a list"
    );
}

/// Issue #803 — two numbered lists made in the editor, a plain paragraph
/// between them: each has a definition of its own, so each counts from one
/// in Word, and the first goes on where it was when it is taken up again.
#[test]
fn two_new_lists_count_apart_in_word() {
    let items = "<w:p><w:r><w:t>item</w:t></w:r></w:p>".repeat(6);
    let archive = read_docx(&docx_with_body(&items)).expect("read");
    let first = archive.document.toggle_list_on_range(at(0), at(1), Number);
    let both = first.toggle_list_on_range(at(3), at(4), Number);
    assert_eq!(markers(&both), "1. 2. - 1. 2. -");
    let part = saved(&archive, &both);
    assert!(part.contains(&stock_numbers(0)), "{part}");
    assert!(part.contains(&stock_numbers(1)), "{part}");
    assert!(
        part.contains(
            "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
             <w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>"
        ),
        "{part}"
    );
}

/// A restarted list is a num over the same definition whose overrides start
/// its levels; the level the old num showed its own way is copied with
/// everything Word said about it.
#[test]
fn a_restart_copies_the_source_level() {
    let item =
        "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"3\"/></w:numPr></w:pPr></w:p>";
    let archive = read_docx(&list_document(&item.repeat(2), RICH_NUMBERING_XML)).expect("read");
    let doc = archive.document.restart_numbering_at(&BlockPath::top(1));
    let doc = doc.expect("a list item");
    assert_eq!(markers(&doc), "Part I: Part I:");
    let part = saved(&archive, &doc);
    let own = RICH_NUMBERING_XML
        .split_once("<w:startOverride w:val=\"1\"/>")
        .and_then(|(_, rest)| rest.split_once("</w:lvlOverride>"))
        .map(|(level, _)| level)
        .expect("the source's overriding level");
    let num = format!(
        "<w:num w:numId=\"4\"><w:abstractNumId w:val=\"5\"/>\
         <w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/>{own}</w:lvlOverride>\
         <w:lvlOverride w:ilvl=\"1\"><w:startOverride w:val=\"1\"/></w:lvlOverride>\
         <w:lvlOverride w:ilvl=\"2\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>"
    );
    assert_eq!(part, with(RICH_NUMBERING_XML, "<w:numIdMacAtCleanup", &num));
}

/// The source `<w:abstractNum>` of this id.
fn definition(id: u32) -> &'static str {
    let start = RICH_NUMBERING_XML
        .find(&format!("<w:abstractNum w:abstractNumId=\"{id}\""))
        .expect("the definition");
    let end = RICH_NUMBERING_XML[start..]
        .find("</w:abstractNum>")
        .expect("its end");
    &RICH_NUMBERING_XML[start..start + end]
}

/// Tab on the first item moves the whole list: the definition's indents are
/// re-written, nothing else in it.
#[test]
fn a_moved_list_respells_its_indents_alone() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let doc = archive
        .document
        .shift_list_indent_at(&BlockPath::top(4), 1)
        .expect("a list");
    let bullets = definition(2);
    let moved = bullets
        .replace("w:left=\"1440\"", "w:left=\"2160\"")
        .replace("w:left=\"720\"", "w:left=\"1440\"");
    assert_eq!(
        saved(&archive, &doc),
        RICH_NUMBERING_XML.replace(bullets, &moved)
    );
}

/// A moved list that shares its definition takes the moved levels into its
/// own num, each as Word wrote it; the definition stays the other list's.
#[test]
fn a_moved_list_that_shares_its_definition_copies_the_levels() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let doc = archive
        .document
        .shift_list_indent_at(&BlockPath::top(0), 1)
        .expect("a list");
    let articles = definition(5);
    let level = |l: u32| {
        let start = articles
            .find(&format!("<w:lvl w:ilvl=\"{l}\">"))
            .expect("level");
        let end = articles[start..].find("</w:lvl>").expect("its end") + "</w:lvl>".len();
        &articles[start..start + end]
    };
    let overrides: String = [
        (0, "w:left=\"0\"", "w:left=\"720\""),
        (1, "w:left=\"720\"", "w:left=\"1440\""),
        (2, "w:left=\"1440\"", "w:left=\"2160\""),
    ]
    .map(|(l, from, to)| {
        format!(
            "<w:lvlOverride w:ilvl=\"{l}\">{}</w:lvlOverride>",
            level(l).replace(from, to)
        )
    })
    .concat();
    let want = with(
        RICH_NUMBERING_XML,
        "</w:num><w:num w:numId=\"2\">",
        &overrides,
    );
    assert_eq!(saved(&archive, &doc), want);
}

/// What the reader takes from this `<w:lvl w:ilvl="1">`.
fn level_of(lvl: &str) -> LvlDef {
    let part = format!(
        "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
         <w:abstractNum w:abstractNumId=\"0\">{lvl}</w:abstractNum></w:numbering>"
    );
    let defs = parse_numbering_xml(part.as_bytes()).expect("parse");
    defs.abstract_nums[&0].level(1).expect("level 1").clone()
}

/// Any change of a level the model can make re-writes that child of its
/// `<w:lvl>`, or adds it at its schema position; the rest keeps its bytes.
#[test]
fn a_changed_level_respells_what_changed() {
    let source = concat!(
        "<w:lvl w:ilvl=\"1\" w:tplc=\"04090019\">\n <w:start w:val=\"1\" />\n <w:numFmt w:val=\"decimal\"/>",
        "<w:pStyle w:val=\"Heading2\"/><w:suff w:val=\"space\"/><w:lvlText w:val=\"%2.\"/><w:lvlJc w:val=\"right\"/>",
        "<w:pPr><w:tabs><w:tab w:val=\"num\" w:pos=\"900\"/></w:tabs><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>",
        "<w:rPr><w:rFonts w:hint=\"default\"/><w:b/></w:rPr></w:lvl>",
    );
    let recorded = level_of(source);
    assert_eq!((recorded.start, recorded.indent.start_twips), (1, 720));
    let respelled = |change: fn(&mut LvlDef)| {
        let mut live = recorded.clone();
        change(&mut live);
        level_xml(&live, Some((source, &recorded)))
    };
    let replaced = |from: &str, to: &str| {
        assert_eq!(source.matches(from).count(), 1, "{from}");
        source.replace(from, to)
    };
    assert_eq!(respelled(|_| {}), source);
    assert_eq!(
        respelled(|l| l.start = 4),
        replaced("<w:start w:val=\"1\" />", "<w:start w:val=\"4\"/>")
    );
    assert_eq!(
        respelled(|l| l.num_fmt = NumFmt::Other("ganada\"&".into())),
        replaced(
            "<w:numFmt w:val=\"decimal\"/>",
            "<w:numFmt w:val=\"ganada&quot;&amp;\"/>"
        )
    );
    assert_eq!(
        respelled(|l| l.lvl_text = "<%2>".into()),
        replaced(
            "<w:lvlText w:val=\"%2.\"/>",
            "<w:lvlText w:val=\"&lt;%2&gt;\"/>"
        )
    );
    assert_eq!(
        respelled(|l| l.lvl_restart = Some(0)),
        replaced("<w:pStyle", "<w:lvlRestart w:val=\"0\"/><w:pStyle")
    );
    assert_eq!(
        respelled(|l| l.is_legal = true),
        replaced("<w:suff", "<w:isLgl/><w:suff")
    );
    assert_eq!(
        respelled(|l| l.indent.start_twips = 1080),
        replaced("w:left=\"720\"", "w:left=\"1080\"")
    );
    assert_eq!(
        respelled(|l| l.indent = engine::Indent::default()),
        replaced("<w:ind w:left=\"720\" w:hanging=\"360\"/>", ""),
        "the number's own tab stop stays"
    );
    assert_eq!(
        respelled(|l| l.marker_font = Some("Symbol".into())),
        replaced(
            "<w:rFonts w:hint=\"default\"/>",
            "<w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/>"
        )
    );
    /* Issues #885 / #886 — the number's place and look. */
    assert_eq!(
        respelled(|l| l.suffix = LvlSuffix::Nothing),
        replaced("<w:suff w:val=\"space\"/>", "<w:suff w:val=\"nothing\"/>")
    );
    assert_eq!(
        respelled(|l| l.suffix = LvlSuffix::Tab),
        replaced("<w:suff w:val=\"space\"/>", "")
    );
    assert_eq!(
        respelled(|l| l.align = LvlAlign::Center),
        replaced("<w:lvlJc w:val=\"right\"/>", "<w:lvlJc w:val=\"center\"/>")
    );
    assert_eq!(
        respelled(|l| l.tab_stops.clear()),
        replaced("<w:tabs><w:tab w:val=\"num\" w:pos=\"900\"/></w:tabs>", "")
    );
    assert_eq!(
        respelled(|l| l.marker_style.as_mut().unwrap().color = Some([0xC0, 0, 0, 255])),
        replaced("<w:b/>", "<w:b/><w:color w:val=\"C00000\"/>")
    );
    assert_eq!(
        respelled(|l| l.marker_style = None),
        replaced("<w:b/>", ""),
        "what the model does not read stays"
    );
}

/// A level copied to another num may not use a prefix only the definition
/// it stood in binds: such a level is written from the model.
#[test]
fn a_level_with_a_locally_bound_prefix_is_not_copied() {
    let part = |bound_on: &str, inside: &str| {
        format!(
            "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             <w:abstractNum w:abstractNumId=\"0\"{bound_on}><w:lvl w:ilvl=\"0\"{inside}><w:start w:val=\"1\"/>\
             <w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/><w:lvlJc w:val=\"right\"/>\
             <w:rPr><x:glow x:rad=\"1\"/></w:rPr></w:lvl></w:abstractNum>\
             <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
             <w:num w:numId=\"2\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>"
        )
    };
    let item = "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>\
                <w:r><w:t>item</w:t></w:r></w:p>";
    let own_override = |source: &str| {
        let archive = read_docx(&list_document(item, source)).expect("read");
        let doc = archive.document.shift_list_indent_at(&BlockPath::top(0), 1);
        let part = saved(&archive, &doc.expect("a list"));
        let (_, num) = part.split_once("<w:num w:numId=\"1\">").expect("num 1");
        num.split_once("</w:num>").expect("its end").0.to_owned()
    };
    let ns = " xmlns:x=\"urn:example:effects\"";
    let copied = own_override(&part("", ns));
    assert!(
        copied.contains("<x:glow") && copied.contains("<w:lvlJc"),
        "{copied}"
    );
    let from_the_model = own_override(&part(ns, ""));
    assert!(
        from_the_model.contains("<w:ind w:start=\"360\"/>") && !from_the_model.contains("x:glow"),
        "{from_the_model}"
    );
    assert!(
        from_the_model.contains("<w:lvlJc w:val=\"right\"/><w:pPr>"),
        "{from_the_model}"
    );
}

/// Where a new definition goes in parts of other shapes.
#[test]
fn a_new_list_finds_its_place_in_any_part() {
    let root =
        "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let definition = |id: u32| {
        format!(
            "<w:abstractNum w:abstractNumId=\"{id}\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/>\
             <w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/></w:lvl></w:abstractNum>"
        )
    };
    let mac = "<w:numIdMacAtCleanup w:val=\"1\"/>";
    let num = |id: u32, abs: u32| {
        format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{abs}\"/></w:num>")
    };
    let new = |abs: u32, id: u32| (stock_numbers(abs), num(id, abs));
    /* The styles of this package name the numIds 1 and 2. */
    let (abs, own) = new(0, 3);
    for (source, want) in [
        /* No content yet, however the root is spelled. */
        (
            format!("{root}/>"),
            format!("{root}>{abs}{own}</w:numbering>"),
        ),
        (
            format!("{root}>\r\n</w:numbering>"),
            format!("{root}>\r\n{abs}{own}</w:numbering>"),
        ),
        (
            format!("{root}>{mac}</w:numbering>"),
            format!("{root}>{abs}{own}{mac}</w:numbering>"),
        ),
        /* A definition no num uses. */
        (
            format!("{root}>{} </w:numbering>", definition(3)),
            format!("{root}>{}{abs} {own}</w:numbering>", definition(3)),
        ),
        /* A num whose definition is missing. */
        (
            format!("{root}>{}{mac}</w:numbering>", num(7, 5)),
            format!("{root}>{abs}{}{own}{mac}</w:numbering>", num(7, 5)),
        ),
    ] {
        let archive = read_docx(&list_document("<w:p/>", &source)).expect("read");
        let doc = toggled(&archive.document, 0, Number);
        assert_eq!(saved(&archive, &doc), want, "{source}");
    }

    /* Of two definitions with one id the last is the one that was read, and
    the one a change goes to. */
    let twice = format!(
        "{root}>{}{}{}</w:numbering>",
        definition(0),
        definition(0).replace("%1.", "%1)"),
        num(1, 0)
    );
    let item =
        "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr></w:p>";
    let archive = read_docx(&list_document(item, &twice)).expect("read");
    let doc = archive.document.shift_list_indent_at(&BlockPath::top(0), 1);
    let moved = twice.replace(
        "<w:lvlText w:val=\"%1)\"/>",
        "<w:lvlText w:val=\"%1)\"/><w:pPr><w:ind w:start=\"360\"/></w:pPr>",
    );
    assert_eq!(saved(&archive, &doc.expect("a list")), moved);
}

/// A part the patch cannot follow is written anew: the lists survive.
#[test]
fn an_unreadable_part_is_built_from_the_lists() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let doc = toggled(&archive.document, 3, Number);
    let part = saved_part(Some(b"<w:numbering><w:num"), &doc).expect("a part");
    let defs = parse_numbering_xml(&part).expect("readable");
    assert_eq!(defs.num_instances, doc.numbering.num_instances);
    for (id, abs) in &doc.numbering.abstract_nums {
        assert_eq!(&defs.abstract_nums[id], abs);
    }
    let text = String::from_utf8(part).expect("utf8");
    let first_num = text.find("<w:num ").expect("nums");
    assert!(
        text.rfind("<w:abstractNum ").expect("abstracts") < first_num,
        "definitions first"
    );
}

/// A tree without its package (a recovery that lost it, issue #212) keeps
/// its lists: nothing marked the store as changed, yet no part holds it.
#[test]
fn a_document_without_its_package_keeps_its_lists() {
    let mut doc = read_docx(&rich_numbering_docx()).expect("read").document;
    doc.source_package = None;
    assert!(!doc.numbering.dirty);
    let again = read_docx(&save_docx(&doc).expect("save")).expect("re-read");
    assert_eq!(markers(&again.document), markers(&doc));
    let numbering = &again.document.numbering;
    assert_eq!(numbering.num_instances, doc.numbering.num_instances);
    assert_eq!(numbering.abstract_nums, doc.numbering.abstract_nums);

    /* And one with no list gets no part. */
    let plain = DocumentTree::from_text("no list");
    assert!(
        part_of(&read_docx(&build_minimal_docx(&plain).expect("build")).expect("read")).is_none()
    );
}

/// Issues #630 / #765 — a copied list comes with its source part: as it is,
/// or with the list the editor added.
#[test]
fn a_clipboard_fragment_brings_the_source_part() {
    let archive = read_docx(&rich_numbering_docx()).expect("read");
    let source = &archive.document;
    let part = |doc: &DocumentTree| {
        let package = source.source_package.as_deref();
        let bytes =
            build_clipboard_fragment_docx(doc, package, &crate::StoryPart::Body).expect("fragment");
        let again = read_docx(&bytes).expect("re-read");
        assert_eq!(markers(&again.document), markers(doc));
        part_of(&again)
    };
    let fragment = |doc: &DocumentTree| {
        let mut fragment = DocumentTree::from_text("");
        fragment.blocks = doc.blocks.clone();
        fragment.styles = doc.styles.clone();
        fragment.numbering = doc.numbering.clone();
        fragment
    };
    assert_eq!(part(&fragment(source)).as_deref(), Some(RICH_NUMBERING_XML));
    let edited = fragment(&toggled(source, 3, Number));
    let want = with(RICH_NUMBERING_XML, "<w:num ", &stock_numbers(0));
    let num = "<w:num w:numId=\"4\"><w:abstractNumId w:val=\"0\"/></w:num>";
    assert_eq!(
        part(&edited),
        Some(with(&want, "<w:numIdMacAtCleanup", num))
    );
}
