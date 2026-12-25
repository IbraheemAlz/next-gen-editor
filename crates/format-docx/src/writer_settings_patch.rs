//! Issue #354 — the `word/settings.xml` toggles the engine owns, written
//! back by a surgical edit of the source part.
//!
//! The part rides the package passthrough byte-identical (zoom,
//! proofState, compat, rsids, … are never modelled). The writer owns
//! the on/off settings of [`TOGGLES`]: `<w:evenAndOddHeaders/>` (issue #74,
//! the `SetEvenOddHeaders` command), `<w:trackRevisions/>` (the engine's
//! review mode, stamped onto the saved tree), `<w:mirrorMargins/>` (issue
//! #610, `SetPageSetup`), `<w:displayBackgroundShape/>` (issue #860,
//! `SetPageColor`) and `<w:autoHyphenation/>` (issue #1215,
//! `SetAutoHyphenation`); and `<w:documentProtection>` (issue #447,
//! [`protection_xml`]: `StopProtection` takes it out, `ProtectDocument` puts
//! one in). Each is compared with what the ONE
//! settings parse ([`crate::parts::settings::parse_settings_xml`]) reads
//! from the source part:
//!
//! - equal → nothing is touched, whatever spelling the source used
//!   (`w:val="1"`, a paired tag): an unchanged flag keeps the part
//!   byte-identical, so does a toggle turned on and off again;
//! - turned ON → every source occurrence (an off spelling) is removed and
//!   the bare `<w:name/>` is inserted at its CT_Settings rank (ECMA-376
//!   Part 1 §17.15.1.78): after the last top-level child the schema puts
//!   before it, else right after the root start tag;
//! - turned OFF → every occurrence is removed (`w:val="0"` would also do,
//!   Word drops the element).
//!
//! How the notes are numbered (`<w:footnotePr>` / `<w:endnotePr>`, issue
//! #1339) goes by the same comparison, child by child. The separators this
//! save adds to a notes part are named there too, or Word draws its own (issue
//! #1263); one the file brought along and does not name stays without a name.
//!
//! A package without a settings part gets one ([`build_settings_xml`])
//! only when the document has something to say in it: a toggle that is on,
//! a tab grid of its own (`<w:defaultTabStop>`, issue #639), the Word
//! version it is laid out by (`compatibilityMode`, issue #1001: every
//! document made in the editor names one), what an imported `.doc` sets
//! (issues #873 / #1083); the writer adds its content-type override and document
//! relationship the way it adds every other part it mints.

use super::part_edit::{Child, Edit, scan};
use crate::parts::footnotes::note_pr_children;
use crate::parts::settings::{SettingsPart, parse_settings_xml};
use engine::{DocumentProtection, DocumentSettings, NoteProps};

