//! The numbering part as the reader takes it, and the numbers an opened
//! document shows (issues #803 / #825).

use super::*;
use crate::read_docx;
use crate::test_fixtures::{
    RICH_LIST_MARKERS, SHARED_ABSTRACT_ITEMS, rich_numbering_docx, shared_abstract_docx,
    web_numbering_docx,
};
use engine::DocumentTree;

fn read(definitions: &str) -> NumberingDefinitions {
    let xml = format!(
        "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
         {definitions}</w:numbering>"
    );
    parse_numbering_xml(xml.as_bytes()).expect("parse")
}

/// The one level of a definition holding `level`'s children.
fn level(children: &str) -> LvlDef {
    let defs = read(&format!(
        "<w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"1\">{children}</w:lvl></w:abstractNum>"
    ));
    defs.abstract_nums[&0].level(1).expect("level 1").clone()
}

fn markers(doc: &DocumentTree) -> Vec<Option<String>> {
    doc.blocks
        .iter()
        .filter_map(|b| Some(b.as_paragraph()?.resolved_marker.clone()))
        .collect()
}

#[test]
fn definitions_levels_and_nums_are_read() {
    let defs = read(
        "<w:abstractNum w:abstractNumId=\"0\">\
         <w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/>\
         <w:pPr><w:ind w:start=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>\
         <w:lvl w:ilvl=\"1\"><w:start w:val=\"3\"/><w:numFmt w:val=\"lowerLetter\"/><w:lvlText w:val=\"%2)\"/></w:lvl>\
         </w:abstractNum>\
         <w:abstractNum w:abstractNumId=\"1\"><w:lvl w:ilvl=\"0\"><w:numFmt w:val=\"bullet\"/>\
         <w:lvlText w:val=\"*\"/></w:lvl></w:abstractNum>\
         <w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num>\
         <w:num w:numId=\"2\"><w:abstractNumId w:val=\"0\"/>\
         <w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"5\"/></w:lvlOverride>\
         <w:lvlOverride w:ilvl=\"1\"><w:lvl w:ilvl=\"1\"><w:numFmt w:val=\"lowerRoman\"/>\
         <w:lvlText w:val=\"%2\"/></w:lvl></w:lvlOverride></w:num>\
         <w:num w:numId=\"3\"><w:abstractNumId w:val=\"1\"/></w:num>",
    );
    let levels = &defs.abstract_nums[&0].levels;
    assert_eq!(levels.len(), 2);
    assert_eq!(levels[0].num_fmt, NumFmt::Decimal);
    assert_eq!(levels[0].lvl_text, "%1.");
    assert_eq!(levels[0].indent.start_twips, 720);
    assert_eq!(levels[0].indent.hanging_twips, 360);
    assert_eq!(levels[1].num_fmt, NumFmt::LowerLetter);
    assert_eq!((levels[1].lvl_text.as_str(), levels[1].start), ("%2)", 3));

    let abstracts = [1, 2, 3].map(|id| defs.num_instances[&id].abstract_num_id);
    assert_eq!(abstracts, [0, 0, 1]);
    assert_eq!(defs.level_for(3, 0).unwrap().num_fmt, NumFmt::Bullet);

    let num = &defs.num_instances[&2];
    assert_eq!(num.start_override(0), Some(5));
    assert_eq!(num.start_override(1), None);
    assert_eq!(defs.level_start(2, 0), 1, "the override is the num's");
    assert_eq!(defs.level_start(2, 1), 3, "never the overriding <w:lvl>'s");
    assert_eq!(defs.level_for(2, 1).unwrap().num_fmt, NumFmt::LowerRoman);
    assert!(!defs.dirty);
}

/// A `<w:abstractNum/>` holds an id, a `<w:num>` with no definition behind
/// it holds one too: neither may be given to a new list.
#[test]
fn an_empty_definition_and_an_unbound_num_keep_their_ids() {
    let defs = read(
        "<w:abstractNum w:abstractNumId=\"4\"/><w:num w:numId=\"1\"/>\
         <w:num w:numId=\"2\"><w:abstractNumId w:val=\"none\"/></w:num>\
         <w:num w:numId=\"3\"><w:abstractNumId w:val=\"4\"/></w:num>",
    );
    assert!(defs.abstract_nums[&4].levels.is_empty());
    assert_eq!(defs.undefined_nums, [1, 2].into());
    assert_eq!(defs.num_instances.len(), 1);
    assert_eq!(defs.num_instances[&3].abstract_num_id, 4);
}

/// ECMA-376 §17.9.25: a level that names no start starts at zero; Word
/// reads a negative one as zero (MS-OI29500 §17.9.25 a).
#[test]
fn a_level_starts_where_it_says() {
    assert_eq!(level("<w:start w:val=\"4\"/>").start, 4);
    assert_eq!(level("").start, 0);
    assert_eq!(level("<w:start w:val=\"-3\"/>").start, 0);
    assert_eq!(level("<w:start w:val=\"many\"/>").start, 0);
}

