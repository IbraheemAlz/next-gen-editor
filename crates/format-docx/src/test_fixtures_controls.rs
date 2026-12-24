//! Issue #862 — one document with a content control of every kind, each in
//! a paragraph of its own, in Word's own markup: the source of
//! `content_controls.docx` (`tools/roundtrip` step 220, the
//! `content-controls.spec.ts` e2e) and of the engine-wasm control tests.
//!
//! The package has a `PlaceholderText` character style and a glossary part
//! with one entry, `NamePlaceholder`, that the control "Name" shows when it
//! is empty.

use super::{SETTINGS_REL, rels, zip_entries};

/// The paragraph texts of [`content_controls_docx`], in document order.
pub const CONTROL_TEXTS: [&str; 17] = [
    "Every kind of content control.",
    "Agree: \u{2610} yes",
    "Wingdings: \u{FFFC} end",
    "Region: Choose an item.",
    "Size: Medium",
    "Due: Click or tap to enter a date.",
    "\u{0627}\u{0644}\u{062A}\u{0627}\u{0631}\u{064A}\u{062E}: 15/07/1448",
    "Name: Enter your full name (required)",
    "Fixed: Cannot be deleted.",
    "Read: Cannot be edited.",
    "Once: Type here once.",
    "Quiet: no frame at all.",
    "Red: a red frame.",
    "First paragraph of the notes.",
    "Second paragraph of the notes.",
    "Nested: outer inner outer.",
    "The end.",
];

/// The paragraph of [`CONTROL_TEXTS`] each control sits in.
pub mod control_line {
    pub const CHECK: usize = 1;
    pub const WINGDINGS: usize = 2;
    pub const LIST: usize = 3;
    pub const COMBO: usize = 4;
    pub const DATE: usize = 5;
    pub const HIJRI: usize = 6;
    pub const NAME: usize = 7;
    pub const FIXED: usize = 8;
    pub const LOCKED: usize = 9;
    pub const ONCE: usize = 10;
    pub const QUIET: usize = 11;
    pub const RED: usize = 12;
    pub const NOTES: usize = 13;
    pub const NESTED: usize = 15;
    pub const END: usize = 16;
}

fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn placeholder(text: &str) -> String {
    format!("<w:r><w:rPr><w:rStyle w:val=\"PlaceholderText\"/></w:rPr><w:t>{text}</w:t></w:r>")
}