/// CT_Settings' child sequence (ECMA-376 Part 1 §17.15.1.78), qualified
/// with the prefixes the reader canonicalises to (issue #394). A child not
/// listed (the `w14:` / `w15:` / `w16*:` extensions Word appends, an
/// `mc:AlternateContent`) has no rank: it never anchors an insertion.
const SETTINGS_CHILD_ORDER: &[&[u8]] = &[
    b"w:writeProtection",
    b"w:view",
    b"w:zoom",
    b"w:removePersonalInformation",
    b"w:removeDateAndTime",
    b"w:doNotDisplayPageBoundaries",
    b"w:displayBackgroundShape",
    b"w:printPostScriptOverText",
    b"w:printFractionalCharacterWidth",
    b"w:printFormsData",
    b"w:embedTrueTypeFonts",
    b"w:embedSystemFonts",
    b"w:saveSubsetFonts",
    b"w:saveFormsData",
    b"w:mirrorMargins",
    b"w:alignBordersAndEdges",
    b"w:bordersDoNotSurroundHeader",
    b"w:bordersDoNotSurroundFooter",
    b"w:gutterAtTop",
    b"w:hideSpellingErrors",
    b"w:hideGrammaticalErrors",
    b"w:activeWritingStyle",
    b"w:proofState",
    b"w:formsDesign",
    b"w:attachedTemplate",
    b"w:linkStyles",
    b"w:stylePaneFormatFilter",
    b"w:stylePaneSortMethod",
    b"w:documentType",
    b"w:mailMerge",
    b"w:revisionView",
    b"w:trackRevisions",
    b"w:doNotTrackMoves",
    b"w:doNotTrackFormatting",
    b"w:documentProtection",
    b"w:autoFormatOverride",
    b"w:styleLockTheme",
    b"w:styleLockQFSet",
    b"w:defaultTabStop",
    b"w:autoHyphenation",
    b"w:consecutiveHyphenLimit",
    b"w:hyphenationZone",
    b"w:doNotHyphenateCaps",
    b"w:showEnvelope",
    b"w:summaryLength",
    b"w:clickAndTypeStyle",
    b"w:defaultTableStyle",
    b"w:evenAndOddHeaders",
    b"w:bookFoldRevPrinting",
    b"w:bookFoldPrinting",
    b"w:bookFoldPrintingSheets",
    b"w:drawingGridHorizontalSpacing",
    b"w:drawingGridVerticalSpacing",
    b"w:displayHorizontalDrawingGridEvery",
    b"w:displayVerticalDrawingGridEvery",
    b"w:doNotUseMarginsForDrawingGridOrigin",
    b"w:drawingGridHorizontalOrigin",
    b"w:drawingGridVerticalOrigin",
    b"w:doNotShadeFormData",
    b"w:noPunctuationKerning",
    b"w:characterSpacingControl",
    b"w:printTwoOnOne",
    b"w:strictFirstAndLastChars",
    b"w:noLineBreaksAfter",
    b"w:noLineBreaksBefore",
    b"w:savePreviewPicture",
    b"w:doNotValidateAgainstSchema",
    b"w:saveInvalidXml",
    b"w:ignoreMixedContent",
    b"w:alwaysShowPlaceholderText",
    b"w:doNotDemarcateInvalidXml",
    b"w:saveXmlDataOnly",
    b"w:useXSLTWhenSaving",
    b"w:saveThroughXslt",
    b"w:showXMLTags",
    b"w:alwaysMergeEmptyNamespace",
    b"w:updateFields",
    b"w:hdrShapeDefaults",
    b"w:footnotePr",
    b"w:endnotePr",
    b"w:compat",
    b"w:docVars",
    b"w:rsids",
    b"m:mathPr",
    b"w:attachedSchema",
    b"w:themeFontLang",
    b"w:clrSchemeMapping",
    b"w:doNotIncludeSubdocsInStats",
    b"w:doNotAutoCompressPictures",
    b"w:forceUpgrade",
    b"w:captions",
    b"w:readModeInkLockDown",
    b"w:smartTagType",
    b"sl:schemaLibrary",
    b"w:shapeDefaults",
    b"w:doNotEmbedSmartTags",
    b"w:decimalSymbol",
    b"w:listSeparator",
];

/// The schema rank of a top-level settings child, `None` when unlisted.
fn rank(qname: &[u8]) -> Option<usize> {
    SETTINGS_CHILD_ORDER.iter().position(|n| *n == qname)
}

/// One toggle the writer owns: its element, the live value and the value
/// the source part reads as.
struct Toggle {
    qname: &'static str,
    live: fn(&DocumentSettings) -> bool,
    source: fn(&SettingsPart) -> bool,
}

/// Every toggle the writer owns, in schema order.
const TOGGLES: [Toggle; 5] = [
    Toggle {
        qname: "w:displayBackgroundShape",
        live: |s| s.display_background,
        source: |s| s.display_background,
    },
    Toggle {
        qname: "w:mirrorMargins",
        live: |s| s.mirror_margins,
        source: |s| s.mirror_margins,
    },
    Toggle {
        qname: "w:trackRevisions",
        live: |s| s.track_revisions,
        source: |s| s.track_revisions,
    },
    Toggle {
        qname: "w:autoHyphenation",
        live: |s| s.auto_hyphenation,
        source: |s| s.auto_hyphenation,
    },
    Toggle {
        qname: "w:evenAndOddHeaders",
        live: |s| s.even_and_odd_headers,
        source: |s| s.even_and_odd_headers,
    },
];

