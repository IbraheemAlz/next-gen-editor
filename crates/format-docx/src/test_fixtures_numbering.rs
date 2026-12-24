//! Issues #803 / #765 / #746 — documents about list NUMBERS: which nums
//! count together, and what the numbering part says beyond the model.
//!
//! [`shared_abstract_docx`] is counted against Word's own page rendering of
//! the same definitions (`.docx` reference sheet of 2026-12-24, rows N1, N2
//! and N7): its markers are what Word drew, not what the engine computes.
//! [`rich_numbering_docx`] is a numbering part in desktop Word's shape,
//! [`web_numbering_docx`] the lists of Word for the web in its spelling.

use super::{LIST_STYLE_STYLES_XML, list_package};

/// The list items of [`shared_abstract_docx`]: numId, level and the marker
/// Word shows.
pub const SHARED_ABSTRACT_ITEMS: [(u32, u8, &str); 24] = [
    /* One abstract definition; num 2 has no override, num 3 starts at 1,
    num 4 at 7. A num that comes back goes on with the shared count. */
    (1, 0, "1."),
    (1, 0, "2."),
    (2, 0, "3."),
    (2, 0, "4."),
    (3, 0, "1."),
    (3, 0, "2."),
    (1, 0, "3."),
    (3, 0, "4."),
    (4, 0, "7."),
    (2, 0, "8."),
    /* A legal level quotes a roman one in decimal; a level with
    `lvlRestart` 0 never restarts. */
    (5, 0, "I."),
    (5, 1, "1.1"),
    (5, 2, "(1)"),
    (5, 2, "(2)"),
    (5, 1, "1.2"),
    (5, 2, "(3)"),
    (5, 0, "II."),
    (5, 1, "2.1"),
    (5, 2, "(4)"),
    /* Letters repeat past z. */
    (6, 0, "y."),
    (6, 0, "z."),
    (6, 0, "aa."),
    (6, 0, "bb."),
    (6, 0, "cc."),
];

/// `word/numbering.xml` of [`shared_abstract_docx`].
pub const SHARED_ABSTRACT_NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:abstractNum w:abstractNumId=\"1\"><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlText w:val=\"%1.\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "</w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"2\"><w:multiLevelType w:val=\"multilevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"upperRoman\"/><w:lvlText w:val=\"%1.\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:isLgl/><w:lvlText w:val=\"%1.%2\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"1200\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "<w:lvl w:ilvl=\"2\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimal\"/><w:lvlRestart w:val=\"0\"/><w:lvlText w:val=\"(%3)\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"1700\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "</w:abstractNum>",
    "<w:abstractNum w:abstractNumId=\"3\"><w:multiLevelType w:val=\"singleLevel\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"25\"/><w:numFmt w:val=\"lowerLetter\"/><w:lvlText w:val=\"%1.\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr></w:lvl>",
    "</w:abstractNum>",
    "<w:num w:numId=\"1\"><w:abstractNumId w:val=\"1\"/></w:num>",
    "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"1\"/></w:num>",
    "<w:num w:numId=\"3\"><w:abstractNumId w:val=\"1\"/>",
    "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>",
    "<w:num w:numId=\"4\"><w:abstractNumId w:val=\"1\"/>",
    "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"7\"/></w:lvlOverride></w:num>",
    "<w:num w:numId=\"5\"><w:abstractNumId w:val=\"2\"/></w:num>",
    "<w:num w:numId=\"6\"><w:abstractNumId w:val=\"3\"/></w:num>",
    "</w:numbering>",
);

/// One paragraph per item of [`SHARED_ABSTRACT_ITEMS`] (its text: `item 1`,
/// `item 2`, …), with a plain one after them.
pub fn shared_abstract_docx() -> Vec<u8> {
    let mut body: String = SHARED_ABSTRACT_ITEMS
        .iter()
        .enumerate()
        .map(|(i, (num_id, ilvl, _))| list_paragraph(*num_id, *ilvl, &format!("item {}", i + 1)))
        .collect();
    body.push_str("<w:p><w:r><w:t xml:space=\"preserve\">Plain end</w:t></w:r></w:p>");
    list_document(&body, SHARED_ABSTRACT_NUMBERING_XML)
}

/// A document of `body` (`<w:body>` blocks) over this numbering part, under
/// the styles of [`LIST_STYLE_STYLES_XML`].
pub fn list_document(body: &str, numbering: &str) -> Vec<u8> {
    list_package(body, LIST_STYLE_STYLES_XML, numbering)
}

fn list_paragraph(num_id: u32, ilvl: u8, text: &str) -> String {
    format!(
        "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr></w:pPr>\
         <w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"
    )
}

