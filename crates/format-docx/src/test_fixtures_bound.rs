//! Issue #1190 — a cover page and a form as Word writes them: every control
//! shows a value of another part of the file.
//!
//! - The title stands on the cover (a control around a paragraph) and, in
//!   another look, in the header: both show `dc:title` of
//!   `docProps/core.xml`; the company is in `docProps/app.xml`, the date in
//!   Word's own part for cover pages.
//! - The form's fields are in `customXml/item7.xml`, which only the id in its
//!   properties part tells from its neighbour.
//! - Two controls have a binding nothing but Word follows: a rich text
//!   mapping and a path with a condition.

use super::zip_entries;

/// The store ids Word gives the parts every file has.
pub const CORE: &str = "{6C3C8BC8-F283-45AE-878A-BAB7291924A1}";
pub const APP: &str = "{6668398D-A668-4E3E-A5EB-62B293D839F1}";
pub const COVER: &str = "{55AF091B-3C7A-41E3-B477-F2FDAA23CFDA}";
/// The form's own part, `customXml/item7.xml`.
pub const FORM: &str = "{0C1F2E3D-4B5A-4978-8695-A4B3C2D1E0F1}";

pub const FORM_PART: &str = "customXml/item7.xml";

/// `customXml/item7.xml`.
pub const FORM_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\r\n\
    <f:form xmlns:f=\"urn:nge:form\" kind='offer'><!-- filled in by a program -->\
    <f:row><f:name>First &amp; last</f:name></f:row>\
    <f:row><f:name>Second</f:name><f:agree>false</f:agree></f:row>\
    <f:region>N</f:region><f:size>Small</f:size><f:notes>One\nTwo</f:notes><f:empty/>\
    <f:due>2026-12-24</f:due><f:open/></f:form>";

/// `docProps/core.xml` with the title `title`.
pub fn core_xml(title: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <cp:coreProperties \
         xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" \
         xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{title}</dc:title>\
         <dc:creator>Test Author</dc:creator><cp:revision>3</cp:revision>\
         <dcterms:modified xsi:type=\"dcterms:W3CDTF\">2026-12-24T10:00:00Z</dcterms:modified>\
         </cp:coreProperties>"
    )
}

/// A `<w:dataBinding>`; `ns0` and `ns1` are the namespaces given.
pub fn binding(store: &str, namespaces: &[&str], xpath: &str) -> String {
    let maps = namespaces.iter().enumerate();
    let maps: String = maps
        .map(|(i, uri)| format!("xmlns:ns{i}='{uri}' "))
        .collect();
    format!(
        "<w:dataBinding w:prefixMappings=\"{maps}\" w:xpath=\"{xpath}\" \
         w:storeItemID=\"{store}\"/>"
    )
}

pub fn title_binding() -> String {
    let spaces = [
        "http://purl.org/dc/elements/1.1/",
        "http://schemas.openxmlformats.org/package/2006/metadata/core-properties",
    ];
    binding(CORE, &spaces, "/ns1:coreProperties[1]/ns0:title[1]")
}

fn form(xpath: &str) -> String {
    binding(FORM, &["urn:nge:form"], xpath)
}

pub fn run(text: &str) -> String {
    format!("<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r>")
}

fn prompt(text: &str) -> String {
    format!("<w:r><w:rPr><w:color w:val=\"808080\"/></w:rPr><w:t>{text}</w:t></w:r>")
}

pub fn sdt(id: u32, props: &str, content: &str) -> String {
    format!(
        "<w:sdt><w:sdtPr><w:id w:val=\"{id}\"/>{props}</w:sdtPr>\
         <w:sdtContent>{content}</w:sdtContent></w:sdt>"
    )
}

fn line(label: &str, control: &str) -> String {
    format!("<w:p>{}{control}{}</w:p>", run(label), run("."))
}

const DATE: &str = "<w:dateFormat w:val=\"d MMMM yyyy\"/><w:lid w:val=\"en-GB\"/>";

/// The paragraphs of [`bound_controls_body`], as they read.
pub const BOUND_TEXTS: [&str; 15] = [
    "Annual report",
    "Company: Acme Ltd.",
    "Date: 24 December 2026.",
    "Name: Second.",
    "Agree: \u{2610}.",
    "Region: North.",
    "Size: Small.",
    "Notes: One\u{2028}Two.",
    "Empty: Type here.",
    "Kind: offer.",
    "Due: 24 December 2026.",
    "Rich: Own words.",
    "Found: Second.",
    "Gone: Nowhere.",
    "The end.",
];