fn sdt(id: u32, title: &str, props: &str, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:alias w:val=\"{title}\"/><w:tag w:val=\"t{id}\"/>\
         <w:id w:val=\"{id}\"/>{props}</w:sdtPr><w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

fn check_box(checked: u8, font: &str, on: &str, off: &str) -> String {
    format!(
        "<w14:checkbox><w14:checked w14:val=\"{checked}\"/>\
         <w14:checkedState w14:val=\"{on}\" w14:font=\"{font}\"/>\
         <w14:uncheckedState w14:val=\"{off}\" w14:font=\"{font}\"/></w14:checkbox>"
    )
}

/// The body of [`content_controls_docx`] (without its `<w:sectPr>`).
pub fn content_controls_body() -> String {
    let t = CONTROL_TEXTS;
    let p = |inner: &str| format!("<w:p>{inner}</w:p>");
    let date = |stored: &str, format: &str, lang: &str, calendar: &str| {
        format!(
            "<w:date{stored}><w:dateFormat w:val=\"{format}\"/><w:lid w:val=\"{lang}\"/>\
             <w:storeMappedDataAs w:val=\"dateTime\"/><w:calendar w:val=\"{calendar}\"/></w:date>"
        )
    };
    let gothic = "<w:rPr><w:rFonts w:ascii=\"MS Gothic\" w:eastAsia=\"MS Gothic\" \
                  w:hAnsi=\"MS Gothic\" w:hint=\"eastAsia\"/></w:rPr>";
    let hijri_label = t[control_line::HIJRI].split("15/07").next().unwrap_or("");
    [
        p(&run(t[0])),
        p(&(run("Agree: ")
            + &sdt(
                1001,
                "Agree",
                &check_box(0, "MS Gothic", "2612", "2610"),
                &format!("<w:r>{gothic}<w:t>\u{2610}</w:t></w:r>"),
            )
            + &run(" yes"))),
        p(&(run("Wingdings: ")
            + &sdt(
                1002,
                "Marks",
                &check_box(1, "Wingdings", "00FE", "00A8"),
                "<w:r><w:sym w:font=\"Wingdings\" w:char=\"F0FE\"/></w:r>",
            )
            + &run(" end"))),
        p(&(run("Region: ")
            + &sdt(
                1003,
                "Region",
                "<w:showingPlcHdr/><w:dropDownList>\
                 <w:listItem w:displayText=\"Choose an item.\" w:value=\"\"/>\
                 <w:listItem w:displayText=\"North\" w:value=\"N\"/>\
                 <w:listItem w:displayText=\"South\" w:value=\"S\"/></w:dropDownList>",
                &placeholder("Choose an item."),
            ))),
        p(&(run("Size: ")
            + &sdt(
                1004,
                "Size",
                "<w:comboBox><w:listItem w:displayText=\"Small\" w:value=\"1\"/>\
                 <w:listItem w:displayText=\"Medium\" w:value=\"2\"/>\
                 <w:listItem w:displayText=\"Large\" w:value=\"3\"/></w:comboBox>",
                &run("Medium"),
            ))),
        p(&(run("Due: ")
            + &sdt(
                1005,
                "Due",
                &(String::from("<w:showingPlcHdr/>")
                    + &date("", "dddd, d MMMM yyyy", "en-US", "gregorian")),
                &placeholder("Click or tap to enter a date."),
            ))),
        format!(
            "<w:p><w:pPr><w:bidi/></w:pPr>{}{}</w:p>",
            run(hijri_label),
            sdt(
                1006,
                "\u{0627}\u{0644}\u{062A}\u{0627}\u{0631}\u{064A}\u{062E}",
                &date(
                    " w:fullDate=\"2026-12-24T00:00:00Z\"",
                    "dd/MM/yyyy",
                    "ar-SA",
                    "hijri"
                ),
                "<w:r><w:rPr><w:rtl/></w:rPr><w:t>15/07/1448</w:t></w:r>",
            )
        ),
        p(&(run("Name: ")
            + &sdt(
                1007,
                "Name",
                "<w:placeholder><w:docPart w:val=\"NamePlaceholder\"/></w:placeholder>\
                 <w:showingPlcHdr/><w:text/>",
                &placeholder("Enter your full name"),
            )
            + &run(" (required)"))),
        p(&(run("Fixed: ")
            + &sdt(
                1008,
                "Fixed",
                "<w:lock w:val=\"sdtLocked\"/>",
                &run("Cannot be deleted."),
            ))),
        p(&(run("Read: ")
            + &sdt(
                1009,
                "Read",
                "<w:lock w:val=\"contentLocked\"/>",
                &run("Cannot be edited."),
            ))),
        p(&(run("Once: ")
            + &sdt(
                1010,
                "Once",
                "<w:temporary/><w:showingPlcHdr/><w:text/>",
                &placeholder("Type here once."),
            ))),
        p(&(run("Quiet: ")
            + &sdt(
                1011,
                "Quiet",
                "<w15:appearance w15:val=\"hidden\"/>",
                &run("no frame at all."),
            ))),
        p(&(run("Red: ")
            + &sdt(
                1012,
                "Red",
                "<w15:color w:val=\"C00000\"/>",
                &run("a red frame."),
            ))),
        sdt(
            1013,
            "Notes",
            "",
            &(p(&run(t[control_line::NOTES])) + &p(&run(t[control_line::NOTES + 1]))),
        ),
        p(&(run("Nested: ")
            + &sdt(
                1014,
                "Outer",
                "",
                &(run("outer ")
                    + &sdt(1015, "Inner", "<w:text/>", &run("inner"))
                    + &run(" outer.")),
            ))),
        p(&run(t[control_line::END])),
    ]
    .concat()
}

/// See the module docs. `protection` is a `<w:documentProtection …/>`
/// element, or empty.
pub fn content_controls_docx(protection: &str) -> Vec<u8> {
    package(&content_controls_body(), protection)
}

/// Issues #275 / #448 — the paragraph texts of [`form_fields_docx`]: a check
/// box and a list are one U+FFFC, a text field its result.
pub const FORM_FIELD_TEXTS: [&str; 7] = [
    "Old form fields.",
    "Agree: \u{FFFC} yes",
    "Big: \u{FFFC} on",
    "Region: \u{FFFC} side",
    "City: \u{2002}\u{2002}\u{2002}\u{2002}\u{2002} end",
    "Off: \u{FFFC} no",
    "The end.",
];

/// Issues #275 / #448 — the form fields of Word before content controls, in
/// Word's own markup: a check box, a ticked one with a size of its own
/// (20 pt), a list, a text field for at most eight characters and a check
/// box that takes no value (`form_fields.docx`).
pub fn form_fields_docx(protection: &str) -> Vec<u8> {
    let field = |name: &str, enabled: &str, data: &str, keyword: &str, result: &str| {
        format!(
            "<w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:name w:val=\"{name}\"/>\
             {enabled}<w:calcOnExit w:val=\"0\"/>{data}</w:ffData></w:fldChar></w:r>\
             <w:r><w:instrText xml:space=\"preserve\"> {keyword} </w:instrText></w:r>{result}\
             <w:r><w:fldChar w:fldCharType=\"end\"/></w:r>"
        )
    };
    let on = "<w:enabled/>";
    let separate = "<w:r><w:fldChar w:fldCharType=\"separate\"/></w:r>";
    let line = |before: &str, field: String, after: &str| {
        format!("<w:p>{}{field}{}</w:p>", run(before), run(after))
    };
    let body = [
        format!("<w:p>{}</w:p>", run(FORM_FIELD_TEXTS[0])),
        line(
            "Agree: ",
            field(
                "Agree",
                on,
                "<w:checkBox><w:sizeAuto/><w:default w:val=\"0\"/></w:checkBox>",
                "FORMCHECKBOX",
                "",
            ),
            " yes",
        ),
        line(
            "Big: ",
            field(
                "Big",
                on,
                "<w:checkBox><w:size w:val=\"40\"/><w:default w:val=\"0\"/><w:checked/></w:checkBox>",
                "FORMCHECKBOX",
                separate,
            ),
            " on",
        ),
        line(
            "Region: ",
            field(
                "Region",
                on,
                "<w:ddList><w:listEntry w:val=\"North\"/><w:listEntry w:val=\"South\"/>\
                 <w:listEntry w:val=\"East\"/></w:ddList>",
                "FORMDROPDOWN",
                "",
            ),
            " side",
        ),
        line(
            "City: ",
            field(
                "City",
                on,
                "<w:textInput><w:maxLength w:val=\"8\"/></w:textInput>",
                "FORMTEXT",
                &format!("{separate}{}", run(&"\u{2002}".repeat(5))),
            ),
            " end",
        ),
        line(
            "Off: ",
            field(
                "Off",
                "<w:enabled w:val=\"0\"/>",
                "<w:checkBox><w:sizeAuto/><w:default w:val=\"0\"/></w:checkBox>",
                "FORMCHECKBOX",
                "",
            ),
            " no",
        ),
        format!("<w:p>{}</w:p>", run(FORM_FIELD_TEXTS[6])),
    ];
    package(&body.concat(), protection)
}

/// `body` in the package the module docs describe.
fn package(body: &str, protection: &str) -> Vec<u8> {
    let w = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let types = "application/vnd.openxmlformats-officedocument.wordprocessingml";
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let document = format!(
        "{xml}<w:document xmlns:w=\"{w}\" xmlns:r=\"{office}\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
         xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" \
         mc:Ignorable=\"w14 w15\"><w:body>{body}\
         <w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let styles = format!(
        "{xml}<w:styles xmlns:w=\"{w}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:rFonts w:ascii=\"Liberation Sans\" w:hAnsi=\"Liberation Sans\"/><w:sz w:val=\"24\"/>\
         </w:rPr></w:rPrDefault></w:docDefaults>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\">\
         <w:name w:val=\"Normal\"/></w:style>\
         <w:style w:type=\"character\" w:default=\"1\" w:styleId=\"DefaultParagraphFont\">\
         <w:name w:val=\"Default Paragraph Font\"/></w:style>\
         <w:style w:type=\"character\" w:styleId=\"PlaceholderText\">\
         <w:name w:val=\"Placeholder Text\"/><w:basedOn w:val=\"DefaultParagraphFont\"/>\
         <w:rPr><w:color w:val=\"666666\"/></w:rPr></w:style></w:styles>"
    );
    let glossary = format!(
        "{xml}<w:glossaryDocument xmlns:w=\"{w}\"><w:docParts><w:docPart><w:docPartPr>\
         <w:name w:val=\"NamePlaceholder\"/><w:category><w:name w:val=\"General\"/>\
         <w:gallery w:val=\"placeholder\"/></w:category></w:docPartPr><w:docPartBody><w:p><w:r>\
         <w:rPr><w:rStyle w:val=\"PlaceholderText\"/></w:rPr><w:t>Enter your full name</w:t>\
         </w:r></w:p></w:docPartBody></w:docPart></w:docParts></w:glossaryDocument>"
    );
    let settings = format!(
        "{xml}<w:settings xmlns:w=\"{w}\">{protection}<w:defaultTabStop w:val=\"720\"/></w:settings>"
    );
    let content_types = format!(
        "{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/word/document.xml\" ContentType=\"{types}.document.main+xml\"/>\
         <Override PartName=\"/word/styles.xml\" ContentType=\"{types}.styles+xml\"/>\
         <Override PartName=\"/word/settings.xml\" ContentType=\"{types}.settings+xml\"/>\
         <Override PartName=\"/word/glossary/document.xml\" \
         ContentType=\"{types}.document.glossary+xml\"/></Types>"
    );
    let root = rels(&[(
        "rId1",
        &format!("{office}/officeDocument"),
        "word/document.xml",
    )]);
    let parts = rels(&[
        ("rId1", &format!("{office}/styles"), "styles.xml"),
        ("rId2", SETTINGS_REL, "settings.xml"),
        (
            "rId3",
            &format!("{office}/glossaryDocument"),
            "glossary/document.xml",
        ),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", root.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/_rels/document.xml.rels", parts.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
        ("word/glossary/document.xml", glossary.as_bytes()),
    ])
}