/// The elements that say how the footnotes and the endnotes are numbered.
const NOTE_PROPS: [&str; 2] = ["w:footnotePr", "w:endnotePr"];

/// The elements of `<w:footnotePr>` / `<w:endnotePr>` (`qname`) that name the
/// separators `ids`: the last ones in it.
fn separator_names(qname: &str, ids: &[i32]) -> String {
    let story = qname.trim_end_matches("Pr");
    let named = ids.iter().map(|id| format!("<{story} w:id=\"{id}\"/>"));
    named.collect()
}

/// The `<w:footnotePr>` / `<w:endnotePr>` element `xml`, which reads as
/// `source`, made to say `live`, with `names` ([`separator_names`]) at its end.
fn patch_note_pr(
    xml: &[u8],
    qname: &str,
    source: &NoteProps,
    live: &NoteProps,
    names: String,
) -> Option<String> {
    let layout = scan(xml, qname.as_bytes())?;
    let place = |child: &Child| match child.qname.as_slice() {
        b"w:pos" => 0,
        b"w:numFmt" | b"mc:AlternateContent" => 1,
        b"w:numStart" => 2,
        b"w:numRestart" => 3,
        _ => 4,
    };
    let mut edits = Vec::new();
    let (source, live) = (note_pr_children(source), note_pr_children(live));
    for (n, (was, is)) in source.iter().zip(live).enumerate() {
        if *was != is {
            let before = layout.children.iter().rposition(|c| place(c) < n);
            edits.push(layout.insert_after(before, is));
            let old = layout.children.iter().filter(|c| place(c) == n);
            edits.extend(old.map(|c| Edit::replace(c, String::new())));
        }
    }
    if !names.is_empty() {
        edits.push(layout.insert_after(layout.children.len().checked_sub(1), names));
    }
    String::from_utf8(layout.apply(xml, edits)?).ok()
}

/// Issue #354 — the patched `settings.xml` for the live `settings`, the
/// live `notes` and the `separators` this save adds (the footnotes', then the
/// endnotes'), or
/// `None` when every owned setting still reads as the source part says
/// (the passthrough keeps the bytes) or the part cannot be patched (it
/// is then kept as it is — the reader saw the same unreadable part).
pub(super) fn patch_settings_xml(
    xml: &[u8],
    settings: &DocumentSettings,
    notes: [&NoteProps; 2],
    separators: [&[i32]; 2],
) -> Option<Vec<u8>> {
    let source = parse_settings_xml(xml).ok()?;
    /* What stands in the part from now on: an element, or nothing. */
    let mut changed: Vec<(&str, Option<String>)> = TOGGLES
        .iter()
        .filter_map(|t| {
            let live = (t.live)(settings);
            let element = live.then(|| format!("<{}/>", t.qname));
            (live != (t.source)(&source)).then_some((t.qname, element))
        })
        .collect();
    if settings.protection != source.protection {
        let strict = xml.windows(STRICT.len()).any(|w| w == STRICT);
        let element = settings.protection.as_ref();
        changed.push((PROTECTION, element.map(|p| protection_xml(p, strict))));
    }
    /* What goes in at one place goes in in the order of the schema. */
    engine::sort::by_key(&mut changed, |(qname, _)| rank(qname.as_bytes()));
    let sources = [&source.footnote_props, &source.endnote_props];
    let named = [&source.footnote_separators, &source.endnote_separators];
    let unnamed = [0, 1].map(|kind| {
        let ids = separators[kind].iter().copied();
        let ids: Vec<i32> = ids.filter(|id| !named[kind].contains(id)).collect();
        separator_names(NOTE_PROPS[kind], &ids)
    });
    if changed.is_empty() && notes == sources && unnamed.iter().all(String::is_empty) {
        return None;
    }
    let layout = scan(xml, b"w:settings")?;
    let insert = |qname: &str, element: String| {
        /* After the last child the schema ranks before this one. */
        let own = rank(qname.as_bytes()).unwrap_or(0);
        let before = layout
            .children
            .iter()
            .rposition(|c| rank(&c.qname).is_some_and(|r| r < own));
        layout.insert_after(before, element)
    };
    let mut edits: Vec<Edit> = Vec::new();
    for (qname, element) in changed {
        /* Every source occurrence goes (an off spelling when turning on). */
        edits.extend(
            layout
                .children
                .iter()
                .filter(|c| c.qname == qname.as_bytes())
                .map(|c| Edit::replace(c, String::new())),
        );
        edits.extend(element.map(|element| insert(qname, element)));
    }
    for (kind, names) in unnamed.into_iter().enumerate() {
        let (qname, live, source) = (NOTE_PROPS[kind], notes[kind], sources[kind]);
        if live == source && names.is_empty() {
            continue;
        }
        /* Of several the reader takes the last. */
        let mut children = layout.children.iter();
        edits.push(match children.rfind(|c| c.qname == qname.as_bytes()) {
            Some(child) => {
                let element = xml.get(child.start..child.end)?;
                Edit::replace(child, patch_note_pr(element, qname, source, live, names)?)
            }
            None => insert(qname, note_pr(qname, live, &names)),
        });
    }
    layout.apply(xml, edits)
}