/// The body of [`bound_controls_docx`]: the lines of [`BOUND_TEXTS`].
pub fn bound_controls_body() -> String {
    let text = "<w:text/>";
    let check = "<w14:checkbox><w14:checked w14:val=\"0\"/>\
                 <w14:checkedState w14:val=\"2612\" w14:font=\"MS Gothic\"/>\
                 <w14:uncheckedState w14:val=\"2610\" w14:font=\"MS Gothic\"/></w14:checkbox>";
    let regions = "<w:dropDownList><w:listItem w:displayText=\"North\" w:value=\"N\"/>\
                   <w:listItem w:displayText=\"South\" w:value=\"S\"/></w:dropDownList>";
    let sizes = "<w:comboBox><w:listItem w:displayText=\"Small\" w:value=\"Small\"/>\
                 <w:listItem w:displayText=\"Large\" w:value=\"L\"/></w:comboBox>";
    let app = "http://schemas.openxmlformats.org/officeDocument/2006/extended-properties";
    let cover = "http://schemas.microsoft.com/office/2006/coverPageProps";
    let date = |stored: &str, kind: &str| {
        format!("<w:date w:fullDate=\"{stored}T00:00:00Z\">{DATE}{kind}</w:date>")
    };
    let as_date_time = "<w:storeMappedDataAs w:val=\"dateTime\"/>";
    let as_date = "<w:storeMappedDataAs w:val=\"date\"/>";
    let rich = form("/ns0:form[1]/ns0:open[1]").replace("<w:dataBinding", "<w15:dataBinding");
    [
        sdt(
            101,
            &(title_binding() + text),
            &format!(
                "<w:p><w:pPr><w:jc w:val=\"center\"/></w:pPr><w:r><w:rPr><w:b/>\
                 <w:sz w:val=\"56\"/></w:rPr><w:t>{}</w:t></w:r></w:p>",
                BOUND_TEXTS[0]
            ),
        ),
        line(
            "Company: ",
            &sdt(
                102,
                &(binding(APP, &[app], "/ns0:Properties[1]/ns0:Company[1]") + text),
                &run("Acme Ltd"),
            ),
        ),
        line(
            "Date: ",
            &sdt(
                103,
                &(binding(
                    COVER,
                    &[cover],
                    "/ns0:CoverPageProperties[1]/ns0:PublishDate[1]",
                ) + &date("2026-12-24", as_date_time)),
                &run("24 December 2026"),
            ),
        ),
        line(
            "Name: ",
            &sdt(
                104,
                &(form("/ns0:form[1]/ns0:row[2]/ns0:name[1]") + text),
                &run("Second"),
            ),
        ),
        line(
            "Agree: ",
            &sdt(
                105,
                &(form("/ns0:form[1]/ns0:row[2]/ns0:agree[1]") + check),
                "<w:r><w:rPr><w:rFonts w:ascii=\"MS Gothic\" w:hAnsi=\"MS Gothic\"/></w:rPr>\
                 <w:t>\u{2610}</w:t></w:r>",
            ),
        ),
        line(
            "Region: ",
            &sdt(
                106,
                &(form("/ns0:form[1]/ns0:region[1]") + regions),
                &run("North"),
            ),
        ),
        line(
            "Size: ",
            &sdt(
                107,
                &(form("/ns0:form[1]/ns0:size[1]") + sizes),
                &run("Small"),
            ),
        ),
        line(
            "Notes: ",
            &sdt(
                108,
                &(form("/ns0:form[1]/ns0:notes[1]") + "<w:text w:multiLine=\"1\"/>"),
                "<w:r><w:t>One</w:t><w:br/><w:t>Two</w:t></w:r>",
            ),
        ),
        line(
            "Empty: ",
            &sdt(
                109,
                &(String::from("<w:showingPlcHdr/>") + &form("/ns0:form[1]/ns0:empty[1]") + text),
                &prompt("Type here"),
            ),
        ),
        line(
            "Kind: ",
            &sdt(110, &(form("/ns0:form[1]/@kind") + text), &run("offer")),
        ),
        line(
            "Due: ",
            &sdt(
                111,
                &(form("/ns0:form[1]/ns0:due[1]") + &date("2026-12-24", as_date)),
                &run("24 December 2026"),
            ),
        ),
        line("Rich: ", &sdt(112, &rich, &run("Own words"))),
        line(
            "Found: ",
            &sdt(
                113,
                &(form("/ns0:form[1]/ns0:row[ns0:agree]/ns0:name[1]") + text),
                &run("Second"),
            ),
        ),
        line(
            "Gone: ",
            &sdt(
                114,
                &(form("/ns0:form[1]/ns0:nowhere[1]") + text),
                &run("Nowhere"),
            ),
        ),
        format!("<w:p>{}</w:p>", run(BOUND_TEXTS[14])),
    ]
    .concat()
}

