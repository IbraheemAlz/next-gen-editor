//! Issue #105 — "Modify style" changes in `styles.xml` what it was asked to
//! change, and what a definition says that the editor does not know stays in
//! the definition.

use super::own_formatting_tests::{apply, open, part, save};
use super::*;
use format_docx::test_fixtures::docx_with_styles;

const NAME: &str = "word/styles.xml";

/// A style with everything around its two property elements.
const LOOK: &str = concat!(
    "<w:style w:type=\"paragraph\" w:customStyle='1' w:styleId=\"Look\">\n  <w:name w:val=\"Look\"/>",
    "<w:aliases w:val=\"L,Shown\"/><w:basedOn w:val=\"Normal\"/><w:next w:val=\"Normal\"/>",
    "<w:link w:val=\"LookChar\"/><w:autoRedefine/><w:uiPriority w:val=\"9\"/><w:semiHidden/>",
    "<w:unhideWhenUsed/><w:qFormat/><w:locked/><w:rsid w:val=\"00AB12CD\"/>",
    "<w:pPr><w:keepNext w:val=\"true\"/><w:framePr w:w=\"100\"/><w:spacing w:before=\"240\" w:beforeLines='50'/>",
    "<w:ind w:left=\"720\"/><w:textAlignment w:val=\"center\"/></w:pPr>",
    "<w:rPr><w:rFonts w:hint=\"eastAsia\" w:asciiTheme=\"majorHAnsi\"/><w:kern w:val=\"2\"/>",
    "<w:sz w:val=\"30\"/><w:em w:val=\"dot\"/><w:lang w:val=\"de-DE\"/></w:rPr>",
    "<acme:own xmlns:acme=\"urn:acme\">kept</acme:own></w:style>",
);

fn styles(defaults: &str, look: &str) -> String {
    format!(
        "{defaults}<w:latentStyles w:count=\"376\"><w:lsdException w:name=\"heading 1\"/></w:latentStyles>\
         <w:style w:type=\"paragraph\" w:default=\"1\" w:styleId=\"Normal\"><w:name w:val=\"Normal\"/><w:qFormat/></w:style>\
         <!-- ours --><w:style w:type=\"table\" w:styleId=\"Grid\"><w:name w:val=\"Grid\"/><w:tblPr/></w:style>{look}\
         <w:style w:type=\"character\" w:styleId=\"LookChar\"><w:name w:val=\"Look Char\"/><w:link w:val=\"Look\"/>\
         <w:uiPriority w:val=\"9\"/><w:rPr><w:kern w:val=\"2\"/><w:sz w:val=\"30\"/></w:rPr></w:style>\
         <w:style w:type=\"numbering\" w:styleId=\"Lists\"><w:name w:val=\"Lists\"/></w:style>"
    )
}

/// Defaults a file may give: all, some, or none.
const DEFAULTS: [&str; 5] = [
    "<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:asciiTheme=\"minorHAnsi\" w:cstheme=\"minorBidi\"/>\
     <w:kern w:val=\"2\"/><w:sz w:val=\"24\"/><w:lang w:val=\"en-US\" w:bidi=\"ar-SA\"/></w:rPr></w:rPrDefault>\
     <w:pPrDefault><w:pPr><w:spacing w:after=\"160\" w:line=\"278\" w:lineRule=\"auto\"/></w:pPr></w:pPrDefault>\
     </w:docDefaults>",
    "<w:docDefaults><w:rPrDefault/><w:pPrDefault/></w:docDefaults>",
    "<w:docDefaults><w:rPrDefault><w:rPr><w:kern w:val=\"2\"/></w:rPr></w:rPrDefault></w:docDefaults>",
    "<w:docDefaults/>",
    "",
];

fn modify(e: &mut Engine, patch: bridge::BridgeStyleProperties) {
    let style_id = "Look".to_string();
    let properties = patch;
    apply(
        e,
        Command::ModifyStyle {
            style_id,
            properties,
        },
    );
}