/// A `<w:footnotePr>` / `<w:endnotePr>` of the settings; empty when it has
/// nothing to say.
fn note_pr(qname: &str, props: &NoteProps, names: &str) -> String {
    if names.is_empty() && props.is_empty() {
        return String::new();
    }
    let children = note_pr_children(props).concat();
    format!("<{qname}>{children}{names}</{qname}>")
}

const PROTECTION: &str = "w:documentProtection";

/// The namespace of a part in ISO 29500 Strict.
const STRICT: &[u8] = b"http://purl.oclc.org/ooxml/wordprocessingml/main";

/// Issue #447 — `<w:documentProtection>` as Word writes it. The attributes of
/// a password have two spellings (ECMA-376 Part 1 §17.15.1.29, Part 4
/// §14.7.1): Word's files have the older one, which names the hash by a
/// number; `strict` files do not know it, nor does it name every hash.
fn protection_xml(protection: &DocumentProtection, strict: bool) -> String {
    let mut xml = format!("<{PROTECTION}");
    let mut attr = |name: &str, value: &str| {
        xml.push_str(&format!(" w:{name}=\""));
        super::push_escaped_attr(value, &mut xml);
        xml.push('"');
    };
    if let Some(edit) = protection.edit {
        attr("edit", edit.as_ooxml());
    }
    attr(
        "enforcement",
        if protection.enforcement { "1" } else { "0" },
    );
    if let Some(hash) = protection.hash.as_deref() {
        let algorithm = protection.algorithm.as_deref().unwrap_or_default();
        let salt = protection.salt.as_deref().unwrap_or_default();
        let rounds = protection.spin_count.unwrap_or(0).to_string();
        let sid = engine::protection::crypt_algorithm_sid(algorithm);
        match sid.filter(|_| !strict) {
            Some(sid) => {
                let provider = if sid < 12 { "rsaFull" } else { "rsaAES" };
                attr("cryptProviderType", provider);
                attr("cryptAlgorithmClass", "hash");
                attr("cryptAlgorithmType", "typeAny");
                attr("cryptAlgorithmSid", &sid.to_string());
                attr("cryptSpinCount", &rounds);
                attr("hash", hash);
                attr("salt", salt);
            }
            None => {
                attr("algorithmName", algorithm);
                attr("hashValue", hash);
                attr("saltValue", salt);
                attr("spinCount", &rounds);
            }
        }
    }
    xml.push_str("/>");
    xml
}

