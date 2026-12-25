//! Issue #354 — the settings toggles patched into the SOURCE part.

use super::patch_settings_xml;
use crate::parts::settings::parse_settings_xml;
use engine::{
    DocumentProtection, DocumentSettings, NoteNumRestart, NotePosition, NoteProps, PageNumFormat,
    ProtectionEdit,
};

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

/// A Word-shaped `settings.xml` (the children Word 2016 writes, in its
/// order, extensions last) with `extra` spliced right after `<w:zoom>`.
fn word_settings(extra: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:settings xmlns:w=\"{W}\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
         <w:zoom w:percent=\"100\"/>{extra}<w:proofState w:spelling=\"clean\" w:grammar=\"clean\"/>\
         <w:defaultTabStop w:val=\"720\"/><w:characterSpacingControl w:val=\"doNotCompress\"/>\
         <w:compat><w:compatSetting w:name=\"compatibilityMode\" w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>\
         <w:rsids><w:rsidRoot w:val=\"00A1B2C3\"/></w:rsids>\
         <w:themeFontLang w:val=\"en-US\"/><w:decimalSymbol w:val=\".\"/><w:listSeparator w:val=\",\"/>\
         <w14:docId w14:val=\"1A2B3C4D\"/></w:settings>"
    )
}

fn settings(track: bool, even_odd: bool, mirror: bool) -> DocumentSettings {
    DocumentSettings {
        track_revisions: track,
        even_and_odd_headers: even_odd,
        mirror_margins: mirror,
        ..DocumentSettings::default()
    }
}

/// A save that adds none.
const NO_SEPARATORS: [&[i32]; 2] = [&[]; 2];

/// The minted part of a document whose notes are numbered as usual.
fn build_settings_xml(s: &DocumentSettings) -> Option<String> {
    let usual = NoteProps::default();
    super::build_settings_xml(s, [&usual; 2], NO_SEPARATORS)
}

/// The patched part of a document whose notes are numbered as the part says.
fn patch(xml: &str, s: &DocumentSettings) -> Option<String> {
    let source = parse_settings_xml(xml.as_bytes()).unwrap_or_default();
    patch_notes(xml, s, [&source.footnote_props, &source.endnote_props])
}

fn patch_notes(xml: &str, s: &DocumentSettings, notes: [&NoteProps; 2]) -> Option<String> {
    let patched = patch_settings_xml(xml.as_bytes(), s, notes, NO_SEPARATORS);
    patched.map(|b| String::from_utf8(b).expect("utf8"))
}

