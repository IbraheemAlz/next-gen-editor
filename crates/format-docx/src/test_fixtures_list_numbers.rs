//! Issues #885 / #886 / #916 — where Word puts a list's number, what stands
//! behind it, how it looks and when it is not there.
//!
//! [`LIST_NUMBER_ITEMS`] holds what Word for the web's page rendering of
//! 2026-12-24 showed for these definitions (Arial 10, rows N2 and N4 to N9 of
//! the reference sheet; a right-to-left list is the mirror image), not what
//! the engine computes. The source of the engine-wasm `list_marker_tests` and
//! of `tools/roundtrip`'s step 260.

use super::list_package;

/// One item of [`list_numbers_docx`] as Word shows it.
pub struct PlacedNumber {
    /// numId; every list here has its items on level 0 but the fourth.
    pub num_id: u32,
    /// The level, zero-based.
    pub ilvl: u8,
    /// Extra children of its `<w:pPr>`, behind `<w:numPr>`.
    pub ppr: &'static str,
    pub marker: &'static str,
    /// Where the number stands, points from the leading margin along the
    /// reading direction: the edge or the middle its `<w:lvlJc>` names.
    pub number_at: f32,
    /// Where its text starts; `None` right behind the number (`<w:suff>`).
    pub text_at: Option<f32>,
}

const fn placed(
    num_id: u32,
    ppr: &'static str,
    marker: &'static str,
    number_at: f32,
    text_at: Option<f32>,
) -> PlacedNumber {
    PlacedNumber {
        num_id,
        ilvl: 0,
        ppr,
        marker,
        number_at,
        text_at,
    }
}

const BIDI: &str = "<w:bidi/>";

/// The items, one paragraph each.
pub const LIST_NUMBER_ITEMS: [PlacedNumber; 19] = [
    /* A tab goes to the indent, or to the next stop behind a number that
    ends past it. */
    placed(1, "", "vii.", 18.0, Some(36.0)),
    placed(1, "", "viii.", 18.0, Some(36.0)),
    placed(2, "", "99.", 18.0, Some(36.0)),
    placed(2, "", "100.", 18.0, Some(72.0)),
    PlacedNumber {
        num_id: 3,
        ilvl: 3,
        ppr: "",
        marker: "1.1.1.1.",
        number_at: 18.0,
        text_at: Some(72.0),
    },
    /* `<w:suff>`: a space, nothing. */
    placed(4, "", "1.", 18.0, None),
    placed(5, "", "1.", 18.0, None),
    /* `<w:lvlJc>`: the number ends there, its middle stands there. */
    placed(6, "", "i.", 18.0, Some(36.0)),
    placed(6, "", "ii.", 18.0, Some(36.0)),
    placed(7, "", "1.", 18.0, Some(36.0)),
    /* No indents: the text at the first automatic stop. */
    placed(8, "", "1.", 0.0, Some(36.0)),
    /* A first-line indent and no left one. */
    placed(9, "", "1.", 36.0, Some(72.0)),
    /* A hanging indent narrower than any number. */
    placed(10, "", "Chapter LXXXVIII:", 40.0, Some(144.0)),
    /* All of it mirrored from right to left, `right` the number's end. */
    placed(2, BIDI, "101.", 18.0, Some(72.0)),
    placed(1, BIDI, "ix.", 18.0, Some(36.0)),
    placed(4, BIDI, "2.", 18.0, None),
    placed(5, BIDI, "2.", 18.0, None),
    placed(6, BIDI, "iii.", 18.0, Some(36.0)),
    placed(9, BIDI, "2.", 36.0, Some(72.0)),
];

/// `word/styles.xml`: Liberation Sans (Arial's metrics) 10 pt, no spacing.
const STYLES_XML: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
    "<w:styles xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    "<w:docDefaults><w:rPrDefault><w:rPr>",
    "<w:rFonts w:ascii=\"Liberation Sans\" w:hAnsi=\"Liberation Sans\" w:cs=\"Liberation Sans\"/>",
    "<w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/></w:rPr></w:rPrDefault></w:docDefaults>",
    "<w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>",
    "</w:styles>",
);

/// One level: `fmt` numbers written `text`, `after` what stands behind
/// `<w:lvlText>` (`<w:lvlJc>`, `<w:pPr>`, `<w:rPr>`), `suff` in front of it.
fn level(ilvl: u8, start: u32, fmt: &str, suff: &str, text: &str, after: &str) -> String {
    format!(
        "<w:lvl w:ilvl=\"{ilvl}\"><w:start w:val=\"{start}\"/><w:numFmt w:val=\"{fmt}\"/>{suff}\
         <w:lvlText w:val=\"{text}\"/>{after}</w:lvl>"
    )
}

fn definition(id: u32, levels: &str) -> String {
    format!(
        "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"multilevel\"/>{levels}</w:abstractNum>"
    )
}