#[test]
fn legal_numbering_and_the_restart_level_are_read() {
    for (xml, on) in [
        ("", false),
        ("<w:isLgl/>", true),
        ("<w:isLgl w:val=\"1\"/>", true),
        ("<w:isLgl w:val=\"0\"/>", false),
        ("<w:isLgl w:val=\"false\"/>", false),
    ] {
        assert_eq!(level(xml).is_legal, on, "{xml}");
    }
    assert_eq!(level("").lvl_restart, None);
    assert_eq!(level("<w:lvlRestart w:val=\"0\"/>").lvl_restart, Some(0));
    assert_eq!(level("<w:lvlRestart w:val=\"1\"/>").lvl_restart, Some(1));
}

/// Word writes a number format of its own as an `mc:Choice` and the nearest
/// standard one as the `mc:Fallback` (issue #889: the pattern counts).
#[test]
fn a_format_of_its_own_wins_over_its_fallback() {
    let l = level(
        "<mc:AlternateContent><mc:Choice Requires=\"w14\"><w:numFmt w:val=\"custom\" w:format=\"001, 002, 003\"/></mc:Choice>\
         <mc:Fallback><w:numFmt w:val=\"decimalZero\"/></mc:Fallback></mc:AlternateContent>",
    );
    assert_eq!(l.num_fmt, NumFmt::Custom("001, 002, 003".into()));
    let l = level("<w:numFmt w:val=\"thaiLetters\"/>");
    assert_eq!(l.num_fmt, NumFmt::Other("thaiLetters".into()));
}

/// A tracked change of a level's formatting holds the FORMER one.
#[test]
fn a_levels_former_formatting_is_not_its_formatting() {
    let l = level(
        "<w:lvlText w:val=\"R&amp;D %2 &quot;x&quot;\"/>\
         <w:pPr><w:ind w:left=\"700\"/><w:pPrChange w:id=\"1\" w:author=\"A\"><w:pPr><w:ind w:left=\"90\"/></w:pPr></w:pPrChange></w:pPr>\
         <w:rPr><w:rPrChange w:id=\"2\" w:author=\"A\"><w:rPr><w:rFonts w:ascii=\"Old\"/></w:rPr></w:rPrChange></w:rPr>",
    );
    assert_eq!(l.lvl_text, "R&D %2 \"x\"");
    assert_eq!(l.indent.start_twips, 700);
    assert_eq!(l.marker_font, None);
}

/// Issue #803 — the markers Word itself drew for these definitions: nums
/// over one abstract definition count together, a start override restarts
/// the count once, at the num's first item.
#[test]
fn an_opened_document_counts_like_word() {
    let archive = read_docx(&shared_abstract_docx()).expect("read");
    let want: Vec<Option<String>> = SHARED_ABSTRACT_ITEMS
        .iter()
        .map(|(_, _, marker)| Some((*marker).to_owned()))
        .chain([None])
        .collect();
    assert_eq!(markers(&archive.document), want);
    /* The editor's own count (every list edit runs it) is the reader's. */
    let edited = archive.document.with_list_markers_refreshed();
    assert_eq!(markers(&edited), want);
}

/// Issue #825 — reader and editor spell a letter past z alike: a 30-item
/// list keeps its markers when it is edited (`bb` used to become `ab`).
#[test]
fn a_long_lettered_list_keeps_its_markers_over_an_edit() {
    let numbering = "<?xml version=\"1.0\"?><w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:abstractNum w:abstractNumId=\"0\"><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"lowerLetter\"/>\
        <w:lvlText w:val=\"%1)\"/></w:lvl></w:abstractNum><w:num w:numId=\"1\"><w:abstractNumId w:val=\"0\"/></w:num></w:numbering>";
    let item = "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"1\"/></w:numPr></w:pPr>\
        <w:r><w:t>item</w:t></w:r></w:p>";
    let bytes = crate::test_fixtures::list_document(&item.repeat(30), numbering);
    let archive = read_docx(&bytes).expect("read");
    let opened = markers(&archive.document);
    let at = |i: usize| opened[i].as_deref();
    assert_eq!(
        (at(0), at(25), at(26), at(27), at(29)),
        (
            Some("a)"),
            Some("z)"),
            Some("aa)"),
            Some("bb)"),
            Some("dd)")
        )
    );
    assert_eq!(
        markers(&archive.document.with_list_markers_refreshed()),
        opened
    );
}

