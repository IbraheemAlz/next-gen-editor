//! Issue #1250 — a document from one of Word's own templates: every style of
//! the family "List Bullet" is a list of ONE level.

use super::{W_NS, list_package};

/// "apple" and "pear" in "List Bullet", a table of one row with "fig" in the
/// same style and "x" beside it, "end". The document has the first `styles`
/// styles of the family; the text of the n-th starts at n x 432 twips.
pub fn list_family_docx(styles: u8) -> Vec<u8> {
    const PROLOG: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let place = |n: u8, gap: &str| match n {
        1 => String::new(),
        n => format!("{gap}{n}"),
    };
    let each = |make: &dyn Fn(u8) -> String| (1..=styles).map(make).collect::<String>();
    let list = each(&|n| {
        format!(
            "<w:abstractNum w:abstractNumId=\"{n}\"><w:multiLevelType w:val=\"singleLevel\"/>\
             <w:lvl w:ilvl=\"0\"><w:start w:val=\"1\"/><w:numFmt w:val=\"bullet\"/>\
             <w:pStyle w:val=\"ListBullet{}\"/><w:lvlText w:val=\"\u{2022}\"/>\
             <w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{}\" w:hanging=\"432\"/></w:pPr>\
             </w:lvl></w:abstractNum>",
            place(n, ""),
            432 * u32::from(n),
        )
    });
    let num = each(&|n| {
        format!(
            "<w:num w:numId=\"{}\"><w:abstractNumId w:val=\"{n}\"/></w:num>",
            50 + n
        )
    });
    let style = each(&|n| {
        format!(
            "<w:style w:type=\"paragraph\" w:styleId=\"ListBullet{}\">\
             <w:name w:val=\"List Bullet{}\"/><w:basedOn w:val=\"Normal\"/>\
             <w:pPr><w:numPr><w:numId w:val=\"{}\"/></w:numPr></w:pPr></w:style>",
            place(n, ""),
            place(n, " "),
            50 + n,
        )
    });
    let item = |text: &str| {
        format!(
            "<w:p><w:pPr><w:pStyle w:val=\"ListBullet\"/></w:pPr>\
             <w:r><w:t>{text}</w:t></w:r></w:p>"
        )
    };
    let text = |text: &str| format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>");
    let cell = |inside: String| {
        format!("<w:tc><w:tcPr><w:tcW w:w=\"4513\" w:type=\"dxa\"/></w:tcPr>{inside}</w:tc>")
    };
    let body = format!(
        "{}{}<w:tbl><w:tblPr><w:tblW w:w=\"9026\" w:type=\"dxa\"/></w:tblPr>\
         <w:tblGrid><w:gridCol w:w=\"4513\"/><w:gridCol w:w=\"4513\"/></w:tblGrid>\
         <w:tr>{}{}</w:tr></w:tbl>{}",
        item("apple"),
        item("pear"),
        cell(item("fig")),
        cell(text("x")),
        text("end"),
    );
    list_package(
        &body,
        &format!(
            "{PROLOG}<w:styles xmlns:w=\"{W_NS}\"><w:style w:type=\"paragraph\" \
             w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/></w:style>\
             {style}</w:styles>"
        ),
        &format!("{PROLOG}<w:numbering xmlns:w=\"{W_NS}\">{list}{num}</w:numbering>"),
    )
}
