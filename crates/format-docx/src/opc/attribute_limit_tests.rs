//! Issue #1393 — a tag with very many attributes is refused before anything
//! compares their names with one another.

use crate::error::{DocxError, DocxWarning};
use crate::opc::limits::{MAX_XML_ATTRIBUTES, PackageLimit, PackageLimits, check_xml_part};
use crate::opc::well_formed::repair_part;

const NAME: &str = "word/document.xml";

/// ` a0="" a1="" …`, `n` of them.
fn attributes(n: usize) -> String {
    (0..n).map(|i| format!(" a{i}=\"\"")).collect()
}

fn too_many(xml: &str) -> bool {
    match check_xml_part(NAME, xml.as_bytes(), &PackageLimits::DEFAULT) {
        Ok(()) => false,
        Err(DocxError::PackageTooLarge {
            limit: PackageLimit::XmlAttributes,
            max,
            part,
        }) => {
            assert_eq!(
                (max, part.as_deref()),
                (MAX_XML_ATTRIBUTES as u64, Some(NAME))
            );
            true
        }
        Err(other) => panic!("{other:?}"),
    }
}

#[test]
fn a_tag_holds_so_many_attributes_and_no_more() {
    let (most, more) = (
        attributes(MAX_XML_ATTRIBUTES),
        attributes(MAX_XML_ATTRIBUTES + 1),
    );
    assert!(!too_many(&format!("<a{most}><b{most}/></a>")));
    assert!(too_many(&format!("<a{more}><b/></a>")), "the root");
    assert!(too_many(&format!("<a><b{more}/></a>")), "an empty element");
    /* The repair reads on behind this end tag, so the limit does as well. */
    assert!(too_many(&format!("<a></b><b{more}/></a>")));
}

/// Its bytes tell nothing before they are decoded, and that is the repair's.
#[test]
fn nor_does_a_part_in_utf_16() {
    let more = attributes(MAX_XML_ATTRIBUTES + 1);
    let text = format!("\u{FEFF}<a{more}/>");
    let part: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let mut warnings = Vec::new();
    let out = repair_part(NAME, part.clone(), &PackageLimits::DEFAULT, &mut warnings);
    assert_eq!(out.expect("left to the parser"), part);
    let [
        DocxWarning::MalformedPart {
            detail,
            repaired: false,
            ..
        },
    ] = &warnings[..]
    else {
        panic!("{warnings:?}");
    };
    assert!(detail.contains("more than 512 attributes"), "{detail}");
}

/// A prefix is declared as long as one element around it declares it.
#[test]
fn a_prefix_declared_twice_is_declared_until_both_are_closed() {
    let part = |inner: &str| format!(r#"<a xmlns:p="u"><b xmlns:p="v"><p:c/></b>{inner}</a>"#);
    let warned = |xml: String| {
        let mut warnings = Vec::new();
        repair_part(
            NAME,
            xml.into_bytes(),
            &PackageLimits::DEFAULT,
            &mut warnings,
        )
        .expect("readable");
        warnings.len()
    };
    assert_eq!(warned(part("<p:d/>")), 0);
    assert_eq!(warned(part("<b xmlns:q=\"w\"/><q:d/>")), 1, "q is closed");
}