/// `word/numbering.xml` of [`list_numbers_docx`]: `numId` N on definition N.
pub fn list_numbers_numbering_xml() -> String {
    const LEFT: &str = "<w:lvlJc w:val=\"left\"/>";
    const GUTTER: &str = "<w:pPr><w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>";
    let jc = |jc: &str| format!("<w:lvlJc w:val=\"{jc}\"/>{GUTTER}");
    let left = jc("left");
    let legal: String = (0..4)
        .map(|i| {
            let text: String = (1..=i + 1).map(|n| format!("%{n}.")).collect();
            let tab = if i == 3 {
                "<w:tabs><w:tab w:val=\"num\" w:pos=\"1440\"/></w:tabs>"
            } else {
                ""
            };
            let ppr =
                format!("{LEFT}<w:pPr>{tab}<w:ind w:left=\"720\" w:hanging=\"360\"/></w:pPr>");
            level(i, 1, "decimal", "", &text, &ppr)
        })
        .collect();
    let suff = |kind: &str| format!("<w:suff w:val=\"{kind}\"/>");
    let look = "<w:rPr><w:b/><w:bCs/><w:color w:val=\"C00000\"/><w:sz w:val=\"28\"/><w:szCs w:val=\"28\"/></w:rPr>";
    let ind = |attributes: &str| format!("{LEFT}<w:pPr><w:ind {attributes}/></w:pPr>");
    let definitions = [
        level(0, 7, "lowerRoman", "", "%1.", &left),
        level(0, 99, "decimal", "", "%1.", &left),
        legal,
        level(0, 1, "decimal", &suff("space"), "%1.", &left),
        level(0, 1, "decimal", &suff("nothing"), "%1.", &left),
        level(0, 1, "lowerRoman", "", "%1.", &jc("right")),
        level(0, 1, "decimal", "", "%1.", &jc("center")),
        level(0, 1, "decimal", "", "%1.", LEFT),
        level(
            0,
            1,
            "decimal",
            "",
            "%1.",
            &ind("w:left=\"0\" w:firstLine=\"720\""),
        ),
        level(
            0,
            88,
            "upperRoman",
            "",
            "Chapter %1:",
            &ind("w:left=\"1000\" w:hanging=\"200\""),
        ),
        /* 11: a level with a look of its own; 12: a plain one; 13: one whose
        numbers are hidden. */
        level(0, 1, "decimal", "", "%1.", &format!("{left}{look}")),
        level(0, 1, "decimal", "", "%1.", &left),
        level(
            0,
            1,
            "decimal",
            "",
            "%1.",
            &format!("{left}<w:rPr><w:vanish/></w:rPr>"),
        ),
    ];
    let mut out = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n",
        "<w:numbering xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">",
    ));
    for (id, levels) in (1..).zip(&definitions) {
        out.push_str(&definition(id, levels));
    }
    for id in 1..=definitions.len() {
        out.push_str(&format!(
            "<w:num w:numId=\"{id}\"><w:abstractNumId w:val=\"{id}\"/></w:num>"
        ));
    }
    out.push_str("</w:numbering>");
    out
}

/// An item of `num_id`: `mark` its paragraph mark's `<w:rPr>` children, `ppr`
/// more of its `<w:pPr>`.
fn item(num_id: u32, ilvl: u8, ppr: &str, mark: &str, text: &str) -> String {
    let mark = if mark.is_empty() {
        String::new()
    } else {
        format!("<w:rPr>{mark}</w:rPr>")
    };
    format!(
        "<w:p><w:pPr><w:numPr><w:ilvl w:val=\"{ilvl}\"/><w:numId w:val=\"{num_id}\"/></w:numPr>{ppr}{mark}</w:pPr>\
         <w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>"
    )
}

/// The text of every item of [`LIST_NUMBER_ITEMS`]: longer than a line.
pub const LIST_NUMBER_TEXT: &str = "Words enough for a second line, so that the place where it \
     begins shows too: the indent of the paragraph, whatever stands in front of the first one.";

/// The texts behind [`LIST_NUMBER_ITEMS`]: what their numbers look like and
/// which of them are hidden.
pub const LIST_LOOK_TEXTS: [&str; 9] = [
    /* numId 11: the level is bold, red and 14 pt. */
    "plain mark",
    "green italic mark",
    /* numId 12: the level says nothing. */
    "a plain number",
    "a green italic number",
    "an underlined mark",
    "a hidden mark",
    "the number after it",
    /* numId 13: the level is hidden. */
    "a hidden level",
    "a hidden level again",
];

/// The package: [`LIST_NUMBER_ITEMS`], then [`LIST_LOOK_TEXTS`].
pub fn list_numbers_docx() -> Vec<u8> {
    const GREEN: &str = "<w:i/><w:color w:val=\"00B050\"/>";
    let mut body: String = LIST_NUMBER_ITEMS
        .iter()
        .map(|i| item(i.num_id, i.ilvl, i.ppr, "", LIST_NUMBER_TEXT))
        .collect();
    let looks = [
        (11, ""),
        (11, GREEN),
        (12, ""),
        (12, GREEN),
        (12, "<w:u w:val=\"single\"/>"),
        (12, "<w:vanish/>"),
        (12, ""),
        (13, ""),
        (13, ""),
    ];
    for ((num_id, mark), text) in looks.into_iter().zip(LIST_LOOK_TEXTS) {
        body.push_str(&item(num_id, 0, "", mark, text));
    }
    list_package(&body, STYLES_XML, &list_numbers_numbering_xml())
}
