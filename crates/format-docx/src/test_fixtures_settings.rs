//! Issue #354 — `word/settings.xml` toggles the editor reads: a document
//! Word saved with Track Changes on (`<w:trackRevisions/>`) and one laid
//! out with mirrored margins (`<w:mirrorMargins/>`, Multiple pages:
//! "Mirror margins" in Word's Page Setup), plus the bound document of issue
//! #610 (`w:gutter`, `<w:gutterAtTop/>`). Hand-written OOXML in Word's own
//! shape (A4, the settings children Word writes, in its order); the
//! sources of `tools/roundtrip`'s `track_revisions.docx` /
//! `mirror_margins.docx`, the engine-wasm pins and the
//! `settings-toggles.spec.ts` e2e.
//!
//! Issue #639 — and `<w:defaultTabStop>`: a document with a quarter-inch tab
//! grid (`default_tab_stop.docx`), and the tab test page whose positions
//! were read off Word's own print rendering ([`word_tabs_docx`]).

use super::{SETTINGS_REL, W_NS, rels, zip_entries};

/// The paragraphs of [`track_revisions_docx`].
pub const TRACK_REVISIONS_TEXTS: [&str; 2] = [
    "Track Changes was on when this document was saved.",
    "Typing here is recorded as an insertion.",
];

/// The paragraphs of [`mirror_margins_docx`], one per page (the second
/// and third open with `<w:pageBreakBefore/>`).
pub const MIRROR_MARGINS_TEXTS: [&str; 3] = [
    "Page one is odd: its inside margin is on the left.",
    "Page two is even: its inside margin is on the right.",
    "Page three is odd again.",
];

/// [`mirror_margins_docx`]'s `<w:pgMar>`: a 2-inch inside margin (`w:left`)
/// and a half-inch outside one (`w:right`), so the swap is unmistakable.
pub const MIRROR_LEFT_TWIPS: i32 = 2880;
pub const MIRROR_RIGHT_TWIPS: i32 = 720;

/// The settings part Word 2016 writes for a fresh document, with `extra`
/// (whole elements) spliced in at their CT_Settings rank: `before_proof`
/// right after `<w:zoom>` (where `w:mirrorMargins` belongs), `after_proof`
/// right after `<w:proofState>` (where `w:trackRevisions` belongs).
/// `tab_grid`: `<w:defaultTabStop>`, twips (Word writes 720).
pub(super) fn word_settings(before_proof: &str, after_proof: &str, tab_grid: u32) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n\
         <w:settings xmlns:w=\"{W_NS}\" \
         xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\" \
         xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\" \
         mc:Ignorable=\"w14\">\
         <w:zoom w:percent=\"100\"/>{before_proof}\
         <w:proofState w:spelling=\"clean\" w:grammar=\"clean\"/>{after_proof}\
         <w:defaultTabStop w:val=\"{tab_grid}\"/>\
         <w:characterSpacingControl w:val=\"doNotCompress\"/>\
         <w:compat><w:compatSetting w:name=\"compatibilityMode\" \
         w:uri=\"http://schemas.microsoft.com/office/word\" w:val=\"15\"/></w:compat>\
         <w:rsids><w:rsidRoot w:val=\"00354A0B\"/><w:rsid w:val=\"00354A0B\"/></w:rsids>\
         <w:themeFontLang w:val=\"en-US\"/>\
         <w:decimalSymbol w:val=\".\"/><w:listSeparator w:val=\",\"/>\
         <w14:docId w14:val=\"3540354A\"/></w:settings>"
    )
}

/// A package around `body` (block content) and `sect_pr` (the trailing
/// `<w:sectPr>`), carrying `settings` as `word/settings.xml` — related and
/// declared the way Word writes it.
pub(super) fn package_with_settings(body: &str, sect_pr: &str, settings: &str) -> Vec<u8> {
    let styles = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:styles xmlns:w=\"{W_NS}\"><w:docDefaults><w:rPrDefault><w:rPr>\
         <w:sz w:val=\"22\"/><w:szCs w:val=\"22\"/></w:rPr></w:rPrDefault>\
         </w:docDefaults></w:styles>"
    );
    package_with_settings_and_styles(body, sect_pr, settings, &styles)
}

/// [`package_with_settings`] with `styles` as `word/styles.xml`.
pub(super) fn package_with_settings_and_styles(
    body: &str,
    sect_pr: &str,
    settings: &str,
    styles: &str,
) -> Vec<u8> {
    let document = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n\
         <w:document xmlns:w=\"{W_NS}\"><w:body>{body}{sect_pr}</w:body></w:document>"
    );
    let content_types = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\
