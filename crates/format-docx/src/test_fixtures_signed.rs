//! Issue #1197 — files as they look with a digital signature. Nobody made it:
//! the part that would hold one says so, and no key had a hand in it.

use crate::opc::rows::{CONTENT_TYPES_PART, NewRel, NewType, add_content_types, add_relationships};

const PACKAGE_RELS: &str = "_rels/.rels";

fn relation(kind: &str) -> String {
    format!("http://schemas.openxmlformats.org/package/2006/relationships/digital-signature/{kind}")
}

/// `parts`, a whole file, with the parts of a signature as Word lays them out.
/// Taking them out again gives back every other byte.
pub fn with_signature(mut parts: Vec<(String, Vec<u8>)>) -> Vec<(String, Vec<u8>)> {
    let ct = "application/vnd.openxmlformats-package.digital-signature-";
    let (origin_type, signature_type) = (format!("{ct}origin"), format!("{ct}xmlsignature+xml"));
    let types = [
        NewType::Default {
            extension: "sigs",
            content_type: &origin_type,
        },
        NewType::Override {
            part: "_xmlsignatures/sig1.xml".into(),
            content_type: &signature_type,
        },
    ];
    let origin = NewRel {
        id: "rIdSigned".into(),
        rel_type: relation("origin").into(),
        target: "_xmlsignatures/origin.sigs".into(),
        external: false,
        named: false,
    };
    for (name, xml) in &mut parts {
        let signed = match name.as_str() {
            CONTENT_TYPES_PART => add_content_types(xml, &types),
            PACKAGE_RELS => add_relationships(PACKAGE_RELS, xml, std::slice::from_ref(&origin)),
            _ => continue,
        };
        /* Word breaks no line behind a row. */
        let table = String::from_utf8(signed.expect("the fixture's tables").into_owned());
        *xml = table.expect("utf-8").replace("/>\n</", "/></").into_bytes();
    }
    let rels = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
         <Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">\
         <Relationship Id=\"rId1\" Type=\"{}\" Target=\"sig1.xml\"/></Relationships>",
        relation("signature")
    );
    let signature = "<Signature xmlns=\"http://www.w3.org/2000/09/xmldsig#\" \
         Id=\"idPackageSignature\"><!-- of nobody --></Signature>";
    let own = [
        ("_xmlsignatures/origin.sigs", String::new()),
        ("_xmlsignatures/_rels/origin.sigs.rels", rels),
        ("_xmlsignatures/sig1.xml", signature.to_owned()),
    ];
    parts.extend(own.map(|(name, text)| (name.to_owned(), text.into_bytes())));
    parts
}

/// [`with_signature`] for a `.docx`.
pub fn signed_docx(docx: &[u8]) -> Vec<u8> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(docx)).expect("a package");
    let parts = (0..zip.len()).map(|i| {
        let mut entry = zip.by_index(i).expect("an entry");
        let mut data = Vec::new();
        std::io::Read::read_to_end(&mut entry, &mut data).expect("its bytes");
        (entry.name().to_owned(), data)
    });
    let parts = with_signature(parts.collect());
    crate::opc::zipped(&parts).expect("a package")
}
