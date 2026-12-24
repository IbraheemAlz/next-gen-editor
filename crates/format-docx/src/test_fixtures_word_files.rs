//! Issue #1193 — a small file of every kind of Word's. The macro project is a
//! part with a sentence in it: nobody's code.

const TYPES: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
const RELS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFFICE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const VBA: &str = "http://schemas.microsoft.com/office/2006/relationships";

/// A package of the kind `main` says, spelled with the prefix `p` in its two
/// tables; with a macro project when `macros`.
pub fn word_package(main: &str, macros: bool, p: &str) -> Vec<(String, Vec<u8>)> {
    let bind = |uri: &str| match p.strip_suffix(':') {
        Some(prefix) => format!(" xmlns:{prefix}=\"{uri}\""),
        None => format!(" xmlns=\"{uri}\""),
    };
    let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n";
    let (types, rels) = (bind(TYPES), bind(RELS));
    let mut parts = vec![
        (
            "[Content_Types].xml",
            format!(
                "{xml}<{p}Types{types}>\
                 <{p}Default Extension=\"bin\" ContentType=\"application/vnd.ms-office.vbaProject\"/>\
                 <{p}Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <{p}Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                 <{p}Override PartName=\"/word/document.xml\"  ContentType='{main}' />\
                 <{p}Override PartName=\"/word/vbaData.xml\" ContentType=\"application/vnd.ms-word.vbaData+xml\"/>\
                 </{p}Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{xml}<{p}Relationships{rels}>\
                 <{p}Relationship Id=\"rId1\" Type=\"{OFFICE}/officeDocument\" Target=\"word/document.xml\"/>\
                 </{p}Relationships>"
            ),
        ),
        (
            "word/document.xml",
            format!(
                "{xml}<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
                 <w:body><w:p><w:r><w:t>Dear reader</w:t></w:r></w:p><w:sectPr/></w:body></w:document>"
            ),
        ),
    ];
    if macros {
        parts.extend([
            (
                "word/_rels/document.xml.rels",
                format!(
                    "{xml}<{p}Relationships{rels}>\
                     <{p}Relationship Id=\"rId7\" Type=\"{VBA}/vbaProject\" Target=\"vbaProject.bin\"/>\
                     <{p}Relationship Id=\"rId8\" Type=\"{OFFICE}/hyperlink\" Target=\"https://example.org/\" TargetMode=\"External\"/>\
                     </{p}Relationships>"
                ),
            ),
            ("word/vbaProject.bin", "a project of nobody".to_string()),
            (
                "word/_rels/vbaProject.bin.rels",
                format!(
                    "{xml}<{p}Relationships{rels}>\
                     <{p}Relationship Id=\"rId1\" Type=\"{VBA}/wordVbaData\" Target=\"vbaData.xml\"/>\
                     </{p}Relationships>"
                ),
            ),
            (
                "word/vbaData.xml",
                "<wne:vbaSuppData xmlns:wne=\"http://schemas.microsoft.com/office/word/2006/wordml\"/>"
                    .to_string(),
            ),
        ]);
    }
    parts
        .into_iter()
        .map(|(name, text)| (name.to_string(), text.into_bytes()))
        .collect()
}

/// [`word_package`] as a file.
pub fn word_file(main: &str, macros: bool) -> Vec<u8> {
    crate::opc::zipped(&word_package(main, macros, "")).expect("a package")
}