#[test]
fn a_rich_numbering_part_shows_its_markers() {
    let shown = |bytes: &[u8]| markers(&read_docx(bytes).expect("read").document);
    let want = RICH_LIST_MARKERS.map(|m| m.map(str::to_owned));
    assert_eq!(shown(&rich_numbering_docx()), want);
    assert_eq!(
        shown(&web_numbering_docx()),
        [
            Some("1."),
            Some("a."),
            Some("i."),
            None,
            Some("\u{2022}"),
            Some("1."),
            None,
            None
        ]
        .map(|m| m.map(str::to_owned))
    );
}

/// Issue #746 — a numId the document names and nothing defines shows no
/// marker, now or after a new list is made: the list gets another id.
#[test]
fn a_new_list_never_takes_an_id_the_document_names() {
    let item = |id: u32| {
        format!(
            "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"0\"/><w:numId w:val=\"{id}\"/></w:numPr></w:pPr>\
             <w:r><w:t>item</w:t></w:r></w:p>"
        )
    };
    let body = format!(
        "{}{}<w:p><w:r><w:t>plain</w:t></w:r></w:p>",
        item(1),
        item(2)
    );
    let numbering = "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
        <w:num w:numId=\"2\"/></w:numbering>";
    let doc = read_docx(&crate::test_fixtures::list_document(&body, numbering))
        .expect("read")
        .document;
    assert_eq!(doc.numbering.undefined_nums, [1, 2].into());
    let at = || engine::LogicalPos::new(engine::BlockPath::top(2), 0);
    let kind = engine::numbering::ListSynthesisKind::Number;
    let edited = doc.toggle_list_on_range(at(), at(), kind);
    assert_eq!(markers(&edited), [None, None, Some("1.".to_owned())]);
}

/// Issues #885 / #886 — where the number stands and how it looks.
#[test]
fn a_level_s_place_and_look_are_read() {
    use engine::numbering::{LvlAlign, LvlSuffix};
    use engine::{TabKind, UnderlineStyle};

    let plain = level("<w:lvlText w:val=\"%2.\"/><w:suff w:val=\"tab\"/><w:lvlJc w:val=\"left\"/>");
    assert_eq!(
        plain,
        LvlDef {
            ilvl: 1,
            start: 0,
            lvl_text: "%2.".into(),
            ..LvlDef::default()
        },
        "the defaults spelled out are the defaults"
    );
    let l = level(
        "<w:suff w:val=\"space\"/><w:lvlJc w:val=\"end\"/>\
         <w:pPr><w:tabs><w:tab w:val=\"num\" w:pos=\"900\"/><w:tab w:val=\"right\" w:pos=\"2000\"/></w:tabs>\
         <w:ind w:left=\"720\" w:hanging=\"360\"/><w:rPr><w:i/></w:rPr></w:pPr>\
         <w:rPr><w:rStyle w:val=\"Strong\"/><w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\"/>\
         <w:b/><w:vanish/><w:color w:val=\"C00000\"/><w:sz w:val=\"28\"/><w:u w:val=\"single\"/>\
         <w:rPrChange w:id=\"1\"><w:rPr><w:strike/></w:rPr></w:rPrChange></w:rPr>",
    );
    assert_eq!((l.suffix, l.align), (LvlSuffix::Space, LvlAlign::End));
    let stops: Vec<_> = l
        .tab_stops
        .iter()
        .map(|t| (t.position_pt, t.kind))
        .collect();
    assert_eq!(stops, [(45.0, TabKind::Left), (100.0, TabKind::Right)]);
    let look = l.marker_style.as_deref().expect("a look");
    assert_eq!(look.char_style.as_deref(), Some("Strong"));
    assert_eq!((look.bold, look.vanish), (Some(true), Some(true)));
    assert_eq!(
        look.italic, None,
        "the paragraph's own rPr is not the number's"
    );
    assert_eq!(look.strike, None, "nor is what it looked like before");
    assert_eq!(look.color, Some([0xC0, 0, 0, 255]));
    assert_eq!(look.font_size, Some(14.0));
    assert_eq!(look.underline, Some(UnderlineStyle::Single));
    assert_eq!(
        look.font_family.as_ref().map(|f| f.id()),
        Some("courier-new")
    );
    assert_eq!(l.marker_font.as_deref(), Some("Courier New"));
    assert_eq!(
        level("<w:rPr><w:rFonts w:hint=\"default\"/></w:rPr>").marker_style,
        None
    );
}

/// The list of stops is held to Word's 64, whatever the part claims.
#[test]
fn a_level_s_tab_stops_are_bounded() {
    let tabs: String = (1..200)
        .map(|i| format!("<w:tab w:val=\"left\" w:pos=\"{i}\"/>"))
        .collect();
    let l = level(&format!("<w:pPr><w:tabs>{tabs}</w:tabs></w:pPr>"));
    assert_eq!(l.tab_stops.len(), engine::MAX_TAB_STOPS);
}