/// Issue #1339 — how the notes are numbered goes into the part and nothing
/// else moves: which stories are the separators, the attributes and the
/// children nobody changed keep their bytes.
#[test]
fn the_numbering_of_the_notes_is_patched_child_by_child() {
    let separators = "<w:footnote w:id=\"-1\"/><w:footnote w:id=\"0\"/>";
    let arabic = "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\">\
        <mc:Choice Requires=\"w14\" xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\">\
        <w:numFmt w:val=\"custom\" w:format=\"\u{661}, \u{662}, \u{663}, ...\"/></mc:Choice>\
        <mc:Fallback><w:numFmt w:val=\"decimal\"/></mc:Fallback></mc:AlternateContent>";
    let digits = NoteProps {
        num_format: Some(PageNumFormat::Decimal),
        num_pattern: Some(engine::ARABIC_DIGITS.into()),
        num_start: Some(3),
        ..NoteProps::default()
    };
    let none = NoteProps::default();
    let s = DocumentSettings::default();
    let part = |notes: &str| word_settings("").replace("<w:compat>", &format!("{notes}<w:compat>"));
    /* Beside the separators, in the order of the schema. */
    let source = part(&format!("<w:footnotePr>{separators}</w:footnotePr>"));
    let saved = part(&format!(
        "<w:footnotePr>{arabic}<w:numStart w:val=\"3\"/>{separators}</w:footnotePr>"
    ));
    assert_eq!(
        patch_notes(&source, &s, [&digits, &none]).as_ref(),
        Some(&saved)
    );
    let back = parse_settings_xml(saved.as_bytes()).unwrap();
    assert_eq!(
        (&back.footnote_props, &back.endnote_props),
        (&digits, &none)
    );
    assert_eq!(patch_notes(&saved, &s, [&digits, &none]), None);
    /* One child of several, in the source's own spelling. */
    let own =
        "<w:footnotePr><w:pos  w:val='beneathText'/><w:numFmt w:val='upperRoman'/></w:footnotePr>";
    let beneath = NoteProps {
        position: Some(NotePosition::BeneathText),
        num_format: Some(PageNumFormat::UpperRoman),
        num_restart: Some(NoteNumRestart::EachPage),
        ..NoteProps::default()
    };
    let restarts = own.replace(
        "</w:footnotePr>",
        "<w:numRestart w:val=\"eachPage\"/></w:footnotePr>",
    );
    assert_eq!(
        patch_notes(&part(own), &s, [&beneath, &none]),
        Some(part(&restarts))
    );
    /* An element of its own, where the schema has it. */
    let endnotes = "<w:endnotePr><w:numFmt w:val=\"upperRoman\"/><w:numRestart w:val=\"eachPage\"/></w:endnotePr>";
    let roman = NoteProps {
        position: None,
        ..beneath
    };
    assert_eq!(
        patch_notes(&source, &s, [&none, &roman]),
        Some(part(&format!(
            "<w:footnotePr>{separators}</w:footnotePr>{endnotes}"
        )))
    );
}

#[test]
fn an_unchanged_toggle_keeps_the_part() {
    for (extra, live) in [
        ("", settings(false, false, false)),
        ("<w:trackRevisions/>", settings(true, false, false)),
        /* A spelling the writer would not use is still "on". */
        (
            "<w:trackRevisions w:val=\"1\"/>",
            settings(true, false, false),
        ),
        (
            "<w:trackRevisions></w:trackRevisions>",
            settings(true, false, false),
        ),
        (
            "<w:trackRevisions w:val=\"false\"/>",
            settings(false, false, false),
        ),
        (
            "<w:mirrorMargins/><w:trackRevisions/>",
            settings(true, false, true),
        ),
    ] {
        let xml = word_settings(extra);
        assert_eq!(patch(&xml, &live), None, "{extra}");
    }
}

#[test]
fn turning_track_revisions_on_inserts_it_at_its_schema_rank() {
    let xml = word_settings("");
    let out = patch(&xml, &settings(true, false, false)).expect("patched");
    /* After `<w:proofState>` (rank below), before `<w:defaultTabStop>`. */
    let want = xml.replacen(
        "w:grammar=\"clean\"/>",
        "w:grammar=\"clean\"/><w:trackRevisions/>",
        1,
    );
    assert_eq!(out, want);
    let back = parse_settings_xml(out.as_bytes()).expect("reparse");
    assert!(back.track_revisions && !back.even_and_odd_headers);
    /* The extension element stays last. */
    assert!(out.ends_with("<w14:docId w14:val=\"1A2B3C4D\"/></w:settings>"));
}

#[test]
fn turning_a_toggle_off_removes_every_spelling() {
    for extra in [
        "<w:trackRevisions/>",
        "<w:trackRevisions w:val=\"true\"/>",
        "<w:trackRevisions>\n</w:trackRevisions>",
        "<w:trackRevisions/><w:trackRevisions w:val=\"1\"/>",
    ] {
        let xml = word_settings(extra);
        let out = patch(&xml, &settings(false, false, false)).expect("patched");
        assert_eq!(out, word_settings(""), "{extra}");
    }
}