<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
<Default Extension=\"xml\" ContentType=\"application/xml\"/>\
<Override PartName=\"/word/document.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml\"/>\
<Override PartName=\"/word/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml\"/>\
<Override PartName=\"/word/settings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml\"/>\
</Types>";
    let dot_rels = rels(&[(
        "rId1",
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument",
        "word/document.xml",
    )]);
    let doc_rels = rels(&[
        (
            "rId1",
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            "styles.xml",
        ),
        ("rId2", SETTINGS_REL, "settings.xml"),
    ]);
    zip_entries(vec![
        ("[Content_Types].xml", content_types.as_bytes()),
        ("_rels/.rels", dot_rels.as_bytes()),
        ("word/document.xml", document.as_bytes()),
        ("word/styles.xml", styles.as_bytes()),
        ("word/_rels/document.xml.rels", doc_rels.as_bytes()),
        ("word/settings.xml", settings.as_bytes()),
    ])
}

fn text_para(ppr: &str, text: &str) -> String {
    format!("<w:p>{ppr}<w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
}

/// The stock A4, 1-inch-margin `<w:sectPr>` Word writes.
pub(super) const A4_SECT_PR: &str = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
<w:pgMar w:top=\"1440\" w:right=\"1440\" w:bottom=\"1440\" w:left=\"1440\" \
w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/></w:sectPr>";

/// The settings part of [`track_revisions_docx`] (the e2e and the
/// roundtrip step compare saved parts against it).
pub fn track_revisions_settings_xml() -> String {
    word_settings("", "<w:trackRevisions/>", 720)
}

/// Issue #354 — a document saved by Word with Track Changes on: opens
/// with review mode on; typing records `<w:ins>`.
pub fn track_revisions_docx() -> Vec<u8> {
    let body: String = TRACK_REVISIONS_TEXTS
        .iter()
        .map(|t| text_para("", t))
        .collect();
    package_with_settings(&body, A4_SECT_PR, &track_revisions_settings_xml())
}

/// Issue #354 — three pages (A4) with a 2-inch `w:left` and a half-inch
/// `w:right` margin under `<w:mirrorMargins/>`: page 2's text starts half
/// an inch from the left edge, pages 1 and 3 two inches.
pub fn mirror_margins_docx() -> Vec<u8> {
    let [a, b, c] = MIRROR_MARGINS_TEXTS;
    let next_page = "<w:pPr><w:pageBreakBefore/></w:pPr>";
    let body = format!(
        "{}{}{}",
        text_para("", a),
        text_para(next_page, b),
        text_para(next_page, c)
    );
    let sect_pr = format!(
        "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
         <w:pgMar w:top=\"1440\" w:right=\"{MIRROR_RIGHT_TWIPS}\" w:bottom=\"1440\" \
         w:left=\"{MIRROR_LEFT_TWIPS}\" w:header=\"720\" w:footer=\"720\" w:gutter=\"0\"/>\
         </w:sectPr>"
    );
    package_with_settings(
        &body,
        &sect_pr,
        &word_settings("<w:mirrorMargins/>", "", 720),
    )
}

/// Issue #639 — [`default_tab_stop_docx`]'s `<w:defaultTabStop>`, twips: a
/// quarter inch.
pub const TAB_GRID_TWIPS: u32 = 360;

/// The paragraphs of [`default_tab_stop_docx`]: tabs on the document's grid,
/// and a hanging label whose indent is not on it.
pub const TAB_GRID_TEXTS: [&str; 2] = ["\tone\ttwo\t\tthree", "1.\tHanging"];

/// Issues #639 / #807 — a document whose automatic tab stops are a quarter
/// inch apart. Its second paragraph hangs a label out by a third of an inch
/// (480 twips), off the grid.
pub fn default_tab_stop_docx() -> Vec<u8> {
    let [grid, hanging] = TAB_GRID_TEXTS;
    let body = format!(
        "{}{}",
        tabbed_para("", "", grid),
        tabbed_para("<w:ind w:left=\"480\" w:hanging=\"480\"/>", "", hanging),
    );
    package_with_settings(&body, A4_SECT_PR, &word_settings("", "", TAB_GRID_TWIPS))
}

/// A paragraph of runs with the properties `rpr`: every U+0009 of `text` a
/// `<w:tab/>` run of its own, as Word splits them.
pub(super) fn tabbed_para(ppr: &str, rpr: &str, text: &str) -> String {
    let runs: Vec<String> = text
        .split('\t')
        .map(|t| match t {
            "" => String::new(),
            t => format!("<w:r>{rpr}<w:t xml:space=\"preserve\">{t}</w:t></w:r>"),
        })
        .collect();
    let ppr = match ppr {
        "" => String::new(),
        ppr => format!("<w:pPr>{ppr}</w:pPr>"),
    };
    format!(
        "<w:p>{ppr}{}</w:p>",
        runs.join(&format!("<w:r>{rpr}<w:tab/></w:r>"))
    )
}

/// Issues #639 / #807 / #808 — [`word_tabs_docx`]'s `<w:defaultTabStop>`,
/// twips, and the width between its margins (A4, 1200 twips each side).
pub const WORD_TABS_GRID_TWIPS: u32 = 1000;
pub const WORD_TABS_TEXT_WIDTH_TWIPS: i32 = 9506;

/// The paragraphs of [`word_tabs_docx`]: `<w:pPr>` content and text. The
/// ones with `<w:bidi/>` are right-to-left.
pub const WORD_TABS: [(&str, &str); 21] = [
    ("", "1a\tb\tc\td default grid"),
    (
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"2500\"/></w:tabs><w:ind w:firstLine=\"700\"/>",
        "2a\tfirst line 700 in, left stop 2500",
    ),
    (
        "<w:ind w:left=\"1400\" w:hanging=\"700\"/>",
        "3a\thanging 700 at 1400: the tab goes to 1400? and this text wraps to a second \
         line that starts at the indent of the paragraph, 1400 twips",
    ),
    (
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"1500\"/></w:tabs>\
         <w:ind w:left=\"2200\" w:hanging=\"1400\"/>",
        "4a\tb\thanging 1400 at 2200, own stop at 1500",
    ),
    (
        "<w:ind w:left=\"1400\" w:hanging=\"700\"/>",
        "5 long first word\thanging 700 at 1400 but the text passes 1400",
    ),
    (
        "<w:tabs><w:tab w:val=\"right\" w:pos=\"9000\" w:leader=\"dot\"/></w:tabs>",
        "6 left\tright stop at 9000 with dots",
    ),
    (
        "<w:tabs><w:tab w:val=\"right\" w:pos=\"9000\" w:leader=\"dot\"/></w:tabs>",
        "7 left\tright stop at 9000 and then a text that is far too long to fit in front of \
         the stop so that it has to wrap somewhere, where?",
    ),
    (
        "<w:tabs><w:tab w:val=\"center\" w:pos=\"4500\"/>\
         <w:tab w:val=\"right\" w:pos=\"9000\" w:leader=\"hyphen\"/></w:tabs>",
        "8 left\tcentred at 4500\tright 9000",
    ),
    (
        "<w:tabs><w:tab w:val=\"decimal\" w:pos=\"3000\"/></w:tabs>",
        "9\t12.5",
    ),
    (
        "<w:tabs><w:tab w:val=\"decimal\" w:pos=\"3000\"/></w:tabs>",
        "9\t1234.56 decimal at 3000",
    ),
    (
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"10500\"/></w:tabs>",
        "10\tstop beyond the right margin (10500)",
    ),
    (
        "<w:tabs><w:tab w:val=\"right\" w:pos=\"9000\" w:leader=\"dot\"/></w:tabs>\
         <w:ind w:right=\"2000\"/>",
        "11 right indent 2000\tright stop at 9000 outside the indent",
    ),
    (
        "",
        "12 a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a a \
         a a a a a a\ttab near the end of the line",
    ),
    (
        "<w:tabs><w:tab w:val=\"bar\" w:pos=\"5000\"/>\
         <w:tab w:val=\"left\" w:pos=\"6000\"/></w:tabs>",
        "13 bar stop at 5000\ttext",
    ),
    (
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"4000\"/></w:tabs><w:jc w:val=\"both\"/>",
        "14 justified line with a\ttab in it and then enough text to make this line wrap so \
         that it is justified up to its right edge, really",
    ),
    (
        "<w:jc w:val=\"center\"/>",
        "15 centred\tparagraph with a tab",
    ),
    ("<w:bidi/>", "أ\tب\tج الشبكة"),
    (
        "<w:tabs><w:tab w:val=\"left\" w:pos=\"2500\"/></w:tabs><w:bidi/>",
        "محطة يسار\tعند 2500",
    ),
    (
        "<w:tabs><w:tab w:val=\"right\" w:pos=\"9000\" w:leader=\"dot\"/></w:tabs><w:bidi/>",
        "محطة يمين\tعند 9000",
    ),
    (
        "<w:tabs><w:tab w:val=\"center\" w:pos=\"4500\"/></w:tabs><w:bidi/>",
        "الوسط\tعند 4500",
    ),
    (
        "<w:bidi/><w:ind w:left=\"1400\" w:hanging=\"700\"/>",
        "أ\tمعلقة 700 عند 1400 نص طويل يلتف إلى سطر ثان حتى نرى أين يبدأ السطر الثاني \
         من هذه الفقرة في الصفحة الآن",
    ),
];

/// Issues #639 / #807 / #808 — a page of tab stops of every kind in Arial
/// 10 pt (Liberation Sans has its advances), left-to-right and
/// right-to-left, whose print rendering by Word (Word for the web's Reading
/// View, 2026-12-24) the engine test `tabs_stand_where_word_puts_them`
/// carries the positions of.
pub fn word_tabs_docx() -> Vec<u8> {
    const FONT: &str = "<w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:cs=\"Arial\"/>\
                        <w:sz w:val=\"20\"/><w:szCs w:val=\"20\"/>";
    let body: String = WORD_TABS
        .iter()
        .map(|(ppr, text)| {
            let rtl = if ppr.contains("<w:bidi/>") {
                "<w:rtl/>"
            } else {
                ""
            };
            tabbed_para(ppr, &format!("<w:rPr>{FONT}{rtl}</w:rPr>"), text)
        })
        .collect();
    let sect_pr = "<w:sectPr><w:pgSz w:w=\"11906\" w:h=\"16838\"/>\
                   <w:pgMar w:top=\"1200\" w:right=\"1200\" w:bottom=\"1200\" w:left=\"1200\" \
                   w:header=\"500\" w:footer=\"500\" w:gutter=\"0\"/></w:sectPr>";
    package_with_settings(&body, sect_pr, &word_settings("", "", WORD_TABS_GRID_TWIPS))
}

/// The paragraphs of [`gutter_docx`], one per page. Short words only, so a
/// full line ends within a word of the edge of its text area.
pub const GUTTER_TEXTS: [&str; 3] = [
    "One: a sheet bound along one edge needs room for the binding there, so \
the text of a page is set in from that edge by the margin and by the gutter, \
and only by the margin from the other one.",
    "Two: turn the sheet and the bound edge is on the other side of the \
text, so the page on the back is set in from the right by the margin and by \
the gutter, and only by the margin from the left.",
    "Three: the next sheet starts over with its bound edge on the left.",
];

/// [`gutter_docx`]'s `<w:pgMar>`: 1 in margins and a half-inch gutter on a
/// Letter page, i.e. 6 in of text.
pub const GUTTER_TWIPS: i32 = 720;
pub const GUTTER_MARGIN_TWIPS: i32 = 1440;

/// Issue #610 — three Letter pages with a binding gutter, as Word saves
/// them: under `<w:mirrorMargins/>` (`mirror`) the gutter is on the inside
/// edge — left on pages 1 and 3, right on page 2; `<w:gutterAtTop/>`
/// (`at_top`) puts it above the text, unless the margins are mirrored.
pub fn gutter_docx(mirror: bool, at_top: bool) -> Vec<u8> {
    let next_page = "<w:pPr><w:pageBreakBefore/></w:pPr>";
    let body: String = GUTTER_TEXTS
        .iter()
        .enumerate()
        .map(|(i, t)| text_para(if i == 0 { "" } else { next_page }, t))
        .collect();
    let m = GUTTER_MARGIN_TWIPS;
    let sect_pr = format!(
        "<w:sectPr><w:pgSz w:w=\"12240\" w:h=\"15840\"/>\
         <w:pgMar w:top=\"{m}\" w:right=\"{m}\" w:bottom=\"{m}\" w:left=\"{m}\" \
         w:header=\"720\" w:footer=\"720\" w:gutter=\"{GUTTER_TWIPS}\"/>\
         <w:cols w:space=\"720\"/><w:docGrid w:linePitch=\"360\"/></w:sectPr>"
    );
    let mut toggles = String::new();
    if mirror {
        toggles.push_str("<w:mirrorMargins/>");
    }
    if at_top {
        toggles.push_str("<w:gutterAtTop/>");
    }
    package_with_settings(&body, &sect_pr, &word_settings(&toggles, "", 720))
}

/// Issues #603 / #256 / #876 — `body` (block content) and the trailing
/// `sect_pr` under Word's settings part with `toggles` (whole elements that
/// belong right after `<w:zoom>`, e.g. `<w:mirrorMargins/>`) and `compat`
/// (`<w:compat>` children).
pub fn settings_docx(body: &str, sect_pr: &str, toggles: &str, compat: &str) -> Vec<u8> {
    let settings =
        word_settings(toggles, "", 720).replace("<w:compat>", &format!("<w:compat>{compat}"));
    package_with_settings(body, sect_pr, &settings)
}