/// Issue #354 — a minimal `settings.xml` for a package that has none,
/// carrying every owned toggle that is on and every other setting the tree
/// holds: its protection (issue #447), what the document's tab stops go by (its own `<w:defaultTabStop>`
/// and `<w:decimalSymbol>`, issues #639 / #881), its hyphenation, how it
/// numbers its notes (`notes`: the footnotes', then the endnotes'), the
/// `separators` this save gives them and what it is laid out by (issue #1001: one that names no mode opens in Word as a
/// Word 2007 document). So a document whose package was lost in a crash
/// recovery, or that never had one (an imported `.doc`, issue #873), is saved
/// as it lays out. In schema order; `None` when there is nothing to say (no
/// part is minted). Transitional spelling: the caller maps it to the write's
/// namespace family.
pub(super) fn build_settings_xml(
    settings: &DocumentSettings,
    notes: [&NoteProps; 2],
    separators: [&[i32]; 2],
) -> Option<String> {
    let mut children: Vec<(&str, String)> = TOGGLES
        .iter()
        .filter(|t| (t.live)(settings))
        .map(|t| (t.qname, format!("<{}/>", t.qname)))
        .collect();
    for (qname, on) in [
        ("w:gutterAtTop", settings.gutter_at_top),
        ("w:doNotHyphenateCaps", settings.do_not_hyphenate_caps),
    ] {
        if on {
            children.push((qname, format!("<{qname}/>")));
        }
    }
    for (qname, val) in [
        ("w:defaultTabStop", settings.default_tab_stop),
        ("w:hyphenationZone", settings.hyphenation_zone),
        (
            "w:consecutiveHyphenLimit",
            settings.consecutive_hyphen_limit,
        ),
    ] {
        if let Some(val) = val {
            children.push((qname, format!("<{qname} w:val=\"{val}\"/>")));
        }
    }
    if let Some(protection) = &settings.protection {
        children.push((PROTECTION, protection_xml(protection, false)));
    }
    if let Some(sign) = settings.decimal_symbol {
        let qname = "w:decimalSymbol";
        let mut val = String::new();
        super::push_escaped_attr(&sign.to_string(), &mut val);
        children.push((qname, format!("<{qname} w:val=\"{val}\"/>")));
    }
    for (kind, qname) in NOTE_PROPS.into_iter().enumerate() {
        let names = separator_names(qname, separators[kind]);
        let xml = note_pr(qname, notes[kind], &names);
        children.extend((!xml.is_empty()).then_some((qname, xml)));
    }
    let compat = compat_children(settings);
    if !compat.is_empty() {
        children.push(("w:compat", format!("<w:compat>{compat}</w:compat>")));
    }
    engine::sort::by_key(&mut children, |(qname, _)| rank(qname.as_bytes()));
    (!children.is_empty()).then(|| {
        let children: String = children.into_iter().map(|(_, xml)| xml).collect();
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
             <w:settings xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\">\
             {children}</w:settings>"
        )
    })
}

/// The children of `<w:compat>`, in the order CT_Compat (ECMA-376 Part 1
/// §17.15.3) has them.
fn compat_children(settings: &DocumentSettings) -> String {
    let mut out = String::new();
    if settings.ul_trail_space {
        out.push_str("<w:ulTrailSpace/>");
    }
    if settings.do_not_expand_shift_return {
        out.push_str("<w:doNotExpandShiftReturn/>");
    }
    if settings.no_html_auto_spacing {
        out.push_str("<w:doNotUseHTMLParagraphAutoSpacing/>");
    }
    if let Some(mode) = settings.compatibility_mode {
        out.push_str(&format!(
            "<w:compatSetting w:name=\"compatibilityMode\" \
             w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"{mode}\"/>"
        ));
    }
    out
}

#[cfg(test)]
#[path = "writer_settings_patch_tests.rs"]
mod tests;