#[test]
fn modify_style_changes_what_it_was_asked_to() {
    let body = "<w:p><w:pPr><w:pStyle w:val=\"Look\"/></w:pPr><w:r><w:t>text</w:t></w:r></w:p>";
    let bold = bridge::BridgeStyleProperties {
        run_props: Some(bridge::BridgeSpanStylePatch {
            bold: Some(true),
            ..Default::default()
        }),
        ..Default::default()
    };
    let centred = bridge::BridgeStyleProperties {
        para_props: Some(bridge::BridgeParaPropertiesPatch {
            alignment: Some(bridge::Alignment::Center),
            ..Default::default()
        }),
        ..Default::default()
    };
    for defaults in DEFAULTS {
        let file = docx_with_styles(body, &styles(defaults, LOOK));
        let mut e = open(file.clone());
        assert_eq!(part(&save(&mut e), NAME), part(&file, NAME), "unedited");
        modify(&mut e, centred.clone());
        let look = LOOK.replace(
            "<w:textAlignment ",
            "<w:jc w:val=\"center\"/><w:textAlignment ",
        );
        let want = part(&docx_with_styles(body, &styles(defaults, &look)), NAME);
        assert_eq!(part(&save(&mut e), NAME), want, "centred");
        modify(&mut e, bold.clone());
        /* The two halves of a linked style change together. */
        let look = look.replace("<w:kern ", "<w:b/><w:bCs/><w:kern ");
        let want = part(&docx_with_styles(body, &styles(defaults, &look)), NAME);
        let half = "Look\"/><w:uiPriority w:val=\"9\"/><w:rPr>";
        let want = want.replace(half, &format!("{half}<w:b/><w:bCs/>"));
        let saved = save(&mut e);
        assert_eq!(part(&saved, NAME), want, "centred and bold");
        assert_eq!(part(&save(&mut open(saved)), NAME), want, "saved again");
    }
}

/// What only a definition says never comes into a paragraph or a run of it.
#[test]
fn a_definition_keeps_its_unknown_properties_to_itself() {
    let (look, plain) = (
        "<w:p><w:pPr><w:pStyle w:val=\"Look\"/></w:pPr><w:r><w:t>text</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>plain</w:t></w:r></w:p>",
    );
    let file = docx_with_styles(&format!("{look}{plain}"), &styles(DEFAULTS[0], LOOK));
    let mut e = open(file);
    let at = |block: u32, offset: u32| bpos_top(block, offset);
    let range = |block: u32| BridgeLogicalRange {
        start: at(block, 0),
        end: at(block, 0),
    };
    let look = Command::ApplyStyle {
        range: Some(range(1)),
        style_id: Some("Look".into()),
    };
    apply(&mut e, look);
    for block in [0, 1] {
        let caret = at(block, 2);
        let range = BridgeLogicalRange {
            start: caret.clone(),
            end: caret.clone(),
        };
        apply(&mut e, Command::SetSelection { range, caret });
        let text = "X".to_string();
        apply(&mut e, Command::InsertText { at: None, text });
    }
    for block in &e.undo.current().blocks {
        let p = block.as_paragraph().expect("a paragraph");
        assert!(p.props.grab_bag.is_none(), "{:?}", p.props.grab_bag);
        assert!(
            p.spans.iter().all(|s| s.style.grab_bag.is_none()),
            "{:?}",
            p.spans
        );
    }
    let xml = part(&save(&mut e), "word/document.xml");
    for unknown in [
        "w:framePr",
        "w:textAlignment",
        "w:kern",
        "w:em",
        "w:lang",
        "acme",
    ] {
        assert!(!xml.contains(unknown), "{unknown}: {xml}");
    }
    assert!(
        xml.contains("<w:pPr><w:pStyle w:val=\"Look\"/></w:pPr><w:r><w:t>teXxt"),
        "{xml}"
    );
}