/// The paragraphs of [`rich_numbering_docx`] and [`web_numbering_docx`]:
/// list (numId, level) and text.
pub const RICH_LIST_PARAGRAPHS: [(Option<(u32, u8)>, &str); 8] = [
    (Some((1, 0)), "Definitions"),
    (Some((1, 1)), "Scope"),
    (Some((1, 2)), "Clause"),
    (None, "Plain body text"),
    (Some((2, 0)), "Bullet"),
    (Some((3, 0)), "Second part"),
    (None, "Plain text again"),
    (None, "Plain end"),
];

/// The part's levels say all a level can: number alignment, suffix, a tab stop
/// of the number and its own bold / colour / size, which the engine's model
/// holds (issues #885 / #886), and a linked style, a picture bullet, template
/// ids, tentative levels, a definition's `nsid` / `tmpl` / name, which it does
/// not.
///
/// - `numId` 1 (abstract 5): "Article I.", "Section 1.01", "(a)";
/// - `numId` 2 (abstract 2): Word's bullets, the second level tentative;
/// - `numId` 3 (abstract 5): starts level 0 at 1 again and shows it as
///   "Part %1:" (an overriding `<w:lvl>`).
///
/// Definitions stand in Word's own order (abstracts by age, not by id), a
/// comment between them; `<w:numIdMacAtCleanup>` closes the part.
pub const RICH_NUMBERING_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:numbering xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"",
    " xmlns:o=\"urn:schemas-microsoft-com:office:office\"",
    " xmlns:v=\"urn:schemas-microsoft-com:vml\"",
    " xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"",
    " xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" mc:Ignorable=\"w15\">",
    "<w:numPicBullet w:numPicBulletId=\"0\"><w:pict><v:shape id=\"_x0000_i1025\" type=\"#_x0000_t75\"",
    " style=\"width:11.25pt;height:11.25pt\" o:bullet=\"t\"/></w:pict></w:numPicBullet>",
    "<w:abstractNum w:abstractNumId=\"5\" w15:restartNumberingAfterBreak=\"0\">",
    "<w:nsid w:val=\"1A2B3C4D\"/><w:multiLevelType w:val=\"multilevel\"/><w:tmpl w:val=\"FA1E2D3C\"/>",
    "<w:name w:val=\"Articles &amp; sections\"/>",
    "<w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"upperRoman\"/><w:pStyle w:val=\"Heading1\"/>",
    "<w:suff w:val=\"space\"/><w:lvlText w:val=\"Article %1.\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:tabs><w:tab w:val=\"num\" w:pos=\"1440\"/></w:tabs><w:ind w:left=\"0\" w:firstLine=\"0\"/></w:pPr>",
    "<w:rPr><w:rFonts w:hint=\"default\"/><w:b/><w:i w:val=\"0\"/><w:color w:val=\"C00000\"/><w:sz w:val=\"28\"/></w:rPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"decimalZero\"/><w:isLgl/>",
    "<w:lvlText w:val=\"Section %1.%2\"/><w:lvlJc w:val=\"left\"/>",
    "<w:pPr><w:ind w:left=\"720\" w:hanging=\"720\"/></w:pPr><w:rPr><w:rFonts w:hint=\"default\"/></w:rPr></w:lvl>",
    "<w:lvl w:ilvl=\"2\"><w:start w:val=\"1\"/><w:numFmt w:val=\"lowerLetter\"/><w:lvlText w:val=\"(%3)\"/>",
    "<w:lvlJc w:val=\"right\"/><w:pPr><w:ind w:left=\"1440\" w:hanging=\"432\"/></w:pPr></w:lvl>",
    "</w:abstractNum>",
    "<!-- Word's bullets -->",
    "<w:abstractNum w:abstractNumId=\"2\" w15:restartNumberingAfterBreak=\"0\">",
    "<w:nsid w:val=\"5E6F7081\"/><w:multiLevelType w:val=\"hybridMultilevel\"/><w:tmpl w:val=\"0D92E1F0\"/>",
    "<w:lvl w:ilvl=\"0\" w:tplc=\"04090001\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"\u{F0B7}\"/>",
    "<w:lvlPicBulletId w:val=\"0\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" w:hint=\"default\"/><w:color w:val=\"auto\"/></w:rPr></w:lvl>",
    "<w:lvl w:ilvl=\"1\" w:tplc=\"04090003\" w:tentative=\"1\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/><w:lvlText w:val=\"o\"/>",
    "<w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"1440\" w:hanging=\"360\"/></w:pPr>",
    "<w:rPr><w:rFonts w:ascii=\"Courier New\" w:hAnsi=\"Courier New\" w:cs=\"Courier New\" w:hint=\"default\"/></w:rPr></w:lvl>",
    "</w:abstractNum>",
    "<w:num w:numId=\"1\" w16cid:durableId=\"1504319123\" xmlns:w16cid=\"http://schemas.microsoft.com/office/word/2016/wordml/cid\"><w:abstractNumId w:val=\"5\"/></w:num>",
    "<w:num w:numId=\"2\"><w:abstractNumId w:val=\"2\"/></w:num>",
    "<w:num w:numId=\"3\"><w:abstractNumId w:val=\"5\"/>",
    "<w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/><w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"upperRoman\"/>",
    "<w:suff w:val=\"nothing\"/><w:lvlText w:val=\"Part %1:\"/><w:lvlJc w:val=\"center\"/>",
    "<w:pPr><w:ind w:left=\"360\" w:hanging=\"360\"/></w:pPr><w:rPr><w:u w:val=\"single\"/></w:rPr></w:lvl></w:lvlOverride></w:num>",
    "<w:numIdMacAtCleanup w:val=\"2\"/>",
    "</w:numbering>",
);