#[test]
fn an_off_spelling_turned_on_becomes_the_bare_toggle() {
    let xml = word_settings("<w:trackRevisions w:val=\"0\"/>");
    let out = patch(&xml, &settings(true, false, false)).expect("patched");
    assert_eq!(out.matches("trackRevisions").count(), 1);
    assert!(parse_settings_xml(out.as_bytes()).unwrap().track_revisions);
    assert_eq!(
        out,
        word_settings("").replacen(
            "w:grammar=\"clean\"/>",
            "w:grammar=\"clean\"/><w:trackRevisions/>",
            1
        )
    );
}

#[test]
fn several_toggles_land_in_schema_order() {
    let xml = word_settings("");
    let out = patch(&xml, &settings(true, true, true)).expect("patched");
    let at = |needle: &str| out.find(needle).unwrap_or_else(|| panic!("{needle}"));
    /* mirrorMargins after zoom and before proofState; trackRevisions
    before defaultTabStop; evenAndOddHeaders after defaultTabStop and
    before characterSpacingControl. */
    assert!(at("<w:zoom") < at("<w:mirrorMargins/>"));
    assert!(at("<w:mirrorMargins/>") < at("<w:proofState"));
    assert!(at("<w:proofState") < at("<w:trackRevisions/>"));
    assert!(at("<w:trackRevisions/>") < at("<w:defaultTabStop"));
    assert!(at("<w:defaultTabStop") < at("<w:evenAndOddHeaders/>"));
    assert!(at("<w:evenAndOddHeaders/>") < at("<w:characterSpacingControl"));
    let back = parse_settings_xml(out.as_bytes()).unwrap();
    assert!(back.track_revisions && back.even_and_odd_headers && back.mirror_margins);
    /* Turning them all off again restores the source bytes. */
    let back_off = patch(&out, &settings(false, false, false)).expect("patched");
    assert_eq!(back_off, xml);
}