/// The header of [`bound_controls_docx`]: the title once more, in italics,
/// and the author.
fn header() -> String {
    let creator = title_binding().replace("ns0:title", "ns0:creator");
    format!(
        "<w:p>{}{}{}{}</w:p>",
        run("Report: "),
        sdt(
            201,
            &(title_binding() + "<w:text/>"),
            "<w:r><w:rPr><w:i/></w:rPr><w:t>Annual report</w:t></w:r>",
        ),
        run(" by "),
        sdt(202, &(creator + "<w:text/>"), &run("Test Author")),
    )
}

/// See the module docs.
pub fn bound_controls_docx() -> Vec<u8> {
    bound_docx(&bound_controls_body(), "Annual report")
}

/// `body` in that package, `dc:title` saying `title`.
pub fn bound_docx(body: &str, title: &str) -> Vec<u8> {
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
    let roots = "xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\" \
         xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
         xmlns:w15=\"http://schemas.microsoft.com/office/word/2012/wordml\" \
         mc:Ignorable=\"w14 w15\"";
    let document = format!(
        "{xml}<w:document {roots}><w:body>{body}<w:sectPr>\
         <w:headerReference w:type=\"default\" r:id=\"rId1\"/><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr></w:body></w:document>"
    );
    let header = format!("{xml}<w:hdr {roots}>{}</w:hdr>", header());
    let ct = "application/vnd.openxmlformats-";
    let types = [
        (
            "word/document.xml",
            format!("{ct}officedocument.wordprocessingml.document.main+xml"),
        ),
        (
            "word/header1.xml",
            format!("{ct}officedocument.wordprocessingml.header+xml"),
        ),
        (
            "docProps/core.xml",
            format!("{ct}package.core-properties+xml"),
        ),
        (
            "docProps/app.xml",
            format!("{ct}officedocument.extended-properties+xml"),
        ),
        (
            "customXml/itemProps2.xml",
            format!("{ct}officedocument.customXmlProperties+xml"),
        ),
        (
            "customXml/itemProps7.xml",
            format!("{ct}officedocument.customXmlProperties+xml"),
        ),
    ];
    let types: String = types
        .iter()
        .map(|(part, ty)| format!("<Override PartName=\"/{part}\" ContentType=\"{ty}\"/>"))
        .collect();
    let types = format!(
        "{xml}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" \
         ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>{types}</Types>"
    );
    let office = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let package = "http://schemas.openxmlformats.org/package/2006/relationships";
    let document_type = format!("{office}/officeDocument");
    let core_type = format!("{package}/metadata/core-properties");
    let app_type = format!("{office}/extended-properties");
    let header_type = format!("{office}/header");
    let data_type = format!("{office}/customXml");
    let props_type = format!("{office}/customXmlProps");
    let props = |store: &str| {
        format!(
            "{xml}<ds:datastoreItem ds:itemID=\"{store}\" \
             xmlns:ds=\"http://schemas.openxmlformats.org/officeDocument/2006/customXml\"/>"
        )
    };
    let app = format!(
        "{xml}<Properties \
         xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\">\
         <Pages>1</Pages><Company>Acme Ltd</Company></Properties>"
    );
    let cover = "<CoverPageProperties \
         xmlns=\"http://schemas.microsoft.com/office/2006/coverPageProps\">\
         <PublishDate>2026-12-24T00:00:00</PublishDate><Abstract/></CoverPageProperties>";
    let rels = super::rels;
    zip_entries(vec![
        ("[Content_Types].xml", types.as_bytes()),
        (
            "_rels/.rels",
            rels(&[
                ("rId1", &document_type, "word/document.xml"),
                ("rId2", &core_type, "docProps/core.xml"),
                ("rId3", &app_type, "docProps/app.xml"),
            ])
            .as_bytes(),
        ),
        ("word/document.xml", document.as_bytes()),
        (
            "word/_rels/document.xml.rels",
            rels(&[
                ("rId1", &header_type, "header1.xml"),
                ("rId2", &data_type, "../customXml/item2.xml"),
                ("rId3", &data_type, "../customXml/item7.xml"),
            ])
            .as_bytes(),
        ),
        ("word/header1.xml", header.as_bytes()),
        ("customXml/item2.xml", cover.as_bytes()),
        (
            "customXml/_rels/item2.xml.rels",
            rels(&[("rId1", &props_type, "itemProps2.xml")]).as_bytes(),
        ),
        ("customXml/itemProps2.xml", props(COVER).as_bytes()),
        (FORM_PART, FORM_XML.as_bytes()),
        (
            "customXml/_rels/item7.xml.rels",
            rels(&[("rId1", &props_type, "itemProps7.xml")]).as_bytes(),
        ),
        (
            "customXml/itemProps7.xml",
            props(&FORM.to_lowercase()).as_bytes(),
        ),
        ("docProps/core.xml", core_xml(title).as_bytes()),
        ("docProps/app.xml", app.as_bytes()),
    ])
}