/// The markers of [`rich_numbering_docx`]'s paragraphs.
pub const RICH_LIST_MARKERS: [Option<&str>; 8] = [
    Some("Article I."),
    Some("Section 1.01"),
    Some("(a)"),
    None,
    Some("\u{2022}"),
    Some("Part I:"),
    None,
    None,
];

/// [`RICH_LIST_PARAGRAPHS`] over [`RICH_NUMBERING_XML`].
pub fn rich_numbering_docx() -> Vec<u8> {
    list_document(&rich_body(), RICH_NUMBERING_XML)
}

fn rich_body() -> String {
    RICH_LIST_PARAGRAPHS
        .iter()
        .map(|(list, text)| match list {
            Some((num_id, ilvl)) => list_paragraph(*num_id, *ilvl, text),
            None => format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"),
        })
        .collect()
}

/// The three lists of [`web_numbering_docx`] as Word for the web writes
/// them: a BOM, the namespace declared again on the elements, a space in
/// every self-closing tag, the newest definition first.
pub fn web_numbering_xml() -> String {
    const NS: &str = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"";
    let level = |ilvl: u8, format: &str, text: &str, jc: &str, hanging: u32| {
        format!(
            "<w:lvl w:ilvl=\"{ilvl}\" {NS}><w:start w:val=\"1\" /><w:numFmt w:val=\"{format}\" />\
             <w:lvlText w:val=\"{text}\" /><w:lvlJc w:val=\"{jc}\" /><w:pPr>\
             <w:ind w:left=\"{}\" w:hanging=\"{hanging}\" /></w:pPr></w:lvl>",
            720 * (u32::from(ilvl) + 1),
        )
    };
    let numbers = |id: u32| {
        format!(
            "<w:abstractNum w:abstractNumId=\"{id}\" {NS}><w:nsid w:val=\"2446fb4{id}\" />\
             <w:multiLevelType w:val=\"hybridMultilevel\" {NS} />{}{}{}</w:abstractNum>",
            level(0, "decimal", "%1.", "left", 360),
            level(1, "lowerLetter", "%2.", "left", 360),
            level(2, "lowerRoman", "%3.", "right", 180),
        )
    };
    let bullets = format!(
        "<w:abstractNum w:abstractNumId=\"2\" {NS}><w:nsid w:val=\"551aa7c3\" />\
         <w:multiLevelType w:val=\"hybridMultilevel\" {NS} />{}</w:abstractNum>",
        level(0, "bullet", "\u{F0B7}", "left", 360).replace(
            "</w:pPr>",
            "</w:pPr><w:rPr><w:rFonts w:hint=\"default\" w:ascii=\"Symbol\" w:hAnsi=\"Symbol\" /></w:rPr>",
        ),
    );
    let num =
        |id: u32| format!("<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{id}\" /></w:num>");
    format!(
        "\u{FEFF}<?xml version=\"1.0\" encoding=\"utf-8\"?><w:numbering {NS}>{}{bullets}{}{}{}{}</w:numbering>",
        numbers(3),
        numbers(1),
        num(3),
        num(2),
        num(1),
    )
}

/// [`RICH_LIST_PARAGRAPHS`] over [`web_numbering_xml`]: `1.` `a.` `i.` –
/// `•` `1.` – –.
pub fn web_numbering_docx() -> Vec<u8> {
    list_document(&rich_body(), &web_numbering_xml())
}