#[test]
fn two_toggles_sharing_an_anchor_keep_their_rank_order() {
    /* Only `<w:zoom>` ranks before either: both go right after it. */
    let xml = format!(r#"<w:settings xmlns:w="{W}"><w:zoom/><w:compat/></w:settings>"#);
    let out = patch(&xml, &settings(true, true, false)).expect("patched");
    assert_eq!(
        out,
        format!(
            r#"<w:settings xmlns:w="{W}"><w:zoom/><w:trackRevisions/><w:evenAndOddHeaders/><w:compat/></w:settings>"#
        )
    );
    /* No ranked child before it: right after the root start tag. */
    let xml = format!(r#"<w:settings xmlns:w="{W}"><w:compat/></w:settings>"#);
    let out = patch(&xml, &settings(true, false, false)).expect("patched");
    assert_eq!(
        out,
        format!(r#"<w:settings xmlns:w="{W}"><w:trackRevisions/><w:compat/></w:settings>"#)
    );
}

/// Issue #447: the protection is no toggle, and its place is between two of
/// them (CT_Settings, ECMA-376 Part 1 §17.15.1.78).
#[test]
fn a_protection_stands_between_the_toggles_it_shares_an_anchor_with() {
    let xml = format!(r#"<w:settings xmlns:w="{W}"><w:zoom/><w:compat/></w:settings>"#);
    let live = DocumentSettings {
        protection: protected(ProtectionEdit::Forms, None).protection,
        ..settings(true, true, false)
    };
    let out = patch(&xml, &live).expect("patched");
    let place = |name: &str| out.find(name).unwrap_or_else(|| panic!("{name}: {out}"));
    let order = [
        "<w:zoom/>",
        "<w:trackRevisions/>",
        "<w:documentProtection ",
        "<w:evenAndOddHeaders/>",
        "<w:compat/>",
    ];
    assert!(order.map(place).is_sorted(), "{out}");
}

#[test]
fn a_removed_neighbour_does_not_disturb_an_insertion() {
    /* mirrorMargins goes, trackRevisions lands where it ended. */
    let xml =
        format!(r#"<w:settings xmlns:w="{W}"><w:zoom/><w:mirrorMargins/><w:compat/></w:settings>"#);
    let out = patch(&xml, &settings(true, false, false)).expect("patched");
    assert_eq!(
        out,
        format!(
            r#"<w:settings xmlns:w="{W}"><w:zoom/><w:trackRevisions/><w:compat/></w:settings>"#
        )
    );
}

#[test]
fn a_bom_and_a_self_closing_root_are_patched_in_place() {
    let xml = format!("\u{FEFF}<w:settings xmlns:w=\"{W}\"><w:zoom/></w:settings>");
    let out = patch(&xml, &settings(true, false, false)).expect("patched");
    assert_eq!(
        out,
        format!("\u{FEFF}<w:settings xmlns:w=\"{W}\"><w:zoom/><w:trackRevisions/></w:settings>")
    );
    let xml = format!("<w:settings xmlns:w=\"{W}\" />");
    let out = patch(&xml, &settings(true, false, false)).expect("patched");
    assert_eq!(
        out,
        format!("<w:settings xmlns:w=\"{W}\"><w:trackRevisions/></w:settings>")
    );
    assert!(parse_settings_xml(out.as_bytes()).unwrap().track_revisions);
}

#[test]
fn an_unreadable_part_is_left_alone() {
    assert_eq!(
        patch(
            "<w:settings><w:zoom></w:settings>",
            &settings(true, false, false)
        ),
        None
    );
}

#[test]
fn a_new_part_carries_only_the_toggles_that_are_on() {
    assert_eq!(build_settings_xml(&settings(false, false, false)), None);
    let xml = build_settings_xml(&settings(true, true, false)).expect("minted");
    assert!(xml.ends_with("<w:trackRevisions/><w:evenAndOddHeaders/></w:settings>"));
    let back = parse_settings_xml(xml.as_bytes()).unwrap();
    assert!(back.track_revisions && back.even_and_odd_headers && !back.mirror_margins);
}

/// Issue #639 — a document's own tab grid is in the tree (a snapshot keeps
/// it when the package is lost), so a minted part carries it, at its rank.
#[test]
fn a_new_part_carries_the_documents_tab_grid() {
    let grid = |toggles: DocumentSettings| DocumentSettings {
        default_tab_stop: Some(360),
        ..toggles
    };
    let xml = build_settings_xml(&grid(settings(false, false, false))).expect("minted");
    assert!(xml.ends_with("main\"><w:defaultTabStop w:val=\"360\"/></w:settings>"));
    let xml = build_settings_xml(&grid(settings(true, true, false))).expect("minted");
    assert!(xml.ends_with(
        "<w:trackRevisions/><w:defaultTabStop w:val=\"360\"/><w:evenAndOddHeaders/></w:settings>"
    ));
    let back = parse_settings_xml(xml.as_bytes()).unwrap();
    assert_eq!(back.default_tab_stop_twips, Some(360));

    /* Issue #881 — so does its decimal sign, behind the toggles. */
    let both = DocumentSettings {
        decimal_symbol: Some(','),
        ..grid(settings(false, true, false))
    };
    let xml = build_settings_xml(&both).expect("minted");
    assert!(xml.ends_with(
        "<w:defaultTabStop w:val=\"360\"/><w:evenAndOddHeaders/>\
         <w:decimalSymbol w:val=\",\"/></w:settings>"
    ));
    let back = parse_settings_xml(xml.as_bytes()).unwrap();
    assert_eq!(back.decimal_symbol, Some(','));
}

/// Issue #1001 - the version a document is laid out by is written into a part
/// of its own, at its place in the schema order. A document that names none
/// gets no part for it.
#[test]
fn a_minted_part_names_the_compatibility_mode() {
    let mut s = settings(false, true, false);
    s.compatibility_mode = Some(15);
    let xml = build_settings_xml(&s).expect("minted");
    assert!(
        xml.ends_with(
            "<w:evenAndOddHeaders/><w:compat><w:compatSetting w:name=\"compatibilityMode\" \
             w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>\
             </w:settings>"
        ),
        "{xml}"
    );
    let back = parse_settings_xml(xml.as_bytes()).unwrap();
    assert_eq!(back.compatibility_mode, Some(15));
    let mut alone = settings(false, false, false);
    assert_eq!(build_settings_xml(&alone), None);
    alone.compatibility_mode = Some(15);
    assert!(build_settings_xml(&alone).is_some());
}

/// Issue #1083 - an imported `.doc` that is protected is written protected, at
/// the element's place in the schema order. (With a password's hash:
/// `a_new_protection_stands_where_word_puts_it`.)
#[test]
fn a_minted_part_keeps_the_protection() {
    let mut s = settings(true, false, false);
    s.default_tab_stop = Some(708);
    s.protection = protected(ProtectionEdit::Forms, None).protection;
    let xml = build_settings_xml(&s).expect("minted");
    assert!(
        xml.contains(
            "<w:trackRevisions/><w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>\
             <w:defaultTabStop "
        ),
        "{xml}"
    );
    assert_eq!(reread(&xml), s.protection);
}

/// Issue #873 - a document that never had a package (an imported `.doc`) says
/// everything its layout goes by: read back, nothing is missing.
#[test]
fn a_minted_part_carries_every_setting_of_the_tree() {
    let s = DocumentSettings {
        gutter_at_top: true,
        auto_hyphenation: true,
        do_not_hyphenate_caps: true,
        hyphenation_zone: Some(425),
        consecutive_hyphen_limit: Some(3),
        ul_trail_space: true,
        do_not_expand_shift_return: true,
        no_html_auto_spacing: true,
        compatibility_mode: Some(11),
        ..settings(false, true, true)
    };
    let footnotes = NoteProps {
        position: Some(NotePosition::BeneathText),
        num_start: Some(4),
        ..NoteProps::default()
    };
    let endnotes = NoteProps {
        num_format: Some(PageNumFormat::LowerRoman),
        num_restart: Some(NoteNumRestart::EachSect),
        ..NoteProps::default()
    };
    let xml = super::build_settings_xml(&s, [&footnotes, &endnotes], NO_SEPARATORS);
    let xml = xml.expect("minted");
    let children = xml.split_once("main\">").expect("root").1;
    assert_eq!(
        children,
        "<w:mirrorMargins/><w:gutterAtTop/><w:autoHyphenation/>\
         <w:consecutiveHyphenLimit w:val=\"3\"/><w:hyphenationZone w:val=\"425\"/>\
         <w:doNotHyphenateCaps/><w:evenAndOddHeaders/>\
         <w:footnotePr><w:pos w:val=\"beneathText\"/><w:numStart w:val=\"4\"/></w:footnotePr>\
         <w:endnotePr><w:numFmt w:val=\"lowerRoman\"/><w:numRestart w:val=\"eachSect\"/>\
         </w:endnotePr><w:compat><w:ulTrailSpace/><w:doNotExpandShiftReturn/>\
         <w:doNotUseHTMLParagraphAutoSpacing/><w:compatSetting w:name=\"compatibilityMode\" \
         w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"11\"/></w:compat>\
         </w:settings>"
    );
    let back = parse_settings_xml(xml.as_bytes()).unwrap();
    assert!(back.gutter_at_top && back.mirror_margins && back.even_and_odd_headers);
    assert!(back.auto_hyphenation && back.do_not_hyphenate_caps);
    assert_eq!(back.hyphenation_zone, Some(425));
    assert_eq!(back.consecutive_hyphen_limit, Some(3));
    assert!(back.do_not_expand_shift_return && back.no_html_auto_spacing);
    assert!(back.ul_trail_space);
    assert_eq!(back.compatibility_mode, Some(11));
    assert_eq!(back.footnote_props, footnotes);
    assert_eq!(back.endnote_props, endnotes);
}

/* ------------------------------------------------------------------ */
/* The protection (issues #447 / #1343)                                 */
/* ------------------------------------------------------------------ */

const LOCK: &str = "<w:documentProtection w:edit=\"readOnly\" w:enforcement=\"1\" \
     w:cryptProviderType=\"rsaAES\" w:cryptAlgorithmClass=\"hash\" \
     w:cryptAlgorithmType=\"typeAny\" w:cryptAlgorithmSid=\"14\" \
     w:cryptSpinCount=\"100000\" w:hash=\"q6urqw==\" w:salt=\"AQID\"/>";

fn protected(edit: ProtectionEdit, algorithm: Option<&str>) -> DocumentSettings {
    let text = |t: &str| algorithm.map(|_| t.to_owned());
    DocumentSettings {
        protection: Some(DocumentProtection {
            edit: Some(edit),
            enforcement: true,
            hash: text("q6urqw=="),
            salt: text("AQID"),
            spin_count: algorithm.map(|_| 100_000),
            algorithm: algorithm.map(Into::into),
        }),
        ..DocumentSettings::default()
    }
}

fn reread(xml: &str) -> Option<DocumentProtection> {
    parse_settings_xml(xml.as_bytes())
        .expect("reparse")
        .protection
}

/// It goes, and nothing else in the part does.
#[test]
fn a_protection_that_was_stopped_leaves_the_part_as_it_was() {
    let locked = protected(ProtectionEdit::ReadOnly, Some("SHA-512"));
    assert_eq!(patch(&word_settings(LOCK), &locked), None);
    let open = DocumentSettings::default();
    assert_eq!(patch(&word_settings(LOCK), &open), Some(word_settings("")));
}

#[test]
fn a_new_protection_stands_where_word_puts_it() {
    let locked = protected(ProtectionEdit::ReadOnly, Some("SHA-512"));
    let out = patch(&word_settings(""), &locked).expect("patched");
    /* CT_Settings: behind the proofing state, before the tab grid. */
    let before = "<w:proofState w:spelling=\"clean\" w:grammar=\"clean\"/>";
    let there = format!("{before}{LOCK}<w:defaultTabStop w:val=\"720\"/>");
    assert!(out.contains(&there), "{out}");
    assert_eq!(out.replace(LOCK, ""), word_settings(""));
    assert_eq!(reread(&out), locked.protection);

    /* Another in place of the one that is there. */
    let forms = protected(ProtectionEdit::Forms, None);
    let out = patch(&word_settings(LOCK), &forms).expect("patched");
    assert_eq!(out.matches("documentProtection").count(), 1);
    assert!(out.contains("<w:documentProtection w:edit=\"forms\" w:enforcement=\"1\"/>"));

    /* And in a part of its own. */
    let out = build_settings_xml(&locked).expect("minted");
    assert!(out.contains(LOCK), "{out}");
}

/// ISO 29500 Strict has only the newer spelling, and only that one names every
/// hash.
#[test]
fn a_strict_part_gets_the_strict_spelling() {
    let strict = |extra: &str| {
        word_settings(extra).replace(W, "http://purl.oclc.org/ooxml/wordprocessingml/main")
    };
    let locked = protected(ProtectionEdit::Comments, Some("SHA-512"));
    let out = patch(&strict(""), &locked).expect("patched");
    let element = "<w:documentProtection w:edit=\"comments\" w:enforcement=\"1\" \
         w:algorithmName=\"SHA-512\" w:hashValue=\"q6urqw==\" w:saltValue=\"AQID\" \
         w:spinCount=\"100000\"/>";
    assert!(out.contains(element), "{out}");
    assert_eq!(reread(&out), locked.protection);
    let other = protected(ProtectionEdit::Comments, Some("RIPEMD-160"));
    let out = patch(&word_settings(""), &other).expect("patched");
    assert!(out.contains("w:algorithmName=\"RIPEMD-160\""), "{out}");
}
