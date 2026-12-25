//! PDF export — translates the layout box tree into a single-page PDF with the
//! shaped glyphs placed at absolute positions and the fonts embedded.
//!
//! Each used face goes into the PDF as a `Type0` / `CIDFontType2` font with
//! `Identity-H` encoding, so the shaped glyphs map straight into the content
//! stream — no re-encoding through a character map, and Arabic shaping is
//! preserved exactly. A face with CFF outlines (an `OTTO` `.otf`, issue
//! #361) becomes a `CIDFontType0` instead, its bare CFF program in a
//! `FontFile3 /Subtype /CIDFontType0C` stream.
//!
//! Coordinate spaces differ. The layout engine puts its origin at the page
//! top-left with y growing **down**; PDF user space puts its origin at the
//! bottom-left with y growing **up**. Every glyph's y is therefore inverted:
//! `pdf_y = page_height - layout_y`.
//!
//! # Font subsetting (issue #327)
//!
//! Every face is **subset** to the glyphs the document actually shows (the
//! `subsetter` crate; see `font_program`'s docs): a one-page document no
//! longer carries a multi-hundred-KB font file. The subset renumbers glyph
//! ids, so the content-stream codes, `/W`, `/ToUnicode` and the PDF/A-1b
//! `/CIDSet` all speak the subset's ids (CID == new GID under
//! `CIDToGIDMap /Identity`), and the font's names carry the six-letter
//! subset tag (`ABCDEF+name`, ISO 32000-1 §9.6.4) — deterministic, so
//! exports stay byte-stable. A face the subsetter rejects falls back to the
//! old full embedding, unchanged.
//!
//! # PDF/A-1b
//!
//! [`PdfProfile::A1b`] additionally emits what ISO 19005-1 level B requires for
//! archival conformance: a PDF 1.4 header, an `OutputIntent` referencing an
//! embedded sRGB ICC profile, an XMP metadata packet carrying the `pdfaid`
//! conformance keys, and a document `/ID`. Every font is embedded — as a
//! subset carrying the `/CIDSet` ISO 19005-1 §6.3.5 requires of CIDFont
//! subsets — which satisfies the font clauses. Strict /A-1**a** tagging
//! is out of scope — level B is a visual-reproduction guarantee only (the
//! tagged export is [`PdfProfile::Ua1`]).
//!
//! The ICC profile is **not** a vendored binary blob: `build.rs` synthesizes a
//! minimal valid sRGB v2 profile from plain Rust at build time and `lib.rs`
//! pulls it in from `OUT_DIR` with `include_bytes!`. Nothing binary lands in
//! the source tree, and the build stays hermetic — no network fetch.
//!
//! # PDF/A-2u
//!
//! [`PdfProfile::A2u`] targets ISO 19005-2 conformance level U: the same
//! sRGB `OutputIntent` + document `/ID` machinery as A-1b, a PDF 1.7 header
//! (PDF/A-2 is based on ISO 32000-1), and an XMP packet claiming
//! `pdfaid:part` 2 / `pdfaid:conformance` U. Level U's defining requirement —
//! every text string maps to Unicode — is carried by the `/ToUnicode` CMaps
//! every profile already emits. It is untagged; [`PdfProfile::Ua1`] is its
//! tagged (PDF/UA-1) twin.
//!
//! # PDF/X-3
//!
//! [`PdfProfile::X3`] targets PDF/X-3:2003 (ISO 15930-6): a PDF 1.4 header,
//! an `OutputIntent` with subtype `GTS_PDFX`, an Info dictionary carrying
//! `/Title`, `/GTS_PDFXVersion (PDF/X-3:2003)`, `/Trapped /False` and
//! creation/modification dates, a `/TrimBox` on every page (equal to the
//! MediaBox — this document model has no bleed, and X-3 forbids inventing a
//! BleedBox that lies), and a matching XMP packet. Honest deviations from a
//! strict print workflow:
//!
//! - The output condition is `Custom` with the synthesized sRGB ICC profile
//!   as `DestOutputProfile` — X-3 explicitly allows device-independent
//!   (ICC-characterized) data, but a real print shop would substitute a
//!   measured CMYK printing condition (e.g. FOGRA39).
//! - `/CreationDate`, `/ModDate` and the XMP dates are a **fixed, documented
//!   timestamp** (`X3_DATE_XMP`) so exports stay byte-deterministic
//!   (reproducible-build convention); they do not reflect wall-clock time.
//! - `/Title` is the document's `docProps/core.xml` title (issue #360),
//!   else a fixed string (`X3_TITLE`).
//!
//! # Images (issue #121)
//!
//! [`export_pdf_with_media`] embeds every image the layout places — inline
//! object glyphs in any story and picture floats from `PageBox::floats` —
//! as an image XObject drawn with one `cm` + `Do` into the exact layout
//! rect (y inverted like every glyph). Floats keep the scene's z-order:
//! the `behindDoc` group before any text, the in-front group last, each
//! sorted by `relativeHeight`. Each distinct media payload is written
//! once and shared by every page that references it. JPEG passes through
//! as `/DCTDecode` (dimensions from the SOF marker); PNG, GIF (first frame,
//! issue #189) and WebP (lossy + lossless, issue #189) are decoded in pure
//! Rust (`png` / `gif` / `image-webp`; the latter two behind the default
//! `gif` / `webp` features) and re-deflated. Transparency rule: plain
//! output and PDF/A-2u carry alpha as an `/SMask`; PDF/A-1b (which forbids
//! `/SMask`) and PDF/X-3:2003 (which forbids transparency) composite every
//! pixel onto opaque white instead. No per-image ICC profile is embedded —
//! samples are `DeviceRGB` / `DeviceGray` under the document's sRGB output
//! intent. A picture in the four inks of a printing house is `DeviceCMYK` in
//! plain output only, where no output intent forbids it; the other profiles
//! name the inks and how they look as `DeviceRGB` (`Inks`), its samples stay
//! as they are. EMF / WMF (and GIF / WebP with their feature off) and corrupt
//! or oversized images are skipped with a [`PdfWarning`].
//!
//! # Document semantics (issue #360)
//!
//! [`export_pdf_document`] takes a [`PdfSemantics`] side table — what the
//! document model knows that the box tree does not, indexed like
//! `para_texts` by `ParagraphBox::source_paragraph_id` — and writes:
//!
//! - **Outline.** One `/Outlines` item per heading paragraph (`Heading N`
//!   / outline level), nested by level, each `/Dest [page /XYZ left top
//!   0]` at the laid-out paragraph's top-left (zoom `0` = keep the
//!   viewer's), and `/PageMode /UseOutlines` — only when a heading exists.
//! - **Links.** One `/Link` annotation per laid-out line a hyperlink
//!   touches (a link wrapping over three lines is three annotations), its
//!   `/Rect` the union of the link's glyph boxes on that line (pen ×
//!   advance × line height — per glyph, so BiDi-reordered runs are
//!   covered). External targets get a `/URI` action (7-bit ASCII,
//!   percent-encoded; `javascript:` / `vbscript:` / `data:` are dropped —
//!   PDF/A forbids JavaScript), internal ones (`w:anchor`) a `/Dest` at the
//!   bookmarked paragraph's top-left; an unresolvable bookmark gets no
//!   annotation. Every link has `/Border [0 0 0]`, `/F 4` (Print — PDF/A
//!   requires it) and `/Contents` (the link text). PDF/X-3 writes none: a
//!   print-exchange file has no use for interactive annotations, and
//!   ISO 15930 restricts annotations inside the trim area.
//! - **Document information.** [`DocumentMetadata`] (the source package's
//!   `docProps/core.xml`) becomes an `/Info` dictionary — `/Title`,
//!   `/Author`, `/Subject`, `/Keywords` — and, in every conformant
//!   profile, the matching XMP `dc:title` / `dc:creator` /
//!   `dc:description` / `pdf:Keywords` (ISO 19005 requires every Info
//!   entry with an XMP analogue to agree with it). PDF/X-3's `/Title` is
//!   the real title when there is one. No core properties → no `/Info`
//!   (X-3 aside) and the unchanged XMP packet.
//! - **Tagging** (only when [`PdfExportOptions::tagged`] — always for
//!   [`PdfProfile::Ua1`], off by default everywhere else). A logical
//!   structure tree (`Document` > `P` / `H1`–`H6` / `L` > `LI` > `Lbl` +
//!   `LBody` / `Table` > `TR` > `TH` / `TD` / `Figure` / `Link`), every
//!   painted glyph and picture inside marked content with an `/MCID`,
//!   everything else (shading, borders, highlights, decorations, leaders,
//!   header / footer bands, repeated table header rows) an `/Artifact`,
//!   a `/ParentTree`, `/StructParents` on pages and annotations,
//!   `/MarkInfo`, a catalog `/Lang` plus a per-paragraph one where the
//!   model says the language differs (Arabic text in an English document),
//!   figure `/Alt` from `<wp:docPr descr>`. See the `tagging` module. A
//!   tagged PDF 1.5+ file packs its dictionaries into an object stream
//!   with a cross-reference stream (the `objstm` module).
//!
//! # PDF/UA-1
//!
//! [`PdfProfile::Ua1`] is a **tagged PDF/A-2u** (ISO 14289-1 on ISO
//! 19005-2 level U): everything [`PdfProfile::A2u`] writes, plus tagging,
//! `/ViewerPreferences /DisplayDocTitle`, `/Tabs /S` on annotated pages, a
//! title (the core-properties one, else the first heading's text, else the
//! first text) and an XMP `pdfuaid:part` 1 claim, declared through a PDF/A
//! extension schema as PDF/A-2 requires. It validates as both PDF/UA-1 and
//! PDF/A-2u. `A2u` itself stays untagged — byte-identical to the pre-#360
//! exporter, and smaller — so tagging is opt-in through the `Ua1` target
//! (or [`PdfExportOptions::with_tagging`]).
//!
//! Every object it adds is allocated after the pre-#360 ones and only
//! when the document has the feature, so an empty side table (what
//! [`export_pdf`] / [`export_pdf_with_media`] pass) reproduces the
//! earlier output byte for byte.
//!
//! # Stream compression & text extraction
//!
//! Content streams and the embedded `FontFile2` programs are zlib-compressed
//! and tagged `/Filter /FlateDecode`; a `FontFile2`'s `/Length1` still records
//! the *uncompressed* program length, as the spec requires. Each `Type0` font
//! also carries a `/ToUnicode` CMap mapping the shaped glyph ids back to their
//! source characters, so a viewer can extract and copy the text — ligatures
//! and Kashida-justified Arabic included. Issue #680: one decode per glyph
//! cannot spell every cluster (a letter + harakah shaped to two glyphs, a
//! glyph shared by different text, a Kashida tatweel), so the emitter wraps
//! each cluster the map cannot spell in a `/Span << /ActualText >>`
//! marked-content sequence — copy and search return exactly the source text.
//! See the `text_map` module.
//!
//! # Export notes
//!
//! Whatever does not make it into the file is a typed [`PdfWarning`] in the
//! [`PdfExportReport`], never a silent gap or a failed export: a picture
//! skipped (unsupported, corrupt, too large, or past the export's aggregate
//! image budget — issue #710), text that could not be shown (a face not
//! embedded, characters no face covers, non-finite geometry — issue #681),
//! a tagged figure without alternate text, a tagged file kept unpacked
//! (issue #711), a see-through colour a profile without transparency made
//! opaque (issue #856, see the `drawing` module).

/* The model of a table asks for it, see `engine`. */
#![recursion_limit = "256"]

use flate2::Compression;
use flate2::write::ZlibEncoder;
use font_program::{FontProgram, GlyphCodes, Outlines};
use layout::{
    BorderUnits, DrawingBox, FloatLayer, LayoutBlock, LineBox, PageBox, ParagraphBox,
    TabLeaderKind, TableBox, VisualRun,
};
use line_font::LineFont;
use pdf_writer::types::{
    CidFontType, OutputIntentSubtype, PageMode, SystemInfo, TabOrder, TextRenderingMode,
    TrappingStatus, UnicodeCmap,
};
use pdf_writer::{Content, Date, Filter, Name, Pdf, Rect, Ref, Str, TextStr};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Write;
use tagging::{ArtifactKind, FigureMark};
use text_map::RunSource;
use text_pipeline::{FontStack, LoadedFont};

#[cfg(test)]
mod cff_test_font;
mod check_boxes;
mod color_glyphs;
mod drawing;
#[cfg(test)]
mod drawing_tests;
mod font_descriptor;
mod font_program;
mod formula;
mod image;
#[cfg(test)]
mod image_export_tests;
mod letter_slots;
#[cfg(test)]
mod letter_slots_tests;
mod line_font;
#[cfg(test)]
mod line_font_tests;
mod moved_glyphs;
#[cfg(test)]
mod moved_glyphs_tests;
mod objstm;
mod reading_order;
#[cfg(test)]
mod reading_order_tests;
mod semantic;
#[cfg(test)]
mod semantic_tests;
mod tagging;
mod text_map;
#[cfg(test)]
mod text_map_tests;
#[cfg(test)]
mod variable_font_tests;

#[cfg(test)]
mod language_forms_tests;
#[cfg(test)]
mod whole_font_tests;
pub use font_program::can_embed;
#[doc(hidden)]
pub use image::test_images;
/// Issue #227 — the `format_pdf_image_decode` fuzz target drives
/// `prepare_image` end to end from OUTSIDE this crate (`fuzz/` is its own
/// workspace), so these need to be reachable at the crate root. Nothing
/// else changes: `image` itself stays a private module, and no new
/// dependency reaches the wasm build (`AlphaMode`/`PreparedImage`/
/// `ImageColor`/`ImageEncoding`/`prepare_image` were already compiled in,
/// just not nameable from outside).
pub use image::{AlphaMode, ImageColor, ImageEncoding, PreparedImage, prepare_image};
pub use image::{
    ExportImageBudget, ImageSkipReason, MAX_EXPORT_IMAGE_BYTES, MAX_EXPORT_IMAGE_PIXELS,
    MAX_IMAGE_PIXELS, MAX_JPEG_PIXELS,
};
pub use image::{reads_tiff, tiff_as_png};
pub use semantic::{
    CellSemantics, DocumentMetadata, LinkSpan, LinkTarget, ListSemantics, ObjectSemantics,
    ParagraphSemantics, PdfSemantics,
};

/// Issue #258 — the shared PDF content-stream / string-literal decoder.
/// See the module's own doc comment for why it lives here rather than in
/// `engine-wasm`'s test tree.
#[doc(hidden)]
pub mod test_support;

/// The synthesized sRGB ICC profile the PDF/A-1b output intent embeds. Built by
/// `build.rs` — see this module's docs for why it is generated, not vendored.
const SRGB_ICC: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/srgb-v2-micro.icc"));

/// XMP metadata packet for a PDF/A document. The `pdfaid` keys are the
/// conformance claim veraPDF checks. `part` / `conformance` are `1`/`B` for
/// A-1b and `2`/`U` for A-2u. Issue #360 — `meta`'s document information
/// adds `dc:title` / `dc:creator` / `dc:description` / `pdf:Keywords`,
/// kept equal to the `/Info` entries written beside it (ISO 19005-1
/// §6.7.3 / 19005-2 §6.6.2.3 — every Info entry with an XMP analogue must
/// match it). Without document information no Info dictionary is written
/// and the packet bytes are identical to the pre-#360 constant, so
/// existing output stays byte-stable.
fn pdfa_xmp(part: u8, conformance: char, meta: &DocumentMetadata, ua: bool) -> String {
    let pdf_ns = if meta.keywords.is_some() {
        "    xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n"
    } else {
        ""
    };
    let (ua_ns, ua_part, ua_schema) = if ua {
        (
            "    xmlns:pdfuaid=\"http://www.aiim.org/pdfua/ns/id/\"\n",
            "   <pdfuaid:part>1</pdfuaid:part>\n",
            PDFUA_EXTENSION_SCHEMA,
        )
    } else {
        ("", "", "")
    };
    format!(
        concat!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n",
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n",
            " <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
            "  <rdf:Description rdf:about=\"\"\n",
            "    xmlns:pdfaid=\"http://www.aiim.org/pdfa/ns/id/\"\n",
            "{pdf_ns}{ua_ns}",
            "    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n",
            "    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">\n",
            "   <pdfaid:part>{part}</pdfaid:part>\n",
            "   <pdfaid:conformance>{conformance}</pdfaid:conformance>\n",
            "{ua_part}",
            "   <dc:format>application/pdf</dc:format>\n",
            "{dc}",
            "   <xmp:CreatorTool>next-gen-editor</xmp:CreatorTool>\n",
            "  </rdf:Description>\n",
            "{ua_schema}",
            " </rdf:RDF>\n",
            "</x:xmpmeta>\n",
            "<?xpacket end=\"r\"?>",
        ),
        part = part,
        conformance = conformance,
        pdf_ns = pdf_ns,
        ua_ns = ua_ns,
        ua_part = ua_part,
        ua_schema = ua_schema,
        dc = xmp_document_info(meta, true),
    )
}

/// Issue #360 — the PDF/A extension schema (ISO 19005-2 §6.6.2.3.2)
/// declaring the PDF/UA identification property: PDF/A-2 accepts only
/// predefined XMP schemas unless an extension schema describes the others,
/// and `pdfuaid` is not predefined. Written without indentation: the
/// metadata stream is never compressed (PDF/A), and this block is most of
/// the tagged export's fixed size cost.
const PDFUA_EXTENSION_SCHEMA: &str = concat!(
    "  <rdf:Description rdf:about=\"\"",
    " xmlns:pdfaExtension=\"http://www.aiim.org/pdfa/ns/extension/\"",
    " xmlns:pdfaSchema=\"http://www.aiim.org/pdfa/ns/schema#\"",
    " xmlns:pdfaProperty=\"http://www.aiim.org/pdfa/ns/property#\">\n",
    "<pdfaExtension:schemas><rdf:Bag><rdf:li rdf:parseType=\"Resource\">",
    "<pdfaSchema:schema>PDF/UA identification</pdfaSchema:schema>",
    "<pdfaSchema:namespaceURI>http://www.aiim.org/pdfua/ns/id/</pdfaSchema:namespaceURI>",
    "<pdfaSchema:prefix>pdfuaid</pdfaSchema:prefix>",
    "<pdfaSchema:property><rdf:Seq><rdf:li rdf:parseType=\"Resource\">",
    "<pdfaProperty:name>part</pdfaProperty:name>",
    "<pdfaProperty:valueType>Integer</pdfaProperty:valueType>",
    "<pdfaProperty:category>internal</pdfaProperty:category>",
    "<pdfaProperty:description>ISO 14289 part</pdfaProperty:description>",
    "</rdf:li></rdf:Seq></pdfaSchema:property></rdf:li></rdf:Bag></pdfaExtension:schemas>\n",
    "  </rdf:Description>\n",
);

/// Issue #360 — the XMP twins of the `/Info` document-information entries
/// (`dc:title` only when `with_title`; X-3 writes its own). Empty for a
/// document without core properties.
fn xmp_document_info(meta: &DocumentMetadata, with_title: bool) -> String {
    let mut out = String::new();
    if with_title && let Some(t) = &meta.title {
        out.push_str(&xmp_alt("dc:title", t));
    }
    if let Some(a) = &meta.author {
        out.push_str(&format!(
            "   <dc:creator>\n    <rdf:Seq>\n     <rdf:li>{}</rdf:li>\n    </rdf:Seq>\n   </dc:creator>\n",
            xml_escape(a)
        ));
    }
    if let Some(s) = &meta.subject {
        out.push_str(&xmp_alt("dc:description", s));
    }
    if let Some(k) = &meta.keywords {
        out.push_str(&format!(
            "   <pdf:Keywords>{}</pdf:Keywords>\n",
            xml_escape(k)
        ));
    }
    out
}

/// One `rdf:Alt` language-alternative property with an `x-default` item.
fn xmp_alt(tag: &str, value: &str) -> String {
    format!(
        "   <{tag}>\n    <rdf:Alt>\n     <rdf:li xml:lang=\"x-default\">{}</rdf:li>\n    </rdf:Alt>\n   </{tag}>\n",
        xml_escape(value)
    )
}

/// XML character data: `&`, `<`, `>` escaped (the packet's text nodes).
fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// `/Title` for the PDF/X-3 Info dictionary when the document has no
/// core-properties title (issue #360) — a fixed honest placeholder keeps
/// the required key present *and* the output byte-deterministic.
const X3_TITLE: &str = "next-gen-editor document";

/// The fixed timestamp PDF/X-3 output stamps into `/CreationDate`, `/ModDate`
/// and the XMP dates. X-3 *requires* both date keys, but a wall-clock value
/// would break the byte-determinism the document `/ID` and the stability
/// tests guarantee — so, per the reproducible-build convention, the date is a
/// documented constant, not the real export time.
const X3_DATE_XMP: &str = "2026-01-01T00:00:00+00:00";

/// [`X3_DATE_XMP`] in `pdf_writer::Date` form (`D:20260101000000+00'00`).
fn x3_date() -> Date {
    Date::new(2026)
        .month(1)
        .day(1)
        .hour(0)
        .minute(0)
        .second(0)
        .utc_offset_hour(0)
}

/// XMP metadata packet for a PDF/X-3 document, kept consistent with the Info
/// dictionary (`dc:title` ↔ `/Title`, `pdfxid:GTS_PDFXVersion` ↔
/// `/GTS_PDFXVersion`, `pdf:Trapped` ↔ `/Trapped`, dates ↔
/// `/CreationDate` + `/ModDate`; issue #360 — `dc:creator` ↔ `/Author`,
/// `dc:description` ↔ `/Subject`, `pdf:Keywords` ↔ `/Keywords`). `title`
/// is the document's core-properties title, else [`X3_TITLE`].
fn x3_xmp(title: &str, meta: &DocumentMetadata) -> String {
    format!(
        concat!(
            "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?>\n",
            "<x:xmpmeta xmlns:x=\"adobe:ns:meta/\">\n",
            " <rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">\n",
            "  <rdf:Description rdf:about=\"\"\n",
            "    xmlns:pdfxid=\"http://www.npes.org/pdfx/ns/id/\"\n",
            "    xmlns:pdf=\"http://ns.adobe.com/pdf/1.3/\"\n",
            "    xmlns:dc=\"http://purl.org/dc/elements/1.1/\"\n",
            "    xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\">\n",
            "   <pdfxid:GTS_PDFXVersion>PDF/X-3:2003</pdfxid:GTS_PDFXVersion>\n",
            "   <pdf:Trapped>False</pdf:Trapped>\n",
            "   <dc:format>application/pdf</dc:format>\n",
            "   <dc:title>\n",
            "    <rdf:Alt>\n",
            "     <rdf:li xml:lang=\"x-default\">{title}</rdf:li>\n",
            "    </rdf:Alt>\n",
            "   </dc:title>\n",
            "{dc}",
            "   <xmp:CreatorTool>next-gen-editor</xmp:CreatorTool>\n",
            "   <xmp:CreateDate>{date}</xmp:CreateDate>\n",
            "   <xmp:ModifyDate>{date}</xmp:ModifyDate>\n",
            "  </rdf:Description>\n",
            " </rdf:RDF>\n",
            "</x:xmpmeta>\n",
            "<?xpacket end=\"r\"?>",
        ),
        title = xml_escape(title),
        dc = xmp_document_info(meta, false),
        date = X3_DATE_XMP,
    )
}

/// Shear factor for faux italic — mirrors `render::synth::SHEAR` (~12.4°)
/// so the PDF oblique matches the canvas raster synthesis.
const FAUX_ITALIC_SHEAR: f32 = 0.22;

/// Conformance target for [`export_pdf`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfProfile {
    /// A plain PDF — no archival conformance structures (the Phase 3 output).
    Plain,
    /// PDF/A-1b (ISO 19005-1 level B): adds a PDF 1.4 header, an sRGB
    /// `OutputIntent`, an XMP metadata packet and a document `/ID` on top of
    /// the full font embedding the plain path already produces.
    A1b,
    /// PDF/A-2u (ISO 19005-2 level U): the A-1b structures with a PDF 1.7
    /// header and an XMP claim of `pdfaid:part` 2 / `pdfaid:conformance` U.
    /// Level U's Unicode-mapping requirement rides on the `/ToUnicode` CMaps
    /// every profile ships; level A tagging remains out of scope.
    A2u,
    /// PDF/X-3:2003 (ISO 15930-6): PDF 1.4, a `GTS_PDFX` `OutputIntent`
    /// (`Custom` condition backed by the synthesized sRGB ICC profile — X-3
    /// permits ICC-characterized RGB data), an Info dictionary with `/Title`,
    /// `/GTS_PDFXVersion`, `/Trapped /False` and fixed deterministic dates,
    /// and `/TrimBox` = MediaBox on every page (no bleed in this document
    /// model, so no BleedBox is invented). See the module docs for the honest
    /// deviations from a real print-shop workflow.
    X3,
    /// Issue #360 — PDF/UA-1 (ISO 14289-1) on a PDF/A-2u base: every A-2u
    /// structure, plus a **tagged** file (structure tree, marked content,
    /// artifacts — see the `tagging` module), `/MarkInfo`, a catalog
    /// `/Lang`, `/DisplayDocTitle`, `/Tabs /S` on pages with annotations,
    /// and an XMP `pdfuaid:part` 1 claim (declared through a PDF/A
    /// extension schema, as PDF/A-2 requires). The file validates as both
    /// PDF/A-2u and PDF/UA-1. A document without a core-properties title
    /// gets one derived from its first heading (else its first text).
    Ua1,
}

/// The five indirect objects + resource name an embedded font occupies, and
/// (issue #327) how its shaped glyph ids become content-stream codes.
struct FontObj {
    type0: Ref,
    cid: Ref,
    descriptor: Ref,
    file: Ref,
    to_unicode: Ref,
    resource: String,
    /// Issue #327 — a `RefCell` because the content emitters only hold a
    /// shared `&Res`: showing a glyph through [`FontObj::show_code`]
    /// assigns its subset id on first use.
    codes: RefCell<GlyphCodes>,
    /// Issue #797 — its glyphs that are drawn beside the pen.
    moved: RefCell<moved_glyphs::MovedGlyphs>,
}

impl FontObj {
    /// The 2-byte code to show glyph `gid` with — and, for a subset font,
    /// the moment `gid` joins the subset. Call it only for a glyph that
    /// really reaches a `Tj`, so the subset holds exactly the shown glyphs.
    fn show_code(&self, gid: u16) -> u16 {
        self.codes.borrow_mut().code_for_show(gid)
    }
}

/// Content-stream resources the page emitters resolve against: the font
/// resource table, and (issue #121) each embeddable image's resource name
/// keyed by relationship id. An image absent from `images` paints nothing.
///
/// Issue #144 — `stack` is the loaded-face counterpart of `fonts`: the
/// tab-leader painter needs an actual glyph id / advance-width lookup
/// (`LoadedFont::glyph_id` / `glyph_metrics`) for the dot/hyphen/
/// underscore fill character, which the `(String, FontObj)` resource
/// table alone cannot answer.
#[derive(Clone, Copy)]
struct Res<'a> {
    fonts: &'a [(String, FontObj)],
    images: &'a HashMap<String, String>,
    /// Issue #861 — the XObject of each colour glyph.
    color: &'a HashMap<color_glyphs::ColorKey, String>,
    stack: &'a FontStack,
    /// Issue #360 — the semantic collector (outline destinations); `None`
    /// for the content-only test driver.
    sem: Option<&'a semantic::SemCtx<'a>>,
    /// Issue #680 — each font's glyph id → Unicode decode (its
    /// `/ToUnicode` map before the subset re-keying): `show_run` checks
    /// every cluster against it.
    to_unicode: &'a HashMap<String, text_map::UnicodeMap>,
    /// Issue #797 — each font's glyphs that several letters share.
    slots: &'a HashMap<String, letter_slots::FaceSlots>,
    /// The source text per `ParagraphBox::source_paragraph_id` — what a
    /// body run's clusters index.
    para_texts: &'a [&'a str],
    /// Issue #681 — text the emitters could not put on the page.
    notes: &'a RefCell<TextNotes>,
    /// Issue #856 — the graphics states and gradients the drawings use.
    drawings: &'a RefCell<drawing::DrawingResources>,
    /// Points, with what the page being written has left for the patterns of
    /// its borders (issue #1020).
    units: BorderUnits<'a>,
}

/// Issue #681 — shaped text the content emitters could not show, counted
/// per content-building round (a rebuilt round starts a fresh one) and
/// reported as [`PdfWarning`]s.
#[derive(Debug, Default)]
struct TextNotes {
    /// Shown glyphs of runs whose font is not embedded, by font id.
    font_missing: BTreeMap<String, usize>,
    /// Clusters whose text is not drawn (`text_map::text_not_drawn`).
    missing_glyphs: usize,
    /// What the first of them say, each once.
    missing_text: Vec<String>,
    /// Glyphs (and items of a drawing) dropped for a non-finite position or
    /// size.
    non_finite: usize,
}

/// How many of the characters that are not drawn a report names (issue
/// #1025), and how much of each: combining marks make a character of any
/// length.
const NAMED_CHARACTERS: usize = 8;
const NAMED_CHARACTER_LEN: usize = 16;

impl TextNotes {
    /// A character (a grapheme cluster) is not drawn; `text` is what it says,
    /// where that is known.
    fn not_drawn(&mut self, text: Option<&str>) {
        self.missing_glyphs += 1;
        if self.missing_text.len() > NAMED_CHARACTERS {
            return;
        }
        let Some(text) = text else { return };
        let mut name: String = text.chars().take(NAMED_CHARACTER_LEN).collect();
        if self.missing_text.contains(&name) {
            return;
        }
        if self.missing_text.len() == NAMED_CHARACTERS {
            name = "\u{2026}".into();
        }
        self.missing_text.push(name);
    }

    fn into_warnings(self) -> impl Iterator<Item = PdfWarning> {
        let fonts = self
            .font_missing
            .into_iter()
            .map(|(font, glyphs)| PdfWarning::FontMissing { font, glyphs });
        let notdef = (self.missing_glyphs > 0).then_some(PdfWarning::MissingGlyphs {
            count: self.missing_glyphs,
            characters: self.missing_text,
        });
        let non_finite = (self.non_finite > 0).then_some(PdfWarning::NonFiniteGeometry {
            count: self.non_finite,
        });
        fonts.chain(notdef).chain(non_finite)
    }
}

/// A non-fatal export note (the `DocxWarning` counterpart): the PDF is
/// still produced, but something in the document did not make it in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfWarning {
    /// Issue #121 — an image the layout places (inline or floating) was not
    /// embedded; its rect stays blank. One warning per relationship id.
    ImageSkipped {
        rel_id: String,
        reason: ImageSkipReason,
    },
    /// Issue #681 — runs set in `font` showed nothing: the face is not in
    /// the embedded set. `glyphs` glyphs are missing from the PDF.
    FontMissing { font: String, glyphs: usize },
    /// Issues #681 / #861 — `count` characters (grapheme clusters) no
    /// loaded face draws. Each shows the visible stand-in `\u{25A1}` — a gap
    /// when no face has even that, since PDF/A forbids showing `.notdef` —
    /// and still extracts as the character itself. `characters` names them,
    /// each once: the first eight, then `\u{2026}`.
    MissingGlyphs {
        count: usize,
        characters: Vec<String>,
    },
    /// Issue #681 — `count` glyphs (or items of a drawing) had a non-finite
    /// position or size and were left out: a `NaN` operand would make the
    /// whole page's content stream unreadable.
    NonFiniteGeometry { count: usize },
    /// Issue #856 — `count` see-through fills or lines of drawings were
    /// written opaque, mixed with the paper: PDF/A-1b and PDF/X-3 allow no
    /// transparency, so what lies under them is hidden. One with nothing
    /// under it (a watermark) looks the same and is not counted (#1021).
    TransparencyFlattened { count: usize },
    /// Issue #711 — a tagged export's picture has no alternate text in the
    /// document (`<wp:docPr descr>`), so its `/Alt` is the generic
    /// "Image": the file is formally PDF/UA-1, but a screen reader learns
    /// nothing about the picture. One warning per relationship id (empty for
    /// the drawings, which have none).
    FigureWithoutAlt { rel_id: String },
    /// Issue #711 — the tagged file's dictionaries could not be packed into
    /// an object stream (`objstm::pack` refused the writer's layout); it is
    /// written with a classic cross-reference table instead — the same,
    /// valid file, only larger.
    ObjectStreamsSkipped { reason: String },
}

/// What [`export_pdf_with_media`] did beyond writing bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PdfExportReport {
    /// Distinct image XObjects written (after content deduplication; a
    /// soft mask is not counted separately).
    pub images_embedded: usize,
    /// Issue #1082 — the media keys of the pictures that were painted as
    /// drawings, once each.
    pub drawn_pictures: Vec<String>,
    pub warnings: Vec<PdfWarning>,
}

/// Export `pages` to a PDF, appending the bytes to `out`.
///
/// Image-free wrapper over [`export_pdf_with_media`]: every inline or
/// floating image rect is left blank (and reported in the discarded
/// report). Output for a document without images is identical.
pub fn export_pdf(
    pages: &[PageBox],
    fonts: &FontStack,
    para_texts: &[&str],
    profile: PdfProfile,
    out: &mut Vec<u8>,
) -> Result<(), String> {
    export_pdf_with_media(pages, fonts, para_texts, &HashMap::new(), profile, out).map(|_| ())
}

/// Export `pages` to a PDF with images, appending the bytes to `out`.
///
/// Issue #121 — `media` is the document's image parts keyed by
/// relationship id (`DocumentTree::media`). Every image the layout places —
/// inline object glyphs in any story (body, cells, header/footer bands,
/// notes, text boxes) and picture floats in `PageBox::floats` — becomes an
/// image XObject, **written once** per distinct media payload and shared by
/// every page that shows it. JPEG passes through as `/DCTDecode`; PNG
/// re-encodes as `/FlateDecode` samples. Transparency depends on the
/// profile: plain and PDF/A-2u keep PNG alpha as an `/SMask`; PDF/A-1b
/// (ISO 19005-1 forbids `/SMask`) and PDF/X-3:2003 (no transparency)
/// composite onto white. Anything that cannot be embedded is skipped with a
/// [`PdfWarning`] — never an error.
///
/// The rest of the contract is [`export_pdf`]'s original one:
///
/// Phase 6 — every `PageBox` in `pages` becomes one PDF page; each has its
/// own MediaBox sized from `page.size`, and a dedicated content stream.
/// `fonts` must contain every face referenced by any page's runs (full
/// embedding). `para_texts[i]` is the source text of the paragraph whose
/// `source_paragraph_id == i`; PDF resolves each laid-out paragraph's
/// glyph clusters against that table, so a paragraph split across pages
/// (head + tail) gets the same `/ToUnicode` mapping on both halves
/// (their `source_paragraph_id` is identical). `profile` selects plain
/// output or one of the PDF/A-1b, PDF/A-2u, PDF/X-3 conformance targets.
pub fn export_pdf_with_media(
    pages: &[PageBox],
    fonts: &FontStack,
    para_texts: &[&str],
    media: &HashMap<String, engine::ImageBlob>,
    profile: PdfProfile,
    out: &mut Vec<u8>,
) -> Result<PdfExportReport, String> {
    export_pdf_document(
        pages,
        fonts,
        para_texts,
        media,
        &PdfSemantics::default(),
        PdfExportOptions::new(profile),
        out,
    )
}

/// Issue #360 — how [`export_pdf_document`] writes the file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PdfExportOptions {
    /// The conformance target.
    pub profile: PdfProfile,
    /// Write a tagged PDF (structure tree + marked content). Always on for
    /// [`PdfProfile::Ua1`]; **off by default everywhere else** — notably
    /// PDF/A-2u, whose untagged output stays byte-identical to the
    /// pre-#360 exporter (and smaller); `Ua1` *is* the tagged A-2u.
    pub tagged: bool,
    /// Issue #860 — fill the pages with the document's page colour, as they
    /// look on screen. On by default (Word's own PDF of a page shows it);
    /// off is Word's print option "Print background colors" unticked.
    pub page_background: bool,
}

impl PdfExportOptions {
    /// The options for `profile` (tagged exactly when it is `Ua1`).
    pub fn new(profile: PdfProfile) -> Self {
        Self {
            profile,
            tagged: profile == PdfProfile::Ua1,
            page_background: true,
        }
    }

    /// Issue #860 — with or without the page colour.
    pub fn with_page_background(mut self, on: bool) -> Self {
        self.page_background = on;
        self
    }

    /// Tag the export (or not — `Ua1` stays tagged regardless).
    pub fn with_tagging(mut self, tagged: bool) -> Self {
        self.tagged = tagged || self.profile == PdfProfile::Ua1;
        self
    }
}

/// Export `pages` with the document-model semantics the box tree does not
/// carry (issue #360), appending the bytes to `out`.
///
/// [`export_pdf_with_media`]'s contract, plus `semantics` — a side table
/// indexed like `para_texts` (by `ParagraphBox::source_paragraph_id`):
///
/// - **Outline.** Every heading paragraph ([`ParagraphSemantics::heading`])
///   that reaches a page becomes an `/Outlines` item, nested by level,
///   whose `/Dest` is `[page /XYZ left top 0]` at the laid-out
///   paragraph's top-left; the catalog then opens with `/PageMode
///   /UseOutlines`. No heading → no outline and no page mode.
/// - **Links.** Every hyperlink range ([`ParagraphSemantics::links`])
///   becomes one `/Link` annotation per laid-out line it touches (`/URI`
///   or `/Dest` to a [`ParagraphSemantics::bookmarks`] paragraph); none
///   under PDF/X-3. See the module docs.
/// - **Document information.** [`PdfSemantics::metadata`] → `/Info` +
///   the XMP twins of its entries.
///
/// An empty `semantics` produces exactly [`export_pdf_with_media`]'s bytes.
pub fn export_pdf_document(
    pages: &[PageBox],
    fonts: &FontStack,
    para_texts: &[&str],
    media: &HashMap<String, engine::ImageBlob>,
    semantics: &PdfSemantics,
    options: PdfExportOptions,
    out: &mut Vec<u8>,
) -> Result<PdfExportReport, String> {
    /* Issue #935 — what lies over the page colour stays away with it. */
    let mut bare = Vec::new();
    let pages = if options.page_background || pages.iter().all(|p| p.decor.fill.is_none()) {
        pages
    } else {
        bare.extend_from_slice(pages);
        for page in &mut bare {
            page.decor.fill = None;
        }
        &bare
    };
    let profile = options.profile;
    let pdfa = matches!(profile, PdfProfile::A1b | PdfProfile::A2u | PdfProfile::Ua1);
    let pdfx = profile == PdfProfile::X3;
    let ua = profile == PdfProfile::Ua1;
    let tagged = options.tagged || ua;
    /* Every conformance target shares the ICC output intent, the XMP
    metadata stream and the deterministic document `/ID`. */
    let conformant = pdfa || pdfx;

    /* Distinct fonts referenced by every page, in first-seen order.
    Issue #71 — bands + footnotes collect too: `show_run` silently
    draws NOTHING for a font missing from `font_objs` (the pen still
    advances), so a header-only font would otherwise become invisible
    text with no error. */
    let mut used: Vec<String> = Vec::new();
    for page in pages {
        color_glyphs::for_each_run(page, &mut |run| {
            let text = color_glyphs::text_font(run, fonts).into_iter();
            for font in text.chain(formula::fonts(run, fonts).map(String::as_str)) {
                if !used.iter().any(|u| u == font) {
                    used.push(font.to_string());
                }
            }
        });
    }

    let mut pdf = Pdf::new();
    match profile {
        PdfProfile::Plain => {}
        /* PDF/A-1 is based on PDF 1.4; PDF/X-3:2003 likewise. */
        PdfProfile::A1b | PdfProfile::X3 => pdf.set_version(1, 4),
        /* PDF/A-2 is based on ISO 32000-1 (PDF 1.7); so is PDF/UA-1. */
        PdfProfile::A2u | PdfProfile::Ua1 => pdf.set_version(1, 7),
    }

    let mut next = 1_i32;
    let mut alloc = || {
        let r = Ref::new(next);
        next += 1;
        r
    };
    let catalog_id = alloc();
    let pages_id = alloc();
    /* One page object + one content stream per `PageBox`. */
    let page_refs: Vec<(Ref, Ref)> = pages.iter().map(|_| (alloc(), alloc())).collect();
    let font_objs: Vec<(String, FontObj)> = used
        .iter()
        .enumerate()
        .map(|(i, id)| {
            (
                id.clone(),
                FontObj {
                    type0: alloc(),
                    cid: alloc(),
                    descriptor: alloc(),
                    file: alloc(),
                    to_unicode: alloc(),
                    resource: format!("F{i}"),
                    /* Issue #1306 — a font may forbid that a part of it is
                    embedded: then it goes whole, and its glyphs stay as they
                    are. */
                    codes: RefCell::new(match fonts.face(id) {
                        Some(face) if !face.rights().may_be_cut => GlyphCodes::whole(face.data()),
                        _ => GlyphCodes::subset(),
                    }),
                    moved: RefCell::new(match fonts.face(id) {
                        Some(face) if !face.rights().may_be_cut => moved_glyphs::MovedGlyphs::off(),
                        face => moved_glyphs::MovedGlyphs::of(face),
                    }),
                },
            )
        })
        .collect();
    let icc_id = if conformant { Some(alloc()) } else { None };
    let metadata_id = if conformant { Some(alloc()) } else { None };
    /* X-3 alone requires an Info dictionary (`/Title`, `/GTS_PDFXVersion`,
    `/Trapped`, dates); PDF/A deliberately writes none — see `pdfa_xmp`. */
    let info_id = if pdfx { Some(alloc()) } else { None };

    /* Issue #121 — images. Every rel id the pages place, in first-seen
    order; each is prepared once, deduplicated by payload bytes (two rel
    ids naming the same picture share one XObject), and allocated AFTER
    every pre-existing object so image-free output is byte-identical. */
    let mut report = PdfExportReport::default();
    /* A document has one page colour (issue #860). */
    let paper = pages
        .first()
        .and_then(|page| page.decor.background)
        .filter(|_| options.page_background)
        .unwrap_or([255; 3]);
    let alpha_mode = match profile {
        PdfProfile::Plain | PdfProfile::A2u | PdfProfile::Ua1 => AlphaMode::SoftMask,
        PdfProfile::A1b | PdfProfile::X3 => AlphaMode::Flatten(paper),
    };
    let mut drawn: Vec<&str> = Vec::new();
    let page_rels: Vec<Vec<Cow<'_, str>>> = pages
        .iter()
        .map(|page| page_image_rels(page, &mut drawn))
        .collect();
    for key in drawn {
        if !report.drawn_pictures.iter().any(|known| known == key) {
            report.drawn_pictures.push(key.to_string());
        }
    }
    let mut image_names: HashMap<String, String> = HashMap::new();
    let mut xobjs: Vec<ImageObj<'_>> = Vec::new();
    let mut tried: std::collections::HashSet<&str> = std::collections::HashSet::new();
    let mut budget = ImageBudget::new();
    for key in page_rels.iter().flatten() {
        if !tried.insert(key.as_ref()) {
            continue;
        }
        let (rel, washed) = match key.strip_suffix(WASHED) {
            Some(rel) => (rel, true),
            None => (key.as_ref(), false),
        };
        let blob = media.get(rel);
        let source = blob.map(|blob| blob.data.as_slice());
        let known = |x: &&ImageObj<'_>| x.washed == washed && x.source == source;
        if let Some(existing) = source.and_then(|_| xobjs.iter().find(known)) {
            image_names.insert(key.to_string(), existing.resource.clone());
            continue;
        }
        let how = (alpha_mode, washed);
        let prepared = match blob {
            Some(b) => budget.encode(&b.data, &b.content_type, how),
            /* Issue #1082 — a bitmap inside a metafile is made here, and the
            file of it dropped again. */
            None => match layout::metafile::bitmap_file(media, rel) {
                Some(file) => budget.encode(&file, "", how).map(EncodedImage::into_owned),
                None => Err(ImageSkipReason::MissingMedia),
            },
        };
        match prepared {
            Ok(img) => {
                let resource = format!("Im{}", xobjs.len());
                image_names.insert(key.to_string(), resource.clone());
                let id = alloc();
                let smask = img.alpha.as_ref().map(|_| alloc());
                xobjs.push(ImageObj {
                    id,
                    smask,
                    resource,
                    source,
                    washed,
                    img,
                });
            }
            Err(reason) => report.warnings.push(PdfWarning::ImageSkipped {
                rel_id: rel.to_string(),
                reason,
            }),
        }
    }
    report.images_embedded = xobjs.len();
    /* Issue #861 — then the pictures of the colour emoji the pages show. */
    let page_colors: Vec<Vec<color_glyphs::ColorKey>> = pages
        .iter()
        .map(|page| color_glyphs::used(page, fonts))
        .collect();
    let mut color_names: HashMap<color_glyphs::ColorKey, String> = HashMap::new();
    for key in page_colors.iter().flatten() {
        let picture = fonts.face(&key.0).and_then(|f| f.color_glyph(key.1));
        let (false, Some(glyph)) = (color_names.contains_key(key), picture) else {
            continue;
        };
        let Ok(img) = image::prepare(glyph.png, "image/png", alpha_mode) else {
            continue;
        };
        let img = encode_image(img, glyph.png);
        let resource = format!("Em{}", color_names.len());
        color_names.insert(key.clone(), resource.clone());
        let id = alloc();
        let smask = img.alpha.as_ref().map(|_| alloc());
        xobjs.push(ImageObj {
            id,
            smask,
            resource,
            source: Some(glyph.png),
            washed: false,
            img,
        });
    }

    let four_inks = xobjs.iter().any(|x| x.img.color == ImageColor::Cmyk);
    let inks = (conformant && four_inks).then(|| Inks {
        space: alloc(),
        light: alloc(),
    });

    /* Build every page's content stream first — the digest in PDF/A `/ID`
    is keyed on the concatenated uncompressed content so split exports
    stay stable.

    Issue #327 — showing a glyph assigns its subset id (`FontObj::
    show_code`), so once the contents exist each font's code map holds
    exactly the glyphs the subset needs. A face the subsetter rejects is
    switched to the full-embedding identity codes and the contents are
    rebuilt — every round converts at least one more font, so this runs
    at most `font_objs.len() + 1` times, and in practice once. */
    /* glyph-id → Unicode per font, harvested across every page BEFORE the
    contents are built: issue #680 — `show_run` gives a cluster whose
    glyphs this map cannot spell an `/ActualText`. Split paragraphs
    contribute clusters from both halves into the same source text — the
    union is what the CMap actually wants. */
    let mut to_unicode = text_map::harvest(pages, para_texts, fonts);
    let slots = letter_slots::cut_up(&mut to_unicode, fonts);
    let (contents, programs, collected, notes, drawings) = loop {
        /* Issue #360 — a fresh collector per round: a rebuilt round
        re-reports every placement (and, issue #681, every dropped
        glyph). */
        let sem_ctx = semantic::SemCtx::new(semantics, para_texts, !pdfx, tagged);
        let notes = RefCell::new(TextNotes::default());
        let drawings = RefCell::new(drawing::DrawingResources::new(matches!(
            alpha_mode,
            AlphaMode::Flatten(_)
        )));
        let res = Res {
            fonts: &font_objs,
            images: &image_names,
            color: &color_names,
            stack: fonts,
            sem: Some(&sem_ctx),
            to_unicode: &to_unicode,
            slots: &slots,
            para_texts,
            notes: &notes,
            drawings: &drawings,
            units: BorderUnits::PDF,
        };
        let contents: Vec<Vec<u8>> = pages
            .iter()
            .enumerate()
            .map(|(i, page)| {
                sem_ctx.begin_page(i, page.size.height);
                let paper = page.decor.background.filter(|_| options.page_background);
                drawings.borrow_mut().begin_page(i, paper);
                build_page_content(page, &res)
            })
            .collect();
        let mut programs = Vec::with_capacity(font_objs.len());
        let mut rejected = false;
        for (id, fo) in &font_objs {
            let face = fonts
                .face(id)
                .ok_or_else(|| format!("export_pdf: font `{id}` not in the stack"))?;
            let shown = shown_glyphs(face, fo);
            let data = letter_slots::embedded_data(face, slots.get(id), shown.as_ref());
            let data = data.ok_or_else(|| format!("export_pdf: font `{id}` has no file"))?;
            let described = font_descriptor::descriptor_of(face, &data);
            let Some(data) = fo.moved.borrow().added_to(data) else {
                *fo.moved.borrow_mut() = moved_glyphs::MovedGlyphs::off();
                rejected = true;
                continue;
            };
            let program = match &*fo.codes.borrow() {
                GlyphCodes::Identity | GlyphCodes::Cids(_) => {
                    Some(font_program::full_program(&data))
                }
                GlyphCodes::Subset(r) => {
                    let name = fo.moved.borrow().subset_name(id);
                    font_program::subset_program(&name, &data, r).ok()
                }
            };
            match program {
                Some(p) => programs.push((p, described)),
                None => {
                    *fo.codes.borrow_mut() = GlyphCodes::whole(face.data());
                    *fo.moved.borrow_mut() = moved_glyphs::MovedGlyphs::off();
                    rejected = true;
                }
            }
        }
        if !rejected {
            break (
                contents,
                programs,
                sem_ctx.finish(),
                notes.into_inner(),
                drawings.into_inner(),
            );
        }
        for (_, fo) in &font_objs {
            let mut codes = fo.codes.borrow_mut();
            if matches!(*codes, GlyphCodes::Subset(_)) {
                *codes = GlyphCodes::subset();
            }
            fo.moved.borrow_mut().start_over();
        }
    };
    report.warnings.extend(notes.into_warnings());
    if drawings.flattened() > 0 {
        report.warnings.push(PdfWarning::TransparencyFlattened {
            count: drawings.flattened(),
        });
    }
    report
        .warnings
        .extend(collected.figures_without_alt().iter().map(|rel_id| {
            PdfWarning::FigureWithoutAlt {
                rel_id: rel_id.clone(),
            }
        }));
    /* PDF/A-1b (ISO 19005-1 §6.3.5) — every CIDFont subset names the CIDs
    its program holds in a `/CIDSet`. PDF/A-2 makes it optional (and only
    checks one that is present), so it rides A-1b alone. */
    let cid_sets: Vec<Option<Ref>> = programs
        .iter()
        .map(|(p, _)| (profile == PdfProfile::A1b && p.subset_tag.is_some()).then(&mut alloc))
        .collect();
    /* Issue #360 — every object below is allocated only when the document
    has the feature, AFTER every pre-#360 object, so a document without
    it keeps its object numbering (and bytes). */
    let outline = collected.plan_outline(&mut alloc);
    let annots = collected.plan_links(&mut alloc);
    /* X-3 always has its Info dictionary (allocated above); the other
    profiles get one only for a document with core properties. */
    let mut meta = semantics.metadata.cleaned();
    if ua && meta.title.is_none() {
        /* PDF/UA-1 §7.1: the title is displayed (`/DisplayDocTitle`) and
        lives in the XMP `dc:title` — a document without one gets its
        first heading's (else its first text's). */
        meta.title = Some(collected.fallback_title());
    }
    let doc_info_id = if !pdfx && meta.has_info() {
        Some(alloc())
    } else {
        None
    };
    /* Tagging — the catalog `/Lang` (paragraphs in another language carry
    their own) and the structure tree, planned from the recorded marked
    content once the contents are final. */
    let root_lang = meta.lang.clone().unwrap_or_else(|| "en-US".to_string());
    let structure =
        tagged.then(|| collected.plan_structure(&annots, pages.len(), &root_lang, &mut alloc));
    let drawing_objs = drawings.write(&mut pdf, &mut alloc);
    if conformant {
        let mut hash_in: Vec<u8> = Vec::new();
        for c in &contents {
            hash_in.extend_from_slice(c);
        }
        let id = document_id(&hash_in);
        pdf.set_file_id((id.to_vec(), id.to_vec()));
    }
    for ((_, content_id), content) in page_refs.iter().zip(contents.iter()) {
        let content_z = deflate(content);
        pdf.stream(*content_id, &content_z)
            .filter(Filter::FlateDecode);
    }

    {
        let mut catalog = pdf.catalog(catalog_id);
        catalog.pages(pages_id);
        if let Some(plan) = &outline {
            catalog.outlines(plan.root);
            catalog.page_mode(PageMode::UseOutlines);
        }
        if let Some(plan) = &structure {
            catalog.pair(Name(b"StructTreeRoot"), plan.root);
            catalog.mark_info().marked(true);
            catalog.lang(TextStr(&root_lang));
            if meta.title.is_some() {
                catalog.viewer_preferences().display_doc_title(true);
            }
        }
        if conformant {
            catalog.metadata(metadata_id.expect("metadata id allocated for conformance"));
            let mut intents = catalog.output_intents();
            let mut intent = intents.push();
            if pdfa {
                /* GTS_PDFA1 is the subtype for every PDF/A part (1–4). */
                intent
                    .subtype(OutputIntentSubtype::PDFA)
                    .output_condition_identifier(TextStr("sRGB IEC61966-2.1"))
                    .output_condition(TextStr("sRGB IEC61966-2.1"))
                    .registry_name(TextStr("http://www.color.org"))
                    .info(TextStr("sRGB IEC61966-2.1"))
                    .dest_output_profile(icc_id.expect("icc id allocated for conformance"));
            } else {
                /* X-3: no registered printing condition — `Custom` with the
                embedded sRGB profile as the characterization. `/Info` is
                mandatory when the identifier names no registry entry. */
                intent
                    .subtype(OutputIntentSubtype::PDFX)
                    .output_condition_identifier(TextStr("Custom"))
                    .output_condition(TextStr("sRGB IEC61966-2.1"))
                    .info(TextStr("sRGB IEC61966-2.1"))
                    .dest_output_profile(icc_id.expect("icc id allocated for conformance"));
            }
        }
    }

    /* `/Pages` references every page object; `/MediaBox` here is the
    document default — individual pages override per-`PageBox` size. */
    let default_size = pages
        .first()
        .map(|p| Rect::new(0.0, 0.0, p.size.width, p.size.height))
        .unwrap_or(Rect::new(0.0, 0.0, 595.0, 842.0));
    pdf.pages(pages_id)
        .kids(page_refs.iter().map(|(p, _)| *p))
        .count(page_refs.len() as i32)
        .media_box(default_size);
    let mut annots_of_page: Vec<Vec<Ref>> = vec![Vec::new(); pages.len()];
    for a in &annots {
        annots_of_page[a.page].push(a.id);
    }
    for (page_idx, ((page_id, content_id), page)) in page_refs.iter().zip(pages.iter()).enumerate()
    {
        let media = Rect::new(0.0, 0.0, page.size.width, page.size.height);
        let mut p = pdf.page(*page_id);
        p.parent(pages_id);
        p.media_box(media);
        if pdfx {
            /* X-3 §6.1: every page carries a TrimBox (or ArtBox). TrimBox is
            not inheritable, so it goes on each page — equal to the MediaBox
            because this document model has no bleed. */
            p.trim_box(media);
        }
        p.contents(*content_id);
        /* Issue #360 — this page's link annotations. */
        let page_annots = std::mem::take(&mut annots_of_page[page_idx]);
        if let Some(key) = structure.as_ref().and_then(|s| s.page_key(page_idx)) {
            p.struct_parents(key);
        }
        if !page_annots.is_empty() {
            if tagged {
                /* PDF/UA-1 §7.18.3 — annotations in structure order. */
                p.tab_order(TabOrder::StructureOrder);
            }
            p.annotations(page_annots);
        }
        let mut resources = p.resources();
        {
            let mut font_dict = resources.fonts();
            for (_, fo) in &font_objs {
                font_dict.pair(Name(fo.resource.as_bytes()), fo.type0);
            }
        }
        /* Issue #121 — only the images this page shows; no `/XObject`
        key at all on an image-free page. */
        let mut names: Vec<&String> = page_rels[page_idx]
            .iter()
            .filter_map(|rel| image_names.get(rel.as_ref()))
            .chain(
                page_colors[page_idx]
                    .iter()
                    .filter_map(|key| color_names.get(key)),
            )
            .collect();
        engine::sort::natural(&mut names);
        names.dedup();
        if !names.is_empty() {
            let mut xo = resources.x_objects();
            for name in names {
                if let Some(x) = xobjs.iter().find(|x| &x.resource == name) {
                    xo.pair(Name(name.as_bytes()), x.id);
                }
            }
        }
        drawings.write_page(page_idx, &drawing_objs, &mut resources);
    }

    for (((id, fo), program), cid_set) in font_objs.iter().zip(&programs).zip(&cid_sets) {
        let face = fonts
            .face(id)
            .ok_or_else(|| format!("export_pdf: font `{id}` not in the stack"))?;
        embed_font(&mut pdf, id, face, fo, program, slots.get(id), *cid_set);
        /* Issue #327 — the CMap speaks the codes the content streams use. */
        let moved = fo.moved.borrow();
        let decodes = moved.decodes(to_unicode.get(id));
        let codes = fo.codes.borrow().rekey_unicode(decodes.as_deref());
        let cmap_z = deflate(&build_unicode_cmap(codes.as_ref()));
        pdf.stream(fo.to_unicode, &cmap_z)
            .filter(Filter::FlateDecode);
    }

    let x3_title = meta.title.as_deref().unwrap_or(X3_TITLE);
    if let Some(info_id) = info_id {
        /* X-3 Info dictionary — every key mirrored into the XMP packet so
        the two stay consistent. The dates are the fixed deterministic
        timestamp; see `X3_DATE_XMP`. */
        let mut info = pdf.document_info(info_id);
        info.title(TextStr(x3_title));
        write_document_info(&mut info, &meta);
        info.creation_date(x3_date());
        info.modified_date(x3_date());
        info.trapped(TrappingStatus::NotTrapped);
        info.pair(Name(b"GTS_PDFXVersion"), TextStr("PDF/X-3:2003"));
    }
    if let Some(info_id) = doc_info_id {
        /* Issue #360 — core properties as `/Info`; under PDF/A every
        entry has its XMP twin in the packet below. */
        let mut info = pdf.document_info(info_id);
        if let Some(t) = &meta.title {
            info.title(TextStr(t));
        }
        write_document_info(&mut info, &meta);
    }

    if conformant {
        pdf.icc_profile(icc_id.expect("icc id allocated for conformance"), SRGB_ICC)
            .n(3);
        let xmp = match profile {
            PdfProfile::A1b => pdfa_xmp(1, 'B', &meta, false),
            PdfProfile::A2u => pdfa_xmp(2, 'U', &meta, false),
            PdfProfile::Ua1 => pdfa_xmp(2, 'U', &meta, true),
            PdfProfile::X3 => x3_xmp(x3_title, &meta),
            PdfProfile::Plain => unreachable!("Plain writes no metadata stream"),
        };
        pdf.metadata(
            metadata_id.expect("metadata id allocated for conformance"),
            xmp.as_bytes(),
        );
    }

    /* Issue #710 — each image's streams are freed as soon as they are
    in the file. */
    for x in xobjs {
        write_image_xobject(&mut pdf, &x, inks.as_ref());
    }
    if let Some(inks) = inks {
        inks.write(&mut pdf);
    }

    let page_ids: Vec<Ref> = page_refs.iter().map(|(p, _)| *p).collect();
    if let Some(plan) = &outline {
        plan.write(&mut pdf, &page_ids);
    }
    for (i, annot) in annots.iter().enumerate() {
        let key = structure.as_ref().and_then(|s| s.annot_key(i));
        annot.write(&mut pdf, &page_ids, key);
    }
    if let Some(plan) = &structure {
        plan.write(&mut pdf, &page_ids);
    }

    let bytes = pdf.finish();
    if tagged && !matches!(profile, PdfProfile::A1b | PdfProfile::X3) {
        /* Issue #360 — a tagged PDF 1.5+ file is written compactly: its
        plain dictionaries (the structure tree's dozens among them) in one
        compressed object stream, a cross-reference stream for the table
        (see `objstm`). PDF/A-1 and PDF/X-3 are PDF 1.4, which has
        neither; an untagged export keeps the classic layout, byte for
        byte. Issue #711 — `pack` relies on pdf-writer's own layout; if it
        ever refuses one, the unpacked file is the same valid PDF (only
        larger), so the export goes on with it and says so. */
        match objstm::pack(&bytes) {
            Ok(packed) => append_bytes(out, packed),
            Err(reason) => {
                report
                    .warnings
                    .push(PdfWarning::ObjectStreamsSkipped { reason });
                append_bytes(out, bytes);
            }
        }
    } else {
        append_bytes(out, bytes);
    }
    Ok(report)
}

/// Append `bytes` to `out` — moved, not copied, into an empty `out`: an
/// export with pictures can be hundreds of MiB (issue #710).
fn append_bytes(out: &mut Vec<u8>, bytes: Vec<u8>) {
    if out.is_empty() {
        *out = bytes;
    } else {
        out.extend_from_slice(&bytes);
    }
}

/// Issue #360 — `/Author`, `/Subject`, `/Keywords` from the document's
/// core properties (the caller writes `/Title`: X-3 always has one).
fn write_document_info(info: &mut pdf_writer::writers::DocumentInfo<'_>, meta: &DocumentMetadata) {
    if let Some(a) = &meta.author {
        info.author(TextStr(a));
    }
    if let Some(s) = &meta.subject {
        info.subject(TextStr(s));
    }
    if let Some(k) = &meta.keywords {
        info.keywords(TextStr(k));
    }
}

/// Issue #121 — one embedded image: its XObject ref, optional soft-mask
/// ref, resource name, the source bytes it was prepared from (the dedup
/// key) and its encoded streams.
struct ImageObj<'a> {
    id: Ref,
    smask: Option<Ref>,
    resource: String,
    source: Option<&'a [u8]>,
    /// Issue #934 — Word's washout ([`image_key`]).
    washed: bool,
    img: EncodedImage<'a>,
}

/// Issue #710 — an image in its final, compressed form: what the XObject
/// writer needs and nothing more. A decoded picture's raw samples (up to
/// [`MAX_IMAGE_PIXELS`] × 4 bytes) are deflated the moment it is prepared
/// and dropped, so an export never holds two pictures' raw samples.
struct EncodedImage<'a> {
    width: u32,
    height: u32,
    color: ImageColor,
    invert_cmyk: bool,
    /// `/DCTDecode`: the source JPEG itself, borrowed (issue #711 — no
    /// copy); `/FlateDecode`: the deflated samples.
    data: std::borrow::Cow<'a, [u8]>,
    filter: Filter,
    /// The deflated `/SMask` samples.
    alpha: Option<Vec<u8>>,
}

impl EncodedImage<'_> {
    /// Bytes this image adds to the file's streams.
    fn stream_bytes(&self) -> usize {
        self.data.len() + self.alpha.as_ref().map_or(0, Vec::len)
    }

    fn into_owned(self) -> EncodedImage<'static> {
        EncodedImage {
            width: self.width,
            height: self.height,
            color: self.color,
            invert_cmyk: self.invert_cmyk,
            data: self.data.into_owned().into(),
            filter: self.filter,
            alpha: self.alpha,
        }
    }
}

/// Issue #710 — what the pictures of one export have cost so far. One image
/// at a time: each is prepared, compressed ([`encode_image`]) and its raw
/// samples dropped before the next one is decoded; the two limits bound the
/// work and the file.
struct ImageBudget {
    pixels: u64,
    bytes: u64,
    max: (u64, u64),
}

impl ImageBudget {
    fn new() -> Self {
        ImageBudget {
            pixels: 0,
            bytes: 0,
            max: image::export_image_budgets(),
        }
    }

    fn encode<'a>(
        &mut self,
        file: &'a [u8],
        content_type: &str,
        (alpha, washed): (AlphaMode, bool),
    ) -> Result<EncodedImage<'a>, ImageSkipReason> {
        let over = |budget| Err(ImageSkipReason::ExportBudgetExhausted { budget });
        let img = if washed {
            let whole = image::prepare(file, content_type, AlphaMode::SoftMask)?;
            image::washed_out(whole, alpha)?
        } else {
            image::prepare(file, content_type, alpha)?
        };
        if img.encoding == ImageEncoding::Raw {
            self.pixels += u64::from(img.width) * u64::from(img.height);
            if self.pixels > self.max.0 {
                return over(ExportImageBudget::DecodedPixels);
            }
        }
        let encoded = encode_image(img, file);
        let size = encoded.stream_bytes() as u64;
        if self.bytes + size > self.max.1 {
            return over(ExportImageBudget::EmbeddedBytes);
        }
        self.bytes += size;
        Ok(encoded)
    }
}

/// Compress `img` (prepared from `source`) into its XObject streams.
fn encode_image(img: PreparedImage, source: &[u8]) -> EncodedImage<'_> {
    let (data, filter) = match img.encoding {
        ImageEncoding::Dct => (std::borrow::Cow::Borrowed(source), Filter::DctDecode),
        ImageEncoding::Raw => (
            std::borrow::Cow::Owned(deflate(&img.data)),
            Filter::FlateDecode,
        ),
    };
    EncodedImage {
        width: img.width,
        height: img.height,
        color: img.color,
        invert_cmyk: img.invert_cmyk,
        data,
        filter,
        alpha: img.alpha.as_deref().map(deflate),
    }
}

/// Issue #192 — the four inks of a printing house in a file whose output intent
/// is sRGB, which has no `DeviceCMYK`: a `DeviceN` space that says how they look
/// as `DeviceRGB`.
struct Inks {
    space: Ref,
    light: Ref,
}

/// What `cyan magenta yellow black` leave of red, green and blue: `(1 - ink) *
/// (1 - black)`, as the browser shows them.
const LIGHT_OF_INKS: &[u8] = b"{1 exch sub \
    exch 1 index mul 1 index exch sub 4 1 roll \
    exch 1 index mul 1 index exch sub 4 1 roll \
    exch 1 index mul 1 index exch sub 4 1 roll pop}";

impl Inks {
    fn write(&self, pdf: &mut Pdf) {
        let names = [&b"Cyan"[..], b"Magenta", b"Yellow", b"Black"].map(Name);
        let mut space = pdf.color_space(self.space).device_n(names);
        space.alternate_color_space().device_rgb();
        space.tint_ref(self.light);
        drop(space);
        let mut light = pdf.post_script_function(self.light, LIGHT_OF_INKS);
        light.domain([0.0, 1.0].repeat(4));
        light.range([0.0, 1.0].repeat(3));
    }
}

/// Issue #121 — write an image XObject (+ its `/SMask`). 8 bits per
/// component throughout; no `/Interpolate`, `/Alternates` or `/OPI`
/// (all forbidden or discouraged in PDF/A).
fn write_image_xobject(pdf: &mut Pdf, x: &ImageObj<'_>, inks: Option<&Inks>) {
    let img = &x.img;
    {
        let mut xo = pdf.image_xobject(x.id, &img.data);
        xo.filter(img.filter);
        xo.width(img.width as i32);
        xo.height(img.height as i32);
        match img.color {
            ImageColor::Gray => xo.color_space().device_gray(),
            ImageColor::Rgb => xo.color_space().device_rgb(),
            ImageColor::Cmyk => match inks {
                Some(inks) => {
                    xo.pair(Name(b"ColorSpace"), inks.space);
                }
                None => xo.color_space().device_cmyk(),
            },
        }
        xo.bits_per_component(8);
        if x.washed && img.filter == Filter::DctDecode {
            /* What a sample of 0 and one of 255 become; a reader cuts at 1. */
            let black = f32::from(engine::WASHOUT_BLACK) / 255.0;
            let white = black + engine::WASHOUT_STRENGTH;
            match (img.color, img.invert_cmyk) {
                (ImageColor::Gray, _) => xo.decode([black, white]),
                (ImageColor::Rgb, _) => xo.decode([black, white].repeat(3)),
                /* Ink, not light. */
                (ImageColor::Cmyk, false) => xo.decode([1.0 - white, 1.0 - black].repeat(4)),
                (ImageColor::Cmyk, true) => xo.decode([1.0 - black, 1.0 - white].repeat(4)),
            };
        } else if img.invert_cmyk {
            xo.decode([1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0]);
        }
        if let Some(sm) = x.smask {
            xo.s_mask(sm);
        }
    }
    if let (Some(sm), Some(z)) = (x.smask, img.alpha.as_ref()) {
        let mut mask = pdf.image_xobject(sm, z);
        mask.filter(Filter::FlateDecode);
        mask.width(img.width as i32);
        mask.height(img.height as i32);
        mask.color_space().device_gray();
        mask.bits_per_component(8);
    }
}

/// Issue #934 — ends the name of a washed-out picture: no relationship id
/// holds the character.
const WASHED: char = '\u{1}';

/// The name a picture goes by in this export: its relationship id. A washed-out
/// one is an image object of its own ([`image::washed_out`]; a JPEG stays the
/// file it is, its `/Decode` pales it): no transparency, so every profile takes
/// it.
fn image_key(rel_id: &str, washout: bool) -> Cow<'_, str> {
    if washout {
        Cow::Owned(format!("{rel_id}{WASHED}"))
    } else {
        Cow::Borrowed(rel_id)
    }
}

/// Issue #121 — relationship ids of every image `build_page_content` can
/// paint on `page`, in paint-walk order (duplicates kept; callers dedupe):
/// inline image glyphs in the body, header/footer bands, note bands and
/// visible text-box stories, then visible picture floats. Degenerate
/// (zero-area) objects paint nothing and are not collected. The pictures that
/// paint as drawings go to `drawn`.
fn page_image_rels<'a>(page: &'a PageBox, drawn: &mut Vec<&'a str>) -> Vec<Cow<'a, str>> {
    let mut rels: Vec<Cow<'a, str>> = Vec::new();
    let mut collect = |para: &'a ParagraphBox| {
        for line in &para.lines {
            for run in &line.runs {
                for g in &run.glyphs {
                    if let Some(picture) = &g.inline_picture
                        && let Some(rel) = picture.media_key()
                        && g.x_advance > 0.0
                        && g.inline_object_height > 0.0
                    {
                        if picture.drawing().is_some() {
                            drawn.push(rel);
                        } else {
                            rels.push(image_key(rel, picture.framing().washout));
                        }
                    }
                }
            }
        }
    };
    if let Some(hf) = &page.header {
        for_each_paragraph(&hf.blocks, &mut collect);
    }
    for_each_paragraph(&page.blocks, &mut collect);
    page.endnotes.for_each_paragraph(&mut collect);
    page.footnotes.for_each_paragraph(&mut collect);
    if let Some(hf) = &page.footer {
        for_each_paragraph(&hf.blocks, &mut collect);
    }
    let mut frame_floats: Vec<Cow<'a, str>> = Vec::new();
    for f in page.floats.iter().filter(|f| f.paints()) {
        if let Some(tb) = f.text_box.as_deref() {
            collect_frame_image_rels(tb, &mut collect, &mut frame_floats);
        }
    }
    let mut in_drawings: Vec<Cow<'a, str>> = Vec::new();
    for_each_drawing(page, &mut |d| {
        in_drawings.extend(d.images().map(|im| image_key(&im.media_key, im.washout)));
        for t in d.texts() {
            for_each_paragraph(&t.blocks, &mut collect);
        }
    });
    rels.extend(frame_floats);
    for f in page.floats.iter().filter(|f| f.paints()) {
        if f.text_box.is_some() {
            continue;
        }
        if f.drawing.is_none() {
            rels.push(image_key(&f.rel_id, f.framing.washout));
        } else if !f.rel_id.is_empty() {
            drawn.push(&f.rel_id);
        }
    }
    rels.extend(in_drawings);
    rels
}

/// Issue #856 — visit every drawing [`build_page_content`] can paint on
/// `page`: over the page colour, at a glyph of any story, as a visible float,
/// as the shape of a text box — and the drawings inside the text of those.
fn for_each_drawing<'a>(page: &'a PageBox, visit: &mut dyn FnMut(&'a DrawingBox)) {
    fn tree<'a>(d: &'a DrawingBox, visit: &mut dyn FnMut(&'a DrawingBox)) {
        visit(d);
        for t in d.texts() {
            for_each_paragraph(&t.blocks, &mut |p| in_paragraph(p, visit));
        }
    }
    fn in_paragraph<'a>(p: &'a ParagraphBox, visit: &mut dyn FnMut(&'a DrawingBox)) {
        for g in p.lines.iter().flat_map(|l| &l.runs).flat_map(|r| &r.glyphs) {
            if let Some(d) = g.inline_picture.as_ref().and_then(|p| p.drawing()) {
                tree(d, visit);
            }
        }
    }
    fn in_floats<'a>(floats: &'a [layout::FloatBox], visit: &mut dyn FnMut(&'a DrawingBox)) {
        for f in floats.iter().filter(|f| f.paints()) {
            if let Some(d) = f.drawing.as_deref() {
                tree(d, visit);
            }
            if let Some(tb) = f.text_box.as_deref() {
                for_each_paragraph(&tb.blocks, &mut |p| in_paragraph(p, visit));
                in_floats(&tb.floats, visit);
            }
        }
    }
    if let Some(fill) = page.decor.fill.as_deref() {
        tree(fill, visit);
    }
    for_each_paragraph(&page.blocks, &mut |p| in_paragraph(p, visit));
    for hf in [&page.header, &page.footer].into_iter().flatten() {
        for_each_paragraph(&hf.blocks, &mut |p| in_paragraph(p, visit));
    }
    page.footnotes
        .for_each_paragraph(&mut |p| in_paragraph(p, visit));
    page.endnotes
        .for_each_paragraph(&mut |p| in_paragraph(p, visit));
    in_floats(&page.floats, visit);
}

/// Issue #165 / #197 — the images one visible text-box frame paints:
/// inline image glyphs of its story, then (depth-first, bounded by the
/// layout's nesting cap) every visible float of the story — a nested
/// box recurses, a floating picture contributes its own rel id.
fn collect_frame_image_rels<'a>(
    tb: &'a layout::TextBoxFrame,
    collect: &mut dyn FnMut(&'a ParagraphBox),
    rels: &mut Vec<Cow<'a, str>>,
) {
    for_each_paragraph(&tb.blocks, &mut |p| collect(p));
    for f in tb.floats.iter().filter(|f| f.paints()) {
        match f.text_box.as_deref() {
            Some(inner) => collect_frame_image_rels(inner, collect, rels),
            None if f.drawing.is_some() => {}
            None => rels.push(image_key(&f.rel_id, f.framing.washout)),
        }
    }
}

/// Build the page content stream: one positioned glyph-show per glyph.
///
/// Glyphs are placed by an absolute text matrix rather than relying on the PDF
/// font's advances — our advances carry justification + Kashida adjustments the
/// font's own metrics do not.
///
/// Three passes per page so the text state machine and the graphics state
/// machine don't collide:
///
/// 1. **Shading.** Cell `<w:shd>` + paragraph `<w:pPr><w:shd>` fills as
///    `re` / `f` outside any text block.
/// 2. **Text.** Per paragraph: run highlight (`bg_color`) rects, then a
///    `BT`/`ET` block placing glyphs via an absolute text matrix, then
///    underline / strike decoration fills over the glyphs.
/// 3. **Borders.** Cell + table-outer + paragraph `<w:pBdr>` strokes.
///
/// The order mirrors `crates/render/src/scene.rs::paint_table` so PDF and
/// Canvas2D agree on layering: shading sits behind content, borders sit on
/// top.
#[cfg(test)]
fn build_content(page: &PageBox, font_objs: &[(String, FontObj)], fonts: &FontStack) -> Vec<u8> {
    build_content_noted(page, font_objs, fonts).0
}

/// [`build_content`] plus what the emitters noted (issue #681).
#[cfg(test)]
fn build_content_noted(
    page: &PageBox,
    font_objs: &[(String, FontObj)],
    fonts: &FontStack,
) -> (Vec<u8>, TextNotes) {
    let notes = RefCell::new(TextNotes::default());
    let content = build_page_content(
        page,
        &Res {
            fonts: font_objs,
            images: &HashMap::new(),
            color: &HashMap::new(),
            stack: fonts,
            sem: None,
            to_unicode: &HashMap::new(),
            slots: &HashMap::new(),
            para_texts: &[],
            notes: &notes,
            drawings: &RefCell::new(drawing::DrawingResources::new(false)),
            units: BorderUnits::PDF,
        },
    );
    (content, notes.into_inner())
}

fn build_page_content(page: &PageBox, res: &Res<'_>) -> Vec<u8> {
    let page_h = page.size.height;
    let patterns = layout::PatternBudget::page();
    let units = BorderUnits::PDF.within(&patterns);
    let res = &Res { units, ..*res };
    let content_x = page.margins.left;
    let content_y = page.margins.top;
    let mut content = Content::new();

    /* Issue #860 — the page colour, edge to edge, under everything. */
    let paper = res.drawings.borrow().paper();
    if let Some([r, g, b]) = paper {
        decoration_pass(&mut content, res, |c| {
            c.save_state();
            let unit = |v: u8| f32::from(v) / 255.0;
            c.set_fill_rgb(unit(r), unit(g), unit(b));
            c.rect(0.0, 0.0, page.size.width, page_h);
            c.fill_nonzero();
            c.restore_state();
        });
    }
    /* Issue #935 — what the document has over it. */
    if let Some(fill) = page.decor.fill.as_deref() {
        artifact_begin(&mut content, res, ArtifactKind::Decoration);
        drawing::emit_drawing(&mut content, page_h, fill, 0.0, 0.0, res);
        artifact_end(&mut content, res);
    }
    /* Issue #1009 — the header and the footer whole, then the body:
    `FloatLayer`, as in scene.rs. */
    emit_floats(&mut content, page, FloatLayer::BandBehind, res);
    /* Issue #328 — a `w:zOrder="back"` page border under everything. */
    if let Some(b) = page.decor.borders.as_ref().filter(|b| b.behind) {
        decoration_pass(&mut content, res, |c| {
            emit_page_borders(c, page_h, b, units)
        });
    }

    /* Issue #71 — the bands BEFORE the body (mirrors
    `render/scene.rs::build_document_scene`). Their origins come from the
    SAME shared placement methods the canvas paints with. */
    for (band, band_top, kind) in [
        (&page.header, page.header_band_top(), ArtifactKind::Header),
        (&page.footer, page.footer_band_top(), ArtifactKind::Footer),
    ] {
        let Some(hf) = band else { continue };
        /* Issue #360 — a header band (page numbers included) is a
        pagination artifact in a tagged export. */
        artifact_begin(&mut content, res, kind);
        emit_band_blocks(&mut content, page_h, content_x, band_top, &hf.blocks, res);
        artifact_end(&mut content, res);
        let y = page_h - band_top;
        let covered = [0.0, y - hf.content_height(), page.size.width, y];
        res.drawings.borrow_mut().cover(covered);
    }
    emit_floats(&mut content, page, FloatLayer::BandFront, res);
    emit_floats(&mut content, page, FloatLayer::BodyBehind, res);
    res.drawings.borrow_mut().begin_text();

    /* Pass 1 — cell + paragraph shading. */
    decoration_pass(&mut content, res, |c| {
        for i in 0..page.blocks.len() {
            emit_block_shading(
                c,
                page_h,
                [content_x, content_y],
                &page.blocks,
                i,
                None,
                units,
            );
        }
    });

    /* Pass 2 — every paragraph's highlights + glyphs + decorations
    (top-level + cell content), in document order. */
    for block in &page.blocks {
        match block {
            LayoutBlock::Paragraph(p) => {
                emit_paragraph_text(&mut content, page_h, content_x, content_y, p, res);
            }
            LayoutBlock::Table(t) => {
                emit_table_text(&mut content, page_h, content_x, content_y, t, res);
            }
        }
    }

    /* Pass 3 — cell + table-outer + paragraph borders. */
    decoration_pass(&mut content, res, |c| {
        for i in 0..page.blocks.len() {
            emit_block_borders(
                c,
                page_h,
                [content_x, content_y],
                &page.blocks,
                i,
                None,
                units,
            );
        }
    });

    /* Issue #328 — line numbers: real glyphs (copyable, /ToUnicode
    mapped) but never document content — one layout artifact. */
    if !page.decor.line_numbers.is_empty() {
        artifact_begin(&mut content, res, ArtifactKind::Layout);
        content.begin_text();
        for n in &page.decor.line_numbers {
            show_own_text(&mut content, page_h, (&n.line, &n.text), [0.0, 0.0], res);
        }
        content.end_text();
        artifact_end(&mut content, res);
    }

    /* Issue #460 — `<w:cols w:sep>`: the line between columns, from the
    page's column regions (the SAME rules scene.rs paints); a layout
    artifact, never content. Nothing is written without a separator. */
    let column_rules: Vec<(f32, f32, f32)> = page
        .decor
        .columns
        .iter()
        .flat_map(|r| r.separator_rules())
        .collect();
    if !column_rules.is_empty() {
        artifact_begin(&mut content, res, ArtifactKind::Layout);
        content.save_state();
        content.set_fill_rgb(0.0, 0.0, 0.0);
        let rule_w = layout::COLUMN_RULE_WIDTH * page.scale;
        for (x, y0, y1) in column_rules {
            content.rect(
                content_x + x - rule_w / 2.0,
                page_h - (content_y + y1),
                rule_w,
                y1 - y0,
            );
        }
        content.fill_nonzero();
        content.restore_state();
        artifact_end(&mut content, res);
    }

    /* Issue #47 — the bars beside changed lines, where scene.rs paints
    them. */
    let change_bars = page.change_bars();
    if !change_bars.bars.is_empty() {
        artifact_begin(&mut content, res, ArtifactKind::Layout);
        content.save_state();
        let [r, g, b] = [0, 1, 2].map(|i| f32::from(change_bars.color[i]) / 255.0);
        content.set_fill_rgb(r, g, b);
        for &(x, y, w, h) in &change_bars.bars {
            content.rect(x, page_h - (y + h), w, h);
        }
        content.fill_nonzero();
        content.restore_state();
        artifact_end(&mut content, res);
    }

    /* Issue #80 — note bands at the paginator's `NoteBand::y` (the
    SAME placement scene.rs paints): the separator's line (issue #928) +
    every entry's blocks. */
    for band in [&page.endnotes, &page.footnotes] {
        let band_top = band.y;
        for (rule_x, rule_y, rule_w, rule_h) in band.separator_rules(page) {
            artifact_begin(&mut content, res, ArtifactKind::Layout);
            content.save_state();
            content.set_fill_rgb(
                0x55 as f32 / 255.0,
                0x55 as f32 / 255.0,
                0x55 as f32 / 255.0,
            );
            content.rect(rule_x, page_h - (rule_y + rule_h), rule_w, rule_h);
            content.fill_nonzero();
            content.restore_state();
            artifact_end(&mut content, res);
        }
        /* Issue #722 — the lines between columns of notes. */
        let rules = band.column_rules(page);
        if !rules.is_empty() {
            artifact_begin(&mut content, res, ArtifactKind::Layout);
            content.save_state();
            content.set_fill_rgb(0.0, 0.0, 0.0);
            for (x, y, w, h) in rules {
                content.rect(x, page_h - (y + h), w, h);
            }
            content.fill_nonzero();
            content.restore_state();
            artifact_end(&mut content, res);
        }
        for entry in &band.entries {
            let entry_x = content_x + entry.origin.x;
            let entry_top = band_top + entry.origin.y;
            decoration_pass(&mut content, res, |c| {
                for i in 0..entry.blocks.len() {
                    emit_block_shading(
                        c,
                        page_h,
                        [entry_x, entry_top],
                        &entry.blocks,
                        i,
                        None,
                        units,
                    );
                }
            });
            for block in &entry.blocks {
                match block {
                    LayoutBlock::Paragraph(p) => {
                        emit_paragraph_text(&mut content, page_h, entry_x, entry_top, p, res);
                    }
                    LayoutBlock::Table(t) => {
                        emit_table_text(&mut content, page_h, entry_x, entry_top, t, res);
                    }
                }
            }
            decoration_pass(&mut content, res, |c| {
                for i in 0..entry.blocks.len() {
                    emit_block_borders(
                        c,
                        page_h,
                        [entry_x, entry_top],
                        &entry.blocks,
                        i,
                        None,
                        units,
                    );
                }
            });
        }
    }

    /* Issue #83 / #121 — what floats in front of the body closes the page. */
    emit_floats(&mut content, page, FloatLayer::BodyFront, res);
    /* Issue #328 — the default (`front`) page border, over the text. */
    if let Some(b) = page.decor.borders.as_ref().filter(|b| !b.behind) {
        decoration_pass(&mut content, res, |c| {
            emit_page_borders(c, page_h, b, units)
        });
    }

    content.finish().to_vec()
}

/// Issue #328 — the `<w:pgBorders>` box through the table / paragraph
/// border stroker (the scene's `paint_page_borders` twin).
fn emit_page_borders(
    content: &mut Content,
    page_h: f32,
    b: &layout::PageBorderBox,
    units: BorderUnits<'_>,
) {
    stroke_borders(content, page_h, |emit| b.pieces(0.0, units, emit));
}

/// Issue #83 / #121 / #165 — one layer of the page's floating objects.
fn emit_floats(content: &mut Content, page: &PageBox, layer: FloatLayer, res: &Res<'_>) {
    let hosts = AnchorBlocks {
        body: &page.blocks,
        header: page.header.as_ref().map_or(&[], |b| &b.blocks),
        footer: page.footer.as_ref().map_or(&[], |b| &b.blocks),
    };
    emit_float_group(
        content,
        page.size.height,
        &page.floats,
        hosts,
        0.0,
        0.0,
        layer,
        res,
    );
}

/// Issue #360 — open an artifact sequence (no-op unless tagged).
fn artifact_begin(content: &mut Content, res: &Res<'_>, kind: ArtifactKind) {
    if let Some(sem) = res.sem {
        sem.begin_artifact(content, kind);
    }
}

/// Issue #360 — close the artifact sequence [`artifact_begin`] opened.
fn artifact_end(content: &mut Content, res: &Res<'_>) {
    if let Some(sem) = res.sem {
        sem.end_artifact(content);
    }
}

/// Issue #360 — run a pure decoration pass (shading, borders), in a
/// tagged export wrapped in an artifact sequence — only when it paints
/// something: the pass is probed into a scratch stream first, so a page
/// without shading writes no empty `/Artifact BMC EMC`. Untagged (or
/// inside a header / footer artifact) it simply runs.
fn decoration_pass(content: &mut Content, res: &Res<'_>, pass: impl Fn(&mut Content)) {
    if res.sem.is_some_and(|s| s.tagging()) {
        let mut probe = Content::new();
        pass(&mut probe);
        if probe.finish().is_empty() {
            return;
        }
        artifact_begin(content, res, ArtifactKind::Decoration);
        pass(content);
        artifact_end(content, res);
    } else {
        pass(content);
    }
}

/// The blocks the anchors of a group of floats index: the page's and its
/// bands', or a text box story's for a nested group.
#[derive(Clone, Copy)]
struct AnchorBlocks<'a> {
    body: &'a [LayoutBlock],
    header: &'a [LayoutBlock],
    footer: &'a [LayoutBlock],
}

/// Issue #360 — the source paragraph a float is anchored in.
fn anchor_paragraph(hosts: AnchorBlocks<'_>, anchor: &layout::FloatAnchorRef) -> Option<u32> {
    match anchor {
        layout::FloatAnchorRef::Body { .. } => anchor.paragraph_id(hosts.body),
        layout::FloatAnchorRef::Header { .. } => anchor.paragraph_id(hosts.header),
        layout::FloatAnchorRef::Footer { .. } => anchor.paragraph_id(hosts.footer),
    }
}

/// One z-order group of `floats` whose origins are relative to
/// `(base_x, base_y)` in layout space — the page for page floats, the
/// parent's content rect for nested boxes (issue #165). A picture paints
/// its image XObject into the float's wrap-independent rect (issue #121);
/// a text box paints shape fill, the story clipped to the shape rect
/// (with its own nested boxes), outline (issue #83).
#[allow(clippy::too_many_arguments)]
fn emit_float_group(
    content: &mut Content,
    page_h: f32,
    floats: &[layout::FloatBox],
    hosts: AnchorBlocks<'_>,
    base_x: f32,
    base_y: f32,
    layer: FloatLayer,
    res: &Res<'_>,
) {
    for f in layer.of(floats) {
        /* Issue #360 — a float anchored in a header / footer band is part
        of that pagination artifact. */
        let band = match f.anchor {
            layout::FloatAnchorRef::Header { .. } => Some(ArtifactKind::Header),
            layout::FloatAnchorRef::Footer { .. } => Some(ArtifactKind::Footer),
            layout::FloatAnchorRef::Body { .. } => None,
        };
        if let Some(kind) = band {
            artifact_begin(content, res, kind);
        }
        let anchor = anchor_paragraph(hosts, &f.anchor);
        let (at, size) = f.painted_rect();
        let (x, y) = (base_x + at.x, page_h - (base_y + at.y));
        let covered = [x, y - size.height, x + size.width, y];
        if let (Some(sem), None) = (res.sem, &f.text_box) {
            sem.object_placed(anchor, f.at, covered);
        }
        match (f.text_box.as_deref(), f.drawing.as_deref()) {
            (Some(tb), _) => emit_text_box(content, page_h, f, tb, base_x, base_y, res),
            (None, Some(d)) => {
                let (x, y) = (base_x + f.origin.x, base_y + f.origin.y);
                let place = [x, y, f.size.width, f.size.height];
                emit_figure_drawing(content, page_h, d, place, &f.framing, (anchor, f.at), res);
            }
            (None, None) => {
                let mark = figure_begin(content, res, &f.rel_id, &f.framing, anchor, f.at);
                emit_image(
                    content,
                    page_h,
                    &f.rel_id,
                    [
                        base_x + f.origin.x,
                        base_y + f.origin.y,
                        f.size.width,
                        f.size.height,
                    ],
                    &f.framing,
                    res,
                );
                if let Some(sem) = res.sem {
                    sem.figure_end(content, mark);
                }
                res.drawings.borrow_mut().cover(covered);
            }
        }
        if band.is_some() {
            artifact_end(content, res);
        }
    }
}

/// Issue #360 — mark a picture about to paint as a `Figure` (or, when
/// decorative, an artifact). Nothing for an image the exporter could not
/// embed — it paints nothing.
fn figure_begin(
    content: &mut Content,
    res: &Res<'_>,
    rel_id: &str,
    framing: &engine::ImageFraming,
    parent: Option<u32>,
    at: u32,
) -> FigureMark {
    match res.sem {
        Some(sem)
            if res
                .images
                .contains_key(image_key(rel_id, framing.washout).as_ref()) =>
        {
            let meta = object_semantics(sem, parent, at);
            sem.figure_begin(content, rel_id, parent, at, meta)
        }
        _ => FigureMark::None,
    }
}

/// The side-table entry of the object at byte `at` of paragraph `parent`.
fn object_semantics<'s>(
    sem: &semantic::SemCtx<'s>,
    parent: Option<u32>,
    at: u32,
) -> Option<&'s semantic::ObjectSemantics> {
    sem.sem
        .paragraph(parent?)
        .and_then(|m| m.objects.iter().find(|o| o.at == at))
}

/// Issue #856 — paint a drawing in the layout rect `[x, top, w, h]` as one
/// figure with the alternate text the document gives it (or, when decorative,
/// as an artifact); its text is part of the figure. The object stands at byte
/// `at` of paragraph `parent`; `framing` is a picture's (issue #1082).
fn emit_figure_drawing(
    content: &mut Content,
    page_h: f32,
    d: &DrawingBox,
    place: [f32; 4],
    framing: &engine::ImageFraming,
    (parent, at): (Option<u32>, u32),
    res: &Res<'_>,
) {
    let mark = match res.sem {
        Some(sem) => sem.figure_begin(content, "", parent, at, object_semantics(sem, parent, at)),
        None => FigureMark::None,
    };
    drawing::emit_framed(content, page_h, d, place, framing, res);
    if let Some(sem) = res.sem {
        sem.figure_end(content, mark);
    }
}

/// Issue #121 — paint one image XObject into a layout-space rect
/// `[x, top, w, h]` (`x`, `top` = the rect's top-left, y-down). The image unit square is
/// mapped by one `cm`: scale to `w`×`h`, translate to the rect's PDF-space
/// bottom-left (`page_h - (top + h)`). An image the exporter could not
/// embed (missing / unsupported / corrupt media) paints nothing.
///
/// Issue #191 — `[x, top, w, h]` is the picture's UNROTATED frame. A turned
/// or mirrored picture maps the unit square onto the turned frame instead
/// ([`turned_unit_square`]); a cropped one clips to that square (the frame)
/// and places the WHOLE image so that its crop window fills it — the XObject
/// stays shared and complete. All of it sits between the same `q` / `Q`, so a
/// tagged export's marked content is unchanged.
fn emit_image(
    content: &mut Content,
    page_h: f32,
    rel_id: &str,
    [x, top, w, h]: [f32; 4],
    framing: &engine::ImageFraming,
    res: &Res<'_>,
) {
    let Some(name) = res.images.get(image_key(rel_id, framing.washout).as_ref()) else {
        return;
    };
    /* Issue #681 — a non-finite operand would make the page unreadable. */
    if !(w > 0.0 && h > 0.0 && x.is_finite() && top.is_finite() && w.is_finite() && h.is_finite()) {
        return;
    }
    if framing.crop.picture_rect().is_none() {
        /* The crop leaves nothing to show. */
        return;
    }
    content.save_state();
    if framing.is_upright() {
        content.transform([w, 0.0, 0.0, h, x, page_h - (top + h)]);
    } else {
        content.transform(turned_unit_square(framing, [x, top, w, h], page_h));
    }
    show_cropped(content, name, &framing.crop);
    content.restore_state();
}

/// Issue #191 — paint the image `name` in the frame that is the current unit
/// square (y up): whole, or the window its crop leaves. The caller has saved
/// the graphics state.
fn show_cropped(content: &mut Content, name: &str, crop: &engine::ImageCrop) {
    let Some([px, py, pw, ph]) = crop.picture_rect() else {
        return;
    };
    if !crop.is_none() {
        content.rect(0.0, 0.0, 1.0, 1.0);
        content.clip_nonzero();
        content.end_path();
        /* The image's own unit square in the frame's, y up: `py` counts from
        the frame's top. */
        content.transform([
            pw as f32,
            0.0,
            0.0,
            ph as f32,
            px as f32,
            (1.0 - py - ph) as f32,
        ]);
    }
    content.x_object(Name(name.as_bytes()));
}

/// Issue #191 — the matrix taking the image unit square (y up) onto the frame
/// `[x, top, w, h]` (layout space) mirrored, then turned clockwise about its
/// centre.
fn turned_unit_square(
    framing: &engine::ImageFraming,
    [x, top, w, h]: [f32; 4],
    page_h: f32,
) -> [f32; 6] {
    let [a, b, c, d] = framing.matrix_y_down();
    let (w, h) = (f64::from(w), f64::from(h));
    let cx = f64::from(x) + w / 2.0;
    let cy = f64::from(page_h) - (f64::from(top) + h / 2.0);
    /* The layout matrix is y-down; PDF's y axis points up, which negates
    the two terms that mix the axes. */
    let [a, b, c, d] = [a * w, -b * w, -c * h, d * h];
    [a, b, c, d, cx - (a + c) / 2.0, cy - (b + d) / 2.0].map(|v| v as f32)
}

/// Issue #83 — one text box: shape fill, the clipped story (with its
/// nested boxes — the `behindDoc` group under the story text, the rest
/// over it, issue #165), outline. Origins are relative to
/// `(base_x, base_y)` in layout space.
fn emit_text_box(
    content: &mut Content,
    page_h: f32,
    f: &layout::FloatBox,
    tb: &layout::TextBoxFrame,
    base_x: f32,
    base_y: f32,
    res: &Res<'_>,
) {
    let (x, w, h) = (base_x + f.origin.x, f.size.width, f.size.height);
    let pdf_y = page_h - (base_y + f.origin.y + h);
    /* Issue #856 — a shape that is no plain rectangle: its own geometry,
    under the story, an artifact like the rectangle's fill and line. */
    if let Some(d) = f.drawing.as_deref() {
        artifact_begin(content, res, ArtifactKind::Decoration);
        drawing::emit_drawing(content, page_h, d, x, base_y + f.origin.y, res);
        artifact_end(content, res);
    }
    if let Some([r, g, b, _]) = tb.source.fill {
        artifact_begin(content, res, ArtifactKind::Decoration);
        content.save_state();
        content.set_fill_rgb(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        );
        content.rect(x, pdf_y, w, h);
        content.fill_nonzero();
        content.restore_state();
        artifact_end(content, res);
    }
    /* Not before its own shape: that one lies over what was there. */
    let covered = [x, pdf_y, x + w, pdf_y + h];
    res.drawings.borrow_mut().cover(covered);
    if let Some((origin, _)) = f.text_box_content_rect() {
        let (cx, cy) = (base_x + origin.x, base_y + origin.y);
        content.save_state();
        content.rect(x, pdf_y, w, h);
        content.clip_nonzero();
        content.end_path();
        let hosts = AnchorBlocks {
            body: &tb.blocks,
            header: &[],
            footer: &[],
        };
        let group = |content: &mut Content, layer| {
            emit_float_group(content, page_h, &tb.floats, hosts, cx, cy, layer, res);
        };
        group(content, FloatLayer::BodyBehind);
        decoration_pass(content, res, |c| {
            for i in 0..tb.blocks.len() {
                emit_block_shading(c, page_h, [cx, cy], &tb.blocks, i, None, res.units);
            }
        });
        let limit = f.origin.y + h - origin.y;
        for block in &tb.blocks {
            match shown_above(block, limit).as_deref() {
                Some(LayoutBlock::Paragraph(p)) => {
                    emit_paragraph_text(content, page_h, cx, cy, p, res);
                }
                Some(LayoutBlock::Table(t)) => {
                    emit_table_text(content, page_h, cx, cy, t, res);
                }
                None => {}
            }
        }
        decoration_pass(content, res, |c| {
            for i in 0..tb.blocks.len() {
                emit_block_borders(c, page_h, [cx, cy], &tb.blocks, i, None, res.units);
            }
        });
        group(content, FloatLayer::BodyFront);
        content.restore_state();
    }
    if let Some(([r, g, b, _], lw)) = tb.source.outline
        && lw > 0.0
    {
        artifact_begin(content, res, ArtifactKind::Decoration);
        content.save_state();
        content.set_stroke_rgb(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        );
        content.set_line_width(lw);
        content.rect(x, pdf_y, w, h);
        content.stroke();
        content.restore_state();
        artifact_end(content, res);
    }
}

/// `block` as far as a box shows it that ends at `limit` and does not grow:
/// without the lines, and the rows of a table, that begin below it (the canvas
/// leaves the same lines out). A clip alone hides them from the eye only: a
/// search finds them, a screen reader reads them, and a link in them is a
/// place to click on over whatever stands below the box.
fn shown_above(block: &LayoutBlock, limit: f32) -> Option<Cow<'_, LayoutBlock>> {
    if let LayoutBlock::Table(t) = block {
        let above = |row: &&layout::TableRowBox| t.origin.y + row.origin.y < limit;
        let shown = t.rows.iter().take_while(above).count();
        if shown == t.rows.len() {
            return Some(Cow::Borrowed(block));
        }
        let mut cut = t.clone();
        cut.rows.truncate(shown);
        return (shown > 0).then(|| Cow::Owned(LayoutBlock::Table(cut)));
    }
    let mut cut = block.clip_lines_at(limit);
    if let Some(LayoutBlock::Paragraph(p)) = &mut cut
        && p.lines.is_empty()
    {
        p.marker = None;
    }
    Some(cut.map_or(Cow::Borrowed(block), Cow::Owned))
}

/// Issue #71 — one header/footer band: the same shading → text →
/// borders pass ordering the body uses, at the band's own origin.
fn emit_band_blocks(
    content: &mut Content,
    page_h: f32,
    band_x: f32,
    band_y: f32,
    blocks: &[LayoutBlock],
    res: &Res<'_>,
) {
    for i in 0..blocks.len() {
        emit_block_shading(
            content,
            page_h,
            [band_x, band_y],
            blocks,
            i,
            None,
            res.units,
        );
    }
    for block in blocks {
        match block {
            LayoutBlock::Paragraph(p) => {
                emit_paragraph_text(content, page_h, band_x, band_y, p, res);
            }
            LayoutBlock::Table(t) => {
                emit_table_text(content, page_h, band_x, band_y, t, res);
            }
        }
    }
    for i in 0..blocks.len() {
        emit_block_borders(
            content,
            page_h,
            [band_x, band_y],
            blocks,
            i,
            None,
            res.units,
        );
    }
}

/// Pass 1 dispatcher — shading fills for `blocks[i]` (recurses into
/// cells). `clip` is the horizontal extent paragraph borders may paint in
/// (`layout::paragraph_decor`).
fn emit_block_shading(
    content: &mut Content,
    page_h: f32,
    [origin_x, origin_y]: [f32; 2],
    blocks: &[LayoutBlock],
    i: usize,
    clip: Option<(f32, f32)>,
    units: BorderUnits<'_>,
) {
    if let LayoutBlock::Table(t) = &blocks[i] {
        return emit_table_shading(content, page_h, [origin_x, origin_y], t, units);
    }
    /* `<w:pPr><w:shd>` — the rects `render/scene.rs` fills, borders and
    glyphs drawn on top in the later passes. */
    let decor = layout::paragraph_decor(blocks, i, units, clip);
    for ([x0, y0, x1, y1], shade) in decor.fills {
        let area = [origin_x + x0, origin_y + y0, origin_x + x1, origin_y + y1];
        drawing::emit_shade(content, page_h, area, shade, units);
    }
    /* Issue #880 — the lines of bar tab stops belong to this pass: the text
    runs over them. */
    stroke_borders(content, page_h, |emit| {
        for e in &decor.bars {
            e.pieces([origin_x, origin_y], units, emit);
        }
    });
}

/// Pass 3 dispatcher — border strokes for `blocks[i]` (recurses into
/// cells). `<w:pPr><w:pBdr>`: the edges `render/scene.rs` paints — one box
/// for a run of identically bordered paragraphs (issue #648) — through the
/// table edges' stroker.
fn emit_block_borders(
    content: &mut Content,
    page_h: f32,
    [origin_x, origin_y]: [f32; 2],
    blocks: &[LayoutBlock],
    i: usize,
    clip: Option<(f32, f32)>,
    units: BorderUnits<'_>,
) {
    if let LayoutBlock::Table(t) = &blocks[i] {
        return emit_table_borders(content, page_h, [origin_x, origin_y], t, units);
    }
    let edges = layout::paragraph_decor(blocks, i, units, clip).edges;
    stroke_borders(content, page_h, |emit| {
        for e in &edges {
            e.pieces([origin_x, origin_y], units, emit);
        }
    });
}

/// Emit text for one `ParagraphBox`. `origin_x` / `origin_y` are the
/// containing block's origin in absolute layout-px (top-left); the
/// paragraph's own origin is added on top. PDF y is bottom-up — every
/// glyph's y inverts via `page_h - layout_y`.
///
/// Three sub-passes mirror `render/scene.rs::paint_paragraph` layering:
/// run highlight rects first (behind the glyphs), then the glyphs of the
/// number and the lines in one `BT`/`ET` block, then underline / strike fills
/// on top.
fn emit_paragraph_text(
    content: &mut Content,
    page_h: f32,
    origin_x: f32,
    origin_y: f32,
    para: &ParagraphBox,
    res: &Res<'_>,
) {
    let para_x = origin_x + para.origin.x;
    let para_y = origin_y + para.origin.y;
    let id = para.source_paragraph_id;
    if let Some(sem) = res.sem {
        let outer = res.drawings.borrow().outer;
        sem.paragraph_placed(para, para_x, para_y, outer);
    }
    /* Issue #360 — in a tagged export the highlight, leader and
    decoration passes are artifacts; the marker and line glyphs are the
    paragraph's (or its links') marked content. */
    let tagging = res.sem.is_some_and(|s| s.tagging());
    let runs = || {
        let lines = para.painted_lines();
        lines.flat_map(|(line, _)| line.runs.iter())
    };

    /* Background highlights — a run's `bg_color` fills the line's full
    height across the run's advance so adjacent highlights tile. */
    let highlights = tagging && runs().any(|r| r.attrs.bg_color.is_some() && run_advance(r) > 0.0);
    if highlights {
        artifact_begin(content, res, ArtifactKind::Decoration);
    }
    for (line, from) in para.painted_lines() {
        let line_x = para_x + from.x + line.origin.x;
        let line_top = para_y + from.y + line.origin.y;
        let mut pen = 0.0_f32;
        for run in &line.runs {
            let advance = run_advance(run);
            if let Some([r, g, b, _]) = run.attrs.bg_color
                && advance > 0.0
            {
                content.set_fill_rgb(
                    f32::from(r) / 255.0,
                    f32::from(g) / 255.0,
                    f32::from(b) / 255.0,
                );
                content.rect(
                    line_x + pen,
                    page_h - (line_top + line.height),
                    advance,
                    line.height,
                );
                content.fill_nonzero();
            }
            pen += advance;
        }
    }
    if highlights {
        artifact_end(content, res);
    }

    /* Issue #121 — inline images (and, issue #856, drawings), over the
    highlights and under the glyphs. Same rect as
    `render/scene.rs::paint_paragraph`: where the frame stands in the room the
    LINE keeps for it (`PositionedGlyph::picture_frame_at`, issue #1276). */
    for line in &para.lines {
        let line_x = para_x + line.origin.x;
        let baseline = para_y + line.origin.y + line.baseline;
        let mut pen = 0.0_f32;
        for run in &line.runs {
            for glyph in &run.glyphs {
                let at = run.source_range.start + glyph.cluster;
                let h = glyph.inline_object_height;
                if let Some(picture) = &glyph.inline_picture {
                    let (from, size, framing) = glyph.picture_frame_at(line_x + pen, baseline);
                    let place = [from.x, from.y, size.width, size.height];
                    if let Some(d) = picture.drawing() {
                        let object = (Some(id), at);
                        emit_figure_drawing(content, page_h, d, place, &framing, object, res);
                    } else {
                        let rel = picture.media_key().unwrap_or_default();
                        let mark = if h > 0.0 && glyph.x_advance > 0.0 {
                            figure_begin(content, res, rel, &picture.framing(), Some(id), at)
                        } else {
                            FigureMark::None
                        };
                        emit_image(content, page_h, rel, place, &framing, res);
                        if let Some(sem) = res.sem {
                            sem.figure_end(content, mark);
                        }
                    }
                }
                pen += glyph.x_advance;
            }
        }
    }

    content.begin_text();
    if let Some(marker) = &para.marker {
        let labeled = res.sem.is_some_and(|s| s.label_begin(content, id));
        let own = (&marker.line, &marker.text[..]);
        show_own_text(content, page_h, own, [para_x, para_y], res);
        if labeled && let Some(sem) = res.sem {
            sem.label_end(content);
        }
    }
    let text = text_map::paragraph_text(para, res.para_texts);
    if let Some(sem) = res.sem {
        sem.text_begin(para, text);
    }
    for line in &para.lines {
        let line_x = para_x + line.origin.x;
        /* Layout-space baseline — distance down from the page top. */
        let baseline = para_y + line.origin.y + line.baseline;
        let line_fonts = line_font::of(line, res);
        let mut pen = 0.0_f32;
        let mut guided = None;
        let mut shown: Vec<u32> = Vec::new();
        for (i, run) in line.runs.iter().enumerate() {
            /* Issue #1189 — small text over a word is read behind it. */
            let over = guide_over(line, run);
            if over != guided {
                show_guide(content, page_h, guided, [line_x, baseline], &mut shown, res);
                guided = over;
            }
            if let (Some(guide), Some(sem)) = (over, res.sem) {
                sem.word_begin(content, guide.word.start);
            }
            if let Some(math) = &run.math {
                let at = [line_x + pen, baseline - run.attrs.baseline_shift_px];
                let byte = run.source_range.start;
                formula::show(content, page_h, math, id, byte, at, res);
                pen += run_advance(run);
                continue;
            }
            let src = RunSource::body(text, line, run, res.stack);
            let font = line_fonts.get(i).copied().flatten();
            pen += show_run(
                content,
                page_h,
                run,
                &src,
                [line_x + pen, baseline],
                font,
                res,
            );
        }
        show_guide(content, page_h, guided, [line_x, baseline], &mut shown, res);
    }
    if let Some(sem) = res.sem {
        sem.text_end(content);
    }
    content.end_text();
    formula::rules(content, page_h, para, para_x, para_y, res);

    /* Issue #861 — colour emoji: their pictures, over their text layer. */
    decoration_pass(content, res, |c| {
        color_glyphs::paint(c, page_h, para, [para_x, para_y], res);
    });
    decoration_pass(content, res, |c| {
        check_boxes::paint(c, page_h, para, [para_x, para_y]);
    });

    /* Issue #144 — tab leaders (`<w:tab w:leader>`, e.g. TOC dot
    leaders). `show_run` draws nothing for a leadered tab glyph (see
    above); its fill is painted here instead, outside any `BT`/`ET`
    block — `re`/`f` (and the leader glyphs' own nested `BT`/`ET`) are
    not legal *inside* the paragraph's main text object. Dot / hyphen /
    underscore tile REAL repeated glyphs from the run's own font (so PDF
    text extraction returns the leader characters, matching what a
    viewer copies out of Word); heavy / middleDot — and any font that
    can't shape the fill character — fall back to a plain filled rule,
    the PDF twin of `render/scene.rs::push_tab_leader`. */
    let leaders = tagging && runs().any(|r| r.glyphs.iter().any(|g| g.leader.is_some()));
    if leaders {
        artifact_begin(content, res, ArtifactKind::Decoration);
    }
    for line in &para.lines {
        let line_x = para_x + line.origin.x;
        let baseline = para_y + line.origin.y + line.baseline;
        let mut pen = 0.0_f32;
        for run in &line.runs {
            for glyph in &run.glyphs {
                let x0 = line_x + pen;
                let x1 = x0 + glyph.x_advance;
                if let Some(kind) = glyph.leader {
                    let [r, g, b, _] = run.attrs.color;
                    content.set_fill_rgb(
                        f32::from(r) / 255.0,
                        f32::from(g) / 255.0,
                        f32::from(b) / 255.0,
                    );
                    let mut drew = false;
                    if let Some(ch) = leader_fill_char(kind)
                        && let Some(face) = res.stack.face(&run.font)
                        && let Some((_, fo)) = res.fonts.iter().find(|(id, _)| id == &run.font)
                    {
                        let font = LeaderFont {
                            face,
                            fo,
                            px_size: run.attrs.px_size,
                        };
                        drew = emit_tab_leader_glyphs(content, page_h, &font, ch, x0, x1, baseline);
                    }
                    if !drew {
                        emit_tab_leader_rule(
                            content,
                            page_h,
                            kind,
                            x0,
                            x1,
                            baseline,
                            run.attrs.px_size,
                        );
                    }
                }
                pen += glyph.x_advance;
            }
        }
    }
    if leaders {
        artifact_end(content, res);
    }

    /* Decoration fills — over the glyphs, same metrics as
    `render/scene.rs`: the underline just below the line's baseline, the
    strike ~a quarter em above the run's own (issue #1208), thickness
    scaling with the px size. */
    let decorations = tagging
        && runs()
            .any(|r| (r.attrs.underline.is_visible() || r.attrs.strike) && run_advance(r) > 0.0);
    if decorations {
        artifact_begin(content, res, ArtifactKind::Decoration);
    }
    for (line, from) in para.painted_lines() {
        let line_x = para_x + from.x + line.origin.x;
        let baseline = para_y + from.y + line.origin.y + line.baseline;
        let mut pen = 0.0_f32;
        for run in &line.runs {
            let advance = run_advance(run);
            let x0 = line_x + pen;
            let x1 = x0 + advance;
            pen += advance;
            let underline_visible = run.attrs.underline.is_visible();
            if (!underline_visible && !run.attrs.strike) || x1 <= x0 {
                continue;
            }
            let px = run.attrs.px_size;
            let thickness = (px * 0.06).max(1.0);
            let [r, g, b, _] = run.attrs.color;
            content.set_fill_rgb(
                f32::from(r) / 255.0,
                f32::from(g) / 255.0,
                f32::from(b) / 255.0,
            );
            /* Issue #899 — those of a formula follow its lines and parts. */
            if let Some(math) = &run.math {
                let baseline = baseline - run.attrs.baseline_shift_px;
                formula::decorate(content, page_h, math, [x0, baseline], &run.attrs);
                continue;
            }
            if underline_visible {
                let top = baseline + px * 0.10;
                emit_underline_pattern(
                    content,
                    page_h,
                    run.attrs.underline,
                    x0,
                    x1,
                    top,
                    thickness,
                );
            }
            if run.attrs.strike {
                let mid = baseline - run.attrs.baseline_shift_px - px * 0.25;
                fill_decoration_rect(content, page_h, x0, x1, mid - thickness / 2.0, thickness);
            }
        }
    }
    if decorations {
        artifact_end(content, res);
    }
    /* Issue #307 — the tracked mark of the paragraph, as on the page. */
    if let Some((bars, color)) =
        layout::review_pilcrow::pilcrow_bars(para, (para_x, para_y), BorderUnits::PDF)
    {
        decoration_pass(content, res, |c| {
            let [r, g, b] = [0, 1, 2].map(|i| f32::from(color[i]) / 255.0);
            c.set_fill_rgb(r, g, b);
            for [x0, y0, x1, y1] in bars.map(|bar| bar.map(|v| v as f32)) {
                fill_decoration_rect(c, page_h, x0, x1, y0, y1 - y0);
            }
        });
    }
}

/// The letters of a line that has a text of its own (the number of a list item
/// or of a line, the small text over a word), whose place is relative to `at`,
/// inside an open text object.
fn show_own_text(
    content: &mut Content,
    page_h: f32,
    (line, text): (&LineBox, &str),
    at: [f32; 2],
    res: &Res<'_>,
) {
    let mut x = at[0] + line.origin.x;
    let baseline = at[1] + line.origin.y + line.baseline;
    for run in &line.runs {
        let src = RunSource::own(text, run);
        x += show_run(content, page_h, run, &src, [x, baseline], None, res);
    }
}

/// Issue #1189 — the small text over the word that `run` of `line` is of.
fn guide_over<'l>(line: &'l LineBox, run: &VisualRun) -> Option<&'l layout::GuideBox> {
    let bytes = &run.source_range;
    let guides = line.runs.guides().iter();
    let mut over = guides.filter(|g| g.word.start < bytes.end && bytes.start < g.word.end);
    over.next()
}

/// Show the small text `guide`, whose word is shown and whose line starts at
/// `foot` on its baseline. A word that is read in both directions can stand in
/// two places of its line: its small text is `shown` once.
fn show_guide(
    content: &mut Content,
    page_h: f32,
    guide: Option<&layout::GuideBox>,
    foot: [f32; 2],
    shown: &mut Vec<u32>,
    res: &Res<'_>,
) {
    let Some(guide) = guide else { return };
    if !shown.contains(&guide.word.start) {
        shown.push(guide.word.start);
        if let Some(sem) = res.sem {
            sem.guide_begin(content, guide.word.start);
        }
        show_own_text(content, page_h, (&guide.line, &guide.text), foot, res);
    }
    if let Some(sem) = res.sem {
        sem.word_end(content);
    }
}

/// Total advance of a run's glyphs — the run's x-extent on its line.
fn run_advance(run: &VisualRun) -> f32 {
    run.glyphs.iter().map(|g| g.x_advance).sum()
}

/// Show one run's glyphs inside an open text object. `run_x` is the run's
/// absolute pen start; `baseline` the layout-space line baseline; `src`
/// where the run's clusters point (issue #680); `line_font` the font to write
/// with instead of the run's own (issue #1361). Returns the run's total
/// advance so the caller's pen stays in sync even when the run's font is
/// missing from `res`.
///
/// Issue #680 — a cluster whose shown glyphs, decoded through the font's
/// `/ToUnicode` map, do not spell its text is wrapped in a `/Span <<
/// /ActualText (text) >> BDC … EMC` sequence (see the `text_map` module):
/// a reader then extracts exactly the source text. In a tagged export the
/// cluster's marked-content sequence is switched first, so the span nests
/// inside it.
fn show_run(
    content: &mut Content,
    page_h: f32,
    run: &VisualRun,
    src: &RunSource<'_>,
    [run_x, baseline]: [f32; 2],
    line_font: Option<LineFont<'_>>,
    res: &Res<'_>,
) -> f32 {
    if let Some(advance) =
        color_glyphs::show_text(content, page_h, run, src, [run_x, baseline], res)
    {
        return advance;
    }
    let Some((_, fo)) = res.fonts.iter().find(|(id, _)| id == &run.font) else {
        /* Issue #681 — never silent: the report names the font. */
        let lost = run.glyphs.iter().filter(|g| text_map::shows(g)).count();
        if lost > 0 {
            *res.notes
                .borrow_mut()
                .font_missing
                .entry(run.font.clone())
                .or_default() += lost;
        }
        return run_advance(run);
    };
    /* Issue #681 — a non-finite size would write `NaN` / `inf` operands,
    which are not PDF numbers: the whole page's content stream would stop
    parsing. Drop the run (counted) instead. */
    if !run.attrs.px_size.is_finite() {
        res.notes.borrow_mut().non_finite +=
            run.glyphs.iter().filter(|g| text_map::shows(g)).count();
        return run_advance(run);
    }
    let [r, g, b, _] = run.attrs.color;
    let own = (fo, run.attrs.px_size);
    let mut font = line_font.map_or(own, |l| (l.fo, l.size));
    content.set_font(Name(font.0.resource.as_bytes()), font.1);
    content.set_fill_rgb(
        f32::from(r) / 255.0,
        f32::from(g) / 255.0,
        f32::from(b) / 255.0,
    );
    let mut ink = TextRenderingMode::Fill;
    if run.attrs.faux_bold {
        /* Faux bold — fill + stroke (`2 Tr`). The stroke width mirrors
        `render::synth::embolden`: its dilation radius is px_size / 22,
        and a centred stroke of that width adds the same total ink. */
        content.set_stroke_rgb(
            f32::from(r) / 255.0,
            f32::from(g) / 255.0,
            f32::from(b) / 255.0,
        );
        content.set_line_width((run.attrs.px_size / 22.0).max(0.25));
        ink = TextRenderingMode::FillStroke;
        content.set_text_rendering_mode(ink);
    }
    let shear = if run.attrs.faux_italic {
        FAUX_ITALIC_SHEAR
    } else {
        0.0
    };
    let decodes = res.to_unicode.get(&run.font);
    let face = res.stack.face(&run.font);
    let stand_in = face.and_then(|f| f.glyph_id(engine::run_content::UNKNOWN_SYMBOL));
    let lender = face.map(|face| moved_glyphs::Lender {
        font: &run.font,
        face,
        fo,
        decodes,
        slots: res.slots.get(&run.font),
    });
    let mut pen = 0.0_f32;
    for cluster in text_map::run_clusters(run, src) {
        let cut_up = letter_slots::of(run, &cluster, res.slots.get(&run.font), decodes);
        let mut actual = None;
        if cut_up.is_none() {
            actual = text_map::actual_text(run, &cluster, decodes);
        }
        let pieces = cut_up.or_else(|| {
            let face = face.filter(|_| actual.is_some())?;
            moved_glyphs::joined(run, &cluster, face, fo, decodes)
        });
        let laid_out = match pieces {
            Some(_) => &[][..],
            None => &run.glyphs[cluster.glyphs.clone()],
        };
        let actual = actual.filter(|_| pieces.is_none());
        let mut span_open = false;
        let mut codes = 0;
        let pieces = pieces.iter().flatten();
        let all = laid_out
            .iter()
            .map(|g| (g, None))
            .chain(pieces.map(|p| (&p.glyph, Some(p))));
        for (glyph, piece) in all {
            /* Issue #69 — a floating object's sentinel glyph reserves no
            width and shows nothing in the line (the object is positioned
            from `PageBox::floats`); issue #121 — an INLINE image's
            object-replacement glyph paints as an XObject
            (`emit_paragraph_text`); issue #144 — a leadered tab glyph's
            fill is painted by `emit_paragraph_text` in a separate pass
            once this `BT`/`ET` block closes. Issue #258 (found via the
            tier-a `toc-leaders.docx` corpus fixture — veraPDF flagged it
            under PDF/A-2u, ISO 19005-2 §6.2.11.8) — a character with no
            visual form in the run's font shapes to glyph id 0, `.notdef`,
            which PDF/A-1 and -2 forbid in ANY text-showing operator:
            advance the pen, draw nothing (`render/scene.rs` parity). */
            if !text_map::shows(glyph) {
                pen += glyph.x_advance;
                continue;
            }
            let start = run_x + pen;
            let mut gx = start + glyph.x_offset;
            /* Invert the y axis: PDF origin is bottom-left. `<w:vertAlign>`
            baseline shift lifts (positive) / drops (negative) the run. */
            let mut gy = page_h - (baseline - glyph.y_offset - run.attrs.baseline_shift_px);
            pen += glyph.x_advance;
            if !(gx.is_finite() && gy.is_finite()) {
                /* Issue #681 — the same unparseable-operand hazard. */
                res.notes.borrow_mut().non_finite += 1;
                continue;
            }
            /* Issue #360 — a tagged export switches marked-content
            sequences where a hyperlink starts or ends (every glyph of a
            cluster shares its byte, so only the first can switch). */
            if let Some(sem) = res.sem {
                sem.glyph(content, run.source_range.start + glyph.cluster);
            }
            if let Some(text) = actual
                && !span_open
            {
                content
                    .begin_marked_content_with_properties(Name(b"Span"))
                    .properties()
                    .actual_text(TextStr(text));
                span_open = true;
            }
            /* Issue #797 — a glyph drawn beside the pen is shown at the pen, as
            one that has the way there in it. */
            let whole = piece.is_none() || glyph.x_advance == 0.0;
            let moved = piece.and_then(|p| p.id).or_else(|| {
                let face = face.filter(|_| whole)?;
                moved_glyphs::at_the_pen(run, glyph, face, fo)
            });
            if moved.is_some() {
                gx = start;
                gy = page_h - (baseline - run.attrs.baseline_shift_px);
            }
            let id = moved.unwrap_or(glyph.id);
            let of_line = line_font.zip(lender.as_ref());
            let of_line = of_line.and_then(|(l, from)| Some((l.code(from, id)?, (l.fo, l.size))));
            /* Issue #327 — the subset's renumbered id, not the shaped one. */
            let (code, needed) = of_line.unwrap_or_else(|| (fo.show_code(id), own));
            if !std::ptr::eq(needed.0, font.0) || needed.1 != font.1 {
                content.set_font(Name(needed.0.resource.as_bytes()), needed.1);
                font = needed;
            }
            /* Issue #855 — `<w:w>` stretches the glyph horizontally. */
            let narrow = piece.and_then(|p| p.narrow);
            let high = own.1 / font.1;
            let wide = high * run.attrs.fx.x_scale * narrow.unwrap_or(1.0);
            content.set_text_matrix([wide, 0.0, shear * wide, high, gx, gy]);
            if narrow.is_some() {
                content.set_text_rendering_mode(TextRenderingMode::Invisible);
            }
            content.show(Str(&code.to_be_bytes()));
            codes += 1;
            if narrow.is_some() {
                content.set_text_rendering_mode(ink);
            }
        }
        if span_open {
            content.end_marked_content();
        }
        if let Some(sem) = res.sem {
            sem.cluster_done(run, &cluster, codes);
        }
        /* Issues #681 / #861 — a character no face draws is a box (or a
        gap) on the page; say so. */
        if text_map::text_not_drawn(run, &cluster, face, stand_in) {
            res.notes.borrow_mut().not_drawn(cluster.source_text());
        }
    }
    if run.attrs.faux_bold {
        /* Text state persists across BT/ET — restore fill-only. */
        content.set_text_rendering_mode(TextRenderingMode::Fill);
    }
    pen
}

/// Issue #144 — the Unicode character a "repeated glyph" tab leader tiles.
/// `None` for the two kinds Word draws as a plain rule instead of a
/// character run (`Heavy`, `MiddleDot`) — see `emit_tab_leader_rule`.
fn leader_fill_char(kind: TabLeaderKind) -> Option<char> {
    match kind {
        TabLeaderKind::Dot => Some('.'),
        TabLeaderKind::Hyphen => Some('-'),
        TabLeaderKind::Underscore => Some('_'),
        TabLeaderKind::Heavy | TabLeaderKind::MiddleDot => None,
    }
}

/// The run font's face + PDF font object (resource name + glyph codes) +
/// point size — bundled so `emit_tab_leader_glyphs` stays under clippy's
/// argument-count lint.
struct LeaderFont<'a> {
    face: &'a LoadedFont,
    fo: &'a FontObj,
    px_size: f32,
}

/// Issue #144 — repeat `ch` as REAL shown glyphs across `x0..x1` at
/// `baseline`, using the font's own glyph advance so consecutive
/// characters tile without gaps or overlap (the way Word repeats a
/// leader character). A PDF viewer's text extraction therefore returns
/// the leader characters themselves, not just ink. Returns `false` when
/// the font has no glyph for `ch` (or no measurable advance) so the
/// caller can fall back to `emit_tab_leader_rule` — a leader must never
/// silently vanish because a font lacks a period.
///
/// Must run outside any `BT`/`ET` block: it opens its own nested text
/// object, which is only legal once the paragraph's main text object has
/// already been closed with `content.end_text()`.
fn emit_tab_leader_glyphs(
    content: &mut Content,
    page_h: f32,
    font: &LeaderFont,
    ch: char,
    x0: f32,
    x1: f32,
    baseline: f32,
) -> bool {
    let Some(gid) = font.face.glyph_id(ch) else {
        return false;
    };
    let Ok(metrics) = font.face.glyph_metrics(ch, font.px_size) else {
        return false;
    };
    let step = metrics.advance_width;
    if step <= 0.0 {
        return false;
    }
    let pad = font.px_size * 0.15;
    let lo = x0 + pad;
    let hi = x1 - pad;
    if hi <= lo {
        return true;
    }
    let mut x = (lo / step).ceil() * step;
    if x + step > hi {
        return true;
    }
    /* Issue #422 — an untileable advance (huge / non-finite): the caller's
    rule fallback paints it instead of millions of glyphs. */
    let Some(bound) = pdf_tile_bound(x, hi, step) else {
        return false;
    };
    let gy = page_h - baseline;
    /* Issue #327 — only now, with at least one dot certain to show, does
    the fill glyph join the font's subset. */
    let bytes = font.fo.show_code(gid).to_be_bytes();
    content.begin_text();
    content.set_font(Name(font.fo.resource.as_bytes()), font.px_size);
    for _ in 0..bound {
        if x + step > hi {
            break;
        }
        content.set_text_matrix([1.0, 0.0, 0.0, 1.0, x, gy]);
        content.show(Str(&bytes));
        x += step;
    }
    content.end_text();
    true
}

/// Issue #422 — [`layout::pattern_tile_bound`] for the PDF painters' `f32`
/// geometry: `None` = do not tile (huge / non-finite span), paint a rule.
fn pdf_tile_bound(lo: f32, hi: f32, pitch: f32) -> Option<usize> {
    layout::pattern_tile_bound(f64::from(lo), f64::from(hi), f64::from(pitch))
}

/// Issue #144 — the PDF twin of `render/scene.rs::push_tab_leader`: fills
/// a leadered tab's advance with ink (not real glyphs) using the same
/// per-kind pattern math. Used for `Heavy` / `MiddleDot` (Word renders
/// these as a rule, not a repeated character) and as the defensive
/// fallback when the run's font can't shape the dot/hyphen/underscore
/// fill character. `re`/`f` are not legal `BT`/`ET` operators, so this
/// must run outside any open text object.
fn emit_tab_leader_rule(
    content: &mut Content,
    page_h: f32,
    kind: TabLeaderKind,
    x0: f32,
    x1: f32,
    baseline: f32,
    px: f32,
) {
    let px = px.max(1.0);
    let pad = px * 0.15;
    let (lo, hi) = (x0 + pad, x1 - pad);
    if hi <= lo {
        return;
    }
    let dot = (px * 0.08).max(1.0);
    let rect = |content: &mut Content, a: f32, top: f32, b: f32, bottom: f32| {
        content.rect(a, page_h - bottom, b - a, bottom - top);
        content.fill_nonzero();
    };
    match kind {
        TabLeaderKind::Dot | TabLeaderKind::MiddleDot => {
            let step = px * 0.33;
            let y = if matches!(kind, TabLeaderKind::Dot) {
                baseline - dot
            } else {
                baseline - px * 0.3
            };
            let mut x = (lo / step).ceil() * step;
            /* Issue #422 — bounded tiling; an untileable advance paints
            as a rule. */
            let Some(bound) = pdf_tile_bound(x, hi, step) else {
                if lo.is_finite() && hi.is_finite() {
                    rect(content, lo, y, hi, y + dot);
                }
                return;
            };
            for _ in 0..bound {
                if x + dot > hi {
                    break;
                }
                rect(content, x, y, x + dot, y + dot);
                x += step;
            }
        }
        TabLeaderKind::Hyphen => {
            let step = px * 0.4;
            let dash = px * 0.25;
            let y = baseline - px * 0.28;
            let mut x = (lo / step).ceil() * step;
            let Some(bound) = pdf_tile_bound(x, hi, step) else {
                if lo.is_finite() && hi.is_finite() {
                    rect(content, lo, y, hi, y + dot);
                }
                return;
            };
            for _ in 0..bound {
                if x + dash > hi {
                    break;
                }
                rect(content, x, y, x + dash, y + dot);
                x += step;
            }
        }
        TabLeaderKind::Underscore | TabLeaderKind::Heavy => {
            let t = if matches!(kind, TabLeaderKind::Heavy) {
                dot * 2.0
            } else {
                dot
            };
            let y = baseline + px * 0.1;
            rect(content, lo, y, hi, y + t);
        }
    }
}

/// Fill one decoration rectangle given its layout-space top edge. The
/// current fill colour is the run's text colour, set by the caller.
fn fill_decoration_rect(
    content: &mut Content,
    page_h: f32,
    x0: f32,
    x1: f32,
    top: f32,
    thickness: f32,
) {
    if x1 <= x0 {
        return;
    }
    content.rect(x0, page_h - (top + thickness), x1 - x0, thickness);
    content.fill_nonzero();
}

/// Emit the underline rectangles for a single `(x0..x1, top)` span —
/// the PDF twin of `render/scene.rs::push_underline_pattern`, with the
/// same pattern math (all multiples of `thickness`) so PDF and canvas
/// agree on the dotted / dashed / wavy approximations.
fn emit_underline_pattern(
    content: &mut Content,
    page_h: f32,
    style: engine::UnderlineStyle,
    x0: f32,
    x1: f32,
    top: f32,
    thickness: f32,
) {
    use engine::UnderlineStyle::*;
    /* Issue #422 — same bound as the canvas twin: a non-finite span paints
    nothing, an untileable one (more than `layout::MAX_PATTERN_TILES`
    fills) paints as one solid stroke. */
    if !(x0.is_finite() && x1.is_finite() && top.is_finite() && thickness.is_finite()) {
        return;
    }
    let solid = |content: &mut Content| {
        fill_decoration_rect(content, page_h, x0, x1, top, thickness);
    };
    match style {
        None => {}
        Single => solid(content),
        Double => {
            solid(content);
            fill_decoration_rect(content, page_h, x0, x1, top + thickness * 2.0, thickness);
        }
        Dotted => {
            let pitch = (thickness * 2.0).max(2.0);
            let Some(bound) = pdf_tile_bound(x0, x1, pitch) else {
                return solid(content);
            };
            let mut x = x0;
            for _ in 0..bound {
                if x >= x1 {
                    break;
                }
                let end = (x + thickness).min(x1);
                fill_decoration_rect(content, page_h, x, end, top, thickness);
                x += pitch;
            }
        }
        Dashed => {
            let dash = (thickness * 4.0).max(3.0);
            let gap = dash;
            let Some(bound) = pdf_tile_bound(x0, x1, dash + gap) else {
                return solid(content);
            };
            let mut x = x0;
            for _ in 0..bound {
                if x >= x1 {
                    break;
                }
                let end = (x + dash).min(x1);
                fill_decoration_rect(content, page_h, x, end, top, thickness);
                x += dash + gap;
            }
        }
        Wavy => {
            /* Sawtooth: tile pairs of short rects on alternating rows.
            Period = `4 * thickness`; each half-period is one short rect. */
            let half = (thickness * 2.0).max(2.0);
            let Some(bound) = pdf_tile_bound(x0, x1, half) else {
                return solid(content);
            };
            let top_band = top - thickness;
            let bottom_band = top + thickness;
            let mut x = x0;
            let mut up = true;
            for _ in 0..bound {
                if x >= x1 {
                    break;
                }
                let end = (x + half).min(x1);
                let band_top = if up { top_band } else { bottom_band };
                fill_decoration_rect(content, page_h, x, end, band_top, thickness);
                up = !up;
                x += half;
            }
        }
    }
}

/// Pass 1 — cell `<w:shd>` fills. Continue cells are skipped (the
/// matching Restart cell visually owns the merged region).
fn emit_table_shading(
    content: &mut Content,
    page_h: f32,
    [origin_x, origin_y]: [f32; 2],
    t: &TableBox,
    units: BorderUnits<'_>,
) {
    let tx = origin_x + t.origin.x;
    let ty = origin_y + t.origin.y;
    for row in &t.rows {
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        for cell in &row.cells {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            let Some(shade) = cell.shade() else {
                continue;
            };
            let (at, size) = cell.frame();
            let (x0, y0) = (row_x + at.x, row_y + at.y);
            let area = [x0, y0, x0 + size.width, y0 + size.height];
            drawing::emit_shade(content, page_h, area, shade, units);
        }
    }
    /* Recurse — cell paragraphs + nested tables carry their own shading.
    Same origins as `emit_table_text` so fills align with the glyphs. */
    for row in &t.rows {
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        for cell in &row.cells {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            /* The fills above cover the whole cell; what stands in it lies
            where the cell says, as in render/scene.rs paint_table. */
            with_cell_content(
                content,
                page_h,
                row,
                cell,
                [row_x, row_y],
                None,
                |content, i, _, at| {
                    emit_block_shading(
                        content,
                        page_h,
                        at,
                        &cell.content,
                        i,
                        cell.decor_clip(),
                        units,
                    );
                },
            );
        }
    }
}

/// Pass 2 (text) — recurse into every cell's `LayoutBlock` content and
/// re-enter `emit_paragraph_text` with the cell's absolute origin.
fn emit_table_text(
    content: &mut Content,
    page_h: f32,
    origin_x: f32,
    origin_y: f32,
    t: &TableBox,
    res: &Res<'_>,
) {
    let tx = origin_x + t.origin.x;
    let ty = origin_y + t.origin.y;
    for row in &t.rows {
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        let repeated = row.header && res.sem.is_some_and(|sem| repeats_a_row(row, sem));
        if repeated {
            artifact_begin(content, res, ArtifactKind::Pagination);
        }
        for cell in &row.cells {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            /* Issue #31 — where the cell says its content lies, exactly like
            render/scene.rs paint_table's content pass. */
            with_cell_content(
                content,
                page_h,
                row,
                cell,
                [row_x, row_y],
                Some(res),
                |content, _, inner, [x, y]| match inner {
                    LayoutBlock::Paragraph(p) => {
                        emit_paragraph_text(content, page_h, x, y, p, res);
                    }
                    LayoutBlock::Table(nested) => {
                        emit_table_text(content, page_h, x, y, nested, res);
                    }
                },
            );
        }
        if repeated {
            artifact_end(content, res);
        }
    }
}

/// Issue #360 — whether the table header row `row` is the copy a
/// continuation page opens with: a pagination artifact in a tagged export,
/// its content was tagged where the row first appeared. Any paragraph of it
/// tells, not only the first (issue #991): that one is empty in a table with
/// row headings, and in the cell a vertical merge goes on through.
fn repeats_a_row(row: &layout::TableRowBox, sem: &semantic::SemCtx<'_>) -> bool {
    let mut before = false;
    for cell in &row.cells {
        for_each_paragraph(&cell.content, &mut |p: &ParagraphBox| {
            let id = p.source_paragraph_id;
            before |= id != ParagraphBox::NO_SOURCE_ID && sem.already_tagged_before(id);
        });
    }
    before
}

/// Issue #169 — emit one cell's content blocks, clipped to the cell rect
/// when an exact height keeps it from growing with them
/// (`TableRowBox::clips`). Lines starting at or past the cell bottom
/// are dropped (`LayoutBlock::clip_lines_at`, the same cut the renderer
/// makes) and the straddling line is cut by the clip path. Rows that grow
/// to fit pass straight through, byte-identical to the unclipped path.
/// `emit` also gets the block's index in `cell.content` and where the content
/// begins; the row stands at `at`.
///
/// Issue #1061 — the content of a turned cell is emitted in a space of its
/// own that a `cm` puts in its place, as a drawing's turned text is
/// (`drawing::emit_drawing_text`); `res` when it holds anything that asks
/// where on the page it stands.
fn with_cell_content(
    content: &mut Content,
    page_h: f32,
    row: &layout::TableRowBox,
    cell: &layout::TableCellBox,
    at: [f32; 2],
    res: Option<&Res<'_>>,
    mut emit: impl FnMut(&mut Content, usize, &LayoutBlock, [f32; 2]),
) {
    let clips = row.clips(cell);
    let inside = cell
        .content_transform()
        .then(layout::Transform::translate(at[0], at[1]));
    if cell.content.is_empty() || !inside.is_finite() {
        return;
    }
    if clips || cell.turn.is_some() {
        content.save_state();
    }
    if clips {
        cell_rect(content, page_h, cell, at[0], at[1]);
        content.clip_nonzero();
        content.end_path();
    }
    let mut before = None;
    let start = if let Some((x, y)) = inside.as_translation() {
        [x, y]
    } else {
        let turned = drawing::flip(page_h)
            .then(inside)
            .then(drawing::flip(page_h));
        if let Some(res) = res {
            let mut drawings = res.drawings.borrow_mut();
            before = Some(drawings.outer);
            drawings.outer = turned.then(drawings.outer);
        }
        content.transform(turned.0);
        [0.0, 0.0]
    };
    let limit = if clips {
        cell.content_limit()
    } else {
        f32::INFINITY
    };
    for (i, inner) in cell.content.iter().enumerate() {
        let cut = if clips {
            inner.clip_lines_at(limit)
        } else {
            None
        };
        match cut {
            Some(clipped) => emit(content, i, &clipped, start),
            None if inner.origin().y < limit => emit(content, i, inner, start),
            None => {}
        }
    }
    if let (Some(res), Some(outer)) = (res, before) {
        res.drawings.borrow_mut().outer = outer;
    }
    if clips || cell.turn.is_some() {
        content.restore_state();
    }
}

/// The path of a cell's own box, what its fill and its clip cover
/// (`TableCellBox::frame`): y-down in the layout, its lower left corner first
/// in the PDF.
fn cell_rect(
    content: &mut Content,
    page_h: f32,
    cell: &layout::TableCellBox,
    row_x: f32,
    row_y: f32,
) {
    let (at, size) = cell.frame();
    let y = page_h - (row_y + at.y + size.height);
    content.rect(row_x + at.x, y, size.width, size.height);
}

/// Pass 3 — every cell edge + the outer-table perimeter as PDF strokes.
/// Uses the same "right + bottom win" convention as `paint_table` so the
/// PDF doesn't double-stroke shared edges.
fn emit_table_borders(
    content: &mut Content,
    page_h: f32,
    [origin_x, origin_y]: [f32; 2],
    t: &TableBox,
    units: BorderUnits<'_>,
) {
    let tx = origin_x + t.origin.x;
    let ty = origin_y + t.origin.y;
    for row in &t.rows {
        let row_x = tx + row.origin.x;
        let row_y = ty + row.origin.y;
        for cell in &row.cells {
            if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                continue;
            }
            /* Recurse — cell paragraphs + nested tables carry their own
            borders. */
            with_cell_content(
                content,
                page_h,
                row,
                cell,
                [row_x, row_y],
                None,
                |content, i, _, at| {
                    emit_block_borders(
                        content,
                        page_h,
                        at,
                        &cell.content,
                        i,
                        cell.decor_clip(),
                        units,
                    );
                },
            );
            for line in cell.diagonals([row_x, row_y]) {
                stroke_diagonal(content, page_h, cell, [row_x, row_y], &line, units);
            }
        }
    }
    /* The table's own lines over what its cells hold, as the scene does. */
    stroke_borders(content, page_h, |emit| {
        layout::table_border_pieces(t, [tx, ty], units, emit);
    });
}

/// Issue #988 — a line across `cell`, whose row begins at `row`: the pieces
/// the scene draws, in the same turned system, cut at the cell's frame.
fn stroke_diagonal(
    content: &mut Content,
    page_h: f32,
    cell: &layout::TableCellBox,
    row: [f32; 2],
    line: &layout::CellDiagonal<'_>,
    units: BorderUnits<'_>,
) {
    content.save_state();
    cell_rect(content, page_h, cell, row[0], row[1]);
    content.clip_nonzero();
    content.end_path();
    let ([c, s], [x, y]) = (line.axis, line.origin);
    content.transform([c, -s, s, c, x, page_h - y]);
    stroke_borders(content, 0.0, |emit| line.pieces(units, emit));
    content.restore_state();
}

/// Issue #487 — stroke what `pieces` emits: border pieces of THE border
/// routine (`layout::border_paint`, shared with the display list) in
/// *layout* coordinates (y-down, 1 unit = 1 pt). Each piece's centre line is
/// inverted and stroked with its own width (butt caps, the PDF default, so
/// the stroke covers exactly the piece). Consecutive pieces of one colour
/// and one width share a path and one `S`: a solid edge is `w m l S`, a
/// double line two segments, a dotted edge one path of dots. A line is at
/// least 1/4 pt wide, so it stays visible when a viewer renders at low
/// zoom. In a tagged export the caller's decoration pass wraps every
/// border as an `/Artifact`.
fn stroke_borders(
    content: &mut Content,
    page_h: f32,
    pieces: impl FnOnce(&mut dyn FnMut(layout::BorderPiece)),
) {
    let mut open: Option<([u8; 4], f32)> = None;
    pieces(&mut |p| {
        if open != Some((p.color, p.width)) {
            if open.is_some() {
                content.stroke();
            }
            if open.is_none_or(|(color, _)| color != p.color) {
                let [r, g, b, _] = p.color.map(|v| f32::from(v) / 255.0);
                content.set_stroke_rgb(r, g, b);
            }
            if open.is_none_or(|(_, width)| width != p.width) {
                content.set_line_width(p.width);
            }
            open = Some((p.color, p.width));
        }
        content.move_to(p.x0, page_h - p.y0);
        content.line_to(p.x1, page_h - p.y1);
    });
    if open.is_some() {
        content.stroke();
    }
}

/// The glyphs of `face` a page shows, for one whose file is made for them: also
/// those the descriptor measures. `None` for all, where the font goes whole.
fn shown_glyphs(face: &LoadedFont, fo: &FontObj) -> Option<BTreeSet<u16>> {
    let codes = fo.codes.borrow();
    let GlyphCodes::Subset(shown) = &*codes else {
        return None;
    };
    let measured = ['H', 'x'].into_iter().filter_map(|c| face.glyph_id(c));
    let moved = fo.moved.borrow();
    let shown = shown.remapped_gids().chain(moved.parts()).chain(measured);
    Some(shown.collect())
}

/// Embed one face as a `Type0` / `CIDFontType2` font with the TrueType bytes in
/// a FlateDecode-compressed `FontFile2` stream — or (issue #361), for a CFF
/// face, a `CIDFontType0` with the bare CFF program in a `FontFile3`
/// stream of `/Subtype /CIDFontType0C` and no `CIDToGIDMap` (which only a
/// `CIDFontType2` may carry; the subset's identity charset already makes
/// CID == GID). The `/ToUnicode` reference is wired into the `Type0` dict
/// here; the CMap stream itself is a separate object written by the caller.
///
/// Issue #327 — `program` is the subset (or, on fallback, the whole face):
/// a subset is named `TAG+id`, its `/W` covers the subset's codes, and —
/// when `cid_set` is given (PDF/A-1b) — its `/CIDSet` stream is written here.
/// Issue #392 — every descriptor value (`m`) comes from the face's own tables
/// (1000-unit glyph space); see `font_descriptor`.
fn embed_font(
    pdf: &mut Pdf,
    id: &str,
    face: &LoadedFont,
    fo: &FontObj,
    (program, m): &(FontProgram, font_descriptor::DescriptorMetrics),
    slots: Option<&letter_slots::FaceSlots>,
    cid_set: Option<Ref>,
) {
    let listed = listed_name(id, face);
    let name = match &program.subset_tag {
        Some(tag) => format!("{tag}+{listed}"),
        None => listed,
    };
    let base = Name(name.as_bytes());
    let data = program.data.as_slice();

    pdf.type0_font(fo.type0)
        .base_font(base)
        .encoding_predefined(Name(b"Identity-H"))
        .to_unicode(fo.to_unicode)
        .descendant_font(fo.cid);

    {
        let mut cid = pdf.cid_font(fo.cid);
        cid.subtype(match program.outlines {
            Outlines::TrueType => CidFontType::Type2,
            Outlines::Cff => CidFontType::Type0,
        })
        .base_font(base)
        .system_info(SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"Identity"),
            supplement: 0,
        })
        .font_descriptor(fo.descriptor)
        .default_width(0.0);
        if program.outlines == Outlines::TrueType {
            cid.cid_to_gid_map_predefined(Name(b"Identity"));
        }
        /* PDF/A-1b §6.3.5: per-CID widths in /W must match the font program's
        glyph advances. Use the font's own hmtx values in 1000-em units —
        for a subset, CID `c` is the original glyph the remapper put at
        `c` (a subset copies its advances verbatim). */
        let widths = letter_slots::widths_em1000(face, slots);
        let widths = fo.moved.borrow().widths(widths, face.units_per_em());
        match &*fo.codes.borrow() {
            GlyphCodes::Identity => {
                cid.widths().consecutive(0, widths);
            }
            GlyphCodes::Cids(cids) => {
                let last = cids.iter().max().map_or(0, |&c| usize::from(c));
                let mut by_cid = vec![0.0; last + 1];
                /* The first glyph of a CID is the one shown with it. */
                for (&c, width) in cids.iter().zip(widths).rev() {
                    by_cid[usize::from(c)] = width;
                }
                cid.widths().consecutive(0, by_cid);
            }
            GlyphCodes::Subset(r) => {
                let width = |gid: u16| widths.get(usize::from(gid)).copied().unwrap_or(0.0);
                cid.widths().consecutive(0, r.remapped_gids().map(width));
            }
        }
    }

    {
        let mut descriptor = pdf.font_descriptor(fo.descriptor);
        descriptor
            .name(base)
            .flags(m.font_flags())
            .bbox(m.bbox_rect())
            .italic_angle(m.italic_angle)
            .ascent(m.ascent)
            .descent(m.descent)
            .cap_height(m.cap_height);
        if let Some(x_height) = m.x_height {
            descriptor.x_height(x_height);
        }
        descriptor.stem_v(m.stem_v);
        match program.outlines {
            Outlines::TrueType => descriptor.font_file2(fo.file),
            Outlines::Cff => descriptor.font_file3(fo.file),
        };
        if let Some(cid_set) = cid_set {
            descriptor.cid_set(cid_set);
        }
    }
    if let Some(cid_set) = cid_set {
        pdf.stream(cid_set, &font_program::cid_set_bytes(program.num_glyphs));
    }

    /* Compress the font program; a `FontFile2`'s `/Length1` keeps the
     *uncompressed* length, a `FontFile3` names its program format instead. */
    let file_z = deflate(data);
    let mut file = pdf.stream(fo.file, &file_z);
    file.filter(Filter::FlateDecode);
    match program.outlines {
        Outlines::TrueType => file.pair(Name(b"Length1"), data.len() as i32),
        Outlines::Cff => file.pair(Name(b"Subtype"), Name(b"CIDFontType0C")),
    };
}

/// What the file calls a font: the editor's by their id, one of the document's
/// or of the user's by its own name, as a print shop looks for it. Cut to what
/// PDF/A lets a name have (127 bytes, with the subset tag).
fn listed_name(id: &str, face: &LoadedFont) -> String {
    let own = text_pipeline::serves_its_name(id);
    let Some(family) = face.family_name().filter(|_| own) else {
        return id.to_string();
    };
    let mut name: String = family.chars().filter(|c| !c.is_whitespace()).collect();
    while name.len() > 100 {
        name.pop();
    }
    name + match (face.is_bold(), face.is_italic()) {
        (false, false) => "",
        (true, false) => "-Bold",
        (false, true) => "-Italic",
        (true, true) => "-BoldItalic",
    }
}

/// zlib-compress `data` for a PDF `/FlateDecode` stream. Deterministic for a
/// fixed input — the PDF/A `/ID` and the byte-stability test rely on that.
fn deflate(data: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data)
        .expect("zlib encode into a Vec cannot fail");
    enc.finish().expect("zlib finish into a Vec cannot fail")
}

/// Depth-first walk of every paragraph emitted by a page, in
/// document order: top-level paragraphs first, then each table's
/// rows × cells × cell.content (skipping `VMergeRole::Continue`
/// cells — they share their content with the Restart cell above
/// them and a second emission would double-count fonts + text). The
/// order matches `emit_table_text` so callers indexing into a
/// flattened paragraph list stay aligned.
fn for_each_paragraph<'a, F: FnMut(&'a ParagraphBox)>(blocks: &'a [LayoutBlock], f: &mut F) {
    for b in blocks {
        match b {
            LayoutBlock::Paragraph(p) => f(p),
            LayoutBlock::Table(t) => {
                for row in &t.rows {
                    for cell in &row.cells {
                        if matches!(cell.v_merge, engine::VMergeRole::Continue) {
                            continue;
                        }
                        for_each_paragraph(&cell.content, f);
                    }
                }
            }
        }
    }
}

/// Serialize a `/ToUnicode` CMap for one font. `mappings` is `None` for a font
/// with no harvested text — the CMap is still structurally valid, just empty.
fn build_unicode_cmap(mappings: Option<&BTreeMap<u16, Vec<char>>>) -> Vec<u8> {
    let mut cmap = UnicodeCmap::<u16>::new(
        Name(b"Adobe-Identity-UCS"),
        SystemInfo {
            registry: Str(b"Adobe"),
            ordering: Str(b"UCS"),
            supplement: 0,
        },
    );
    if let Some(map) = mappings {
        for (&gid, chars) in map {
            cmap.pair_with_multiple(gid, chars.iter().copied());
        }
    }
    cmap.finish().into_vec()
}

/// A 16-byte document identifier derived from the content stream. Deterministic
/// for identical input, so re-exporting the same document yields the same
/// PDF/A `/ID`.
fn document_id(content: &[u8]) -> [u8; 16] {
    let a = fnv1a64(content);
    let b = fnv1a64(&a.to_be_bytes());
    let mut id = [0u8; 16];
    id[..8].copy_from_slice(&a.to_be_bytes());
    id[8..].copy_from_slice(&b.to_be_bytes());
    id
}

/// FNV-1a 64-bit hash — small, dependency-free, sufficient for a document id.
fn fnv1a64(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &byte in data {
        h ^= u64::from(byte);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Issue #422 — the PDF decoration painters share the canvas twins'
/// tiling bound: a giant span is one stroke, never millions of operators.
#[cfg(test)]
mod pattern_bound_tests {
    use super::*;

    /// Rectangles painted (`re` operators — each decoration fill is one).
    fn fills(content: Content) -> usize {
        let bytes = content.finish().to_vec();
        bytes.windows(3).filter(|w| w == b" re").count()
    }

    #[test]
    fn patterned_underline_over_a_giant_span_is_one_fill() {
        for style in [
            engine::UnderlineStyle::Wavy,
            engine::UnderlineStyle::Dotted,
            engine::UnderlineStyle::Dashed,
        ] {
            let mut c = Content::new();
            emit_underline_pattern(&mut c, 842.0, style, 10.0, 640_730_000.0, 50.0, 1.0);
            assert_eq!(fills(c), 1, "{style:?}");
            let mut c = Content::new();
            emit_underline_pattern(&mut c, 842.0, style, 0.0, f32::INFINITY, 50.0, 1.0);
            assert_eq!(fills(c), 0, "{style:?}");
            // Nominal spans still tile.
            let mut c = Content::new();
            emit_underline_pattern(&mut c, 842.0, style, 0.0, 300.0, 50.0, 1.0);
            assert!(fills(c) > 10, "{style:?}");
        }
    }

    #[test]
    fn tab_leader_rule_over_a_giant_advance_is_one_fill() {
        for kind in [TabLeaderKind::Dot, TabLeaderKind::Hyphen] {
            let mut c = Content::new();
            emit_tab_leader_rule(&mut c, 842.0, kind, 0.0, 1e12, 50.0, 12.0);
            assert_eq!(fills(c), 1, "{kind:?}");
            let mut c = Content::new();
            emit_tab_leader_rule(&mut c, 842.0, kind, 0.0, f32::INFINITY, 50.0, 12.0);
            assert_eq!(fills(c), 0, "{kind:?}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use layout::{
        LineBox, Margins, MarkerBox, ParagraphConfig, Point, PositionedGlyph, Size, StyleSpan,
        TextAttrs, layout_paragraph,
    };
    use std::collections::HashSet;
    use std::sync::Arc;
    use text_pipeline::{Alignment, ShapingDirection};

    /// One full-coverage plain span at 18 px — tests override fields as needed.
    fn plain_span(len: u32) -> StyleSpan {
        StyleSpan {
            start: 0,
            end: len,
            px_size: 18.0,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: Default::default(),
        }
    }

    /// Lay out `text` (one paragraph, optional list marker) on an A4 page.
    fn page_with(
        stack: &FontStack,
        text: &str,
        spans: &[StyleSpan],
        marker: Option<&str>,
    ) -> PageBox {
        let mut para = layout_paragraph(ParagraphConfig {
            text,
            fonts: stack,
            spans,
            base_direction: ShapingDirection::Ltr,
            max_width: 451.0,
            line_height: 26.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: if marker.is_some() { 36.0 } else { 0.0 },
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: marker.map(Into::into),
            px_size_for_marker: 18.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        /* Phase 6 — `source_paragraph_id` is engine-wasm's job in
        production; the test stamps it manually so `/ToUnicode` lookups
        against the supplied `para_texts` resolve. */
        para.source_paragraph_id = 0;
        PageBox {
            size: Size {
                width: 595.0,
                height: 842.0,
            },
            margins: Margins::uniform(72.0),
            scale: 1.0,
            blocks: vec![LayoutBlock::Paragraph(para)],
            header: None,
            footer: None,
            header_offset: 36.0,
            footer_offset: 36.0,
            footnotes: layout::NoteBand::default(),
            endnotes: layout::NoteBand::default(),
            hf_role: layout::HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        }
    }

    /// Lay out "Hello world" on an A4 page with the bundled Liberation face.
    fn hello_page(stack: &FontStack) -> PageBox {
        page_with(stack, "Hello world", &[plain_span(11)], None)
    }

    /// Font-resource table for driving `build_content` directly — the object
    /// refs are dummies; only `resource` reaches the content stream.
    fn test_font_objs(ids: &[&str]) -> Vec<(String, FontObj)> {
        ids.iter()
            .enumerate()
            .map(|(i, id)| {
                let base = (i * 5) as i32;
                (
                    (*id).to_string(),
                    FontObj {
                        type0: Ref::new(base + 1),
                        cid: Ref::new(base + 2),
                        descriptor: Ref::new(base + 3),
                        file: Ref::new(base + 4),
                        to_unicode: Ref::new(base + 5),
                        resource: format!("F{i}"),
                        codes: RefCell::new(GlyphCodes::Identity),
                        moved: RefCell::new(moved_glyphs::MovedGlyphs::off()),
                    },
                )
            })
            .collect()
    }

    fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
        haystack.windows(needle.len()).position(|w| w == needle)
    }

    fn liberation_stack() -> FontStack {
        let bytes = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf").to_vec();
        let face = LoadedFont::parse("liberation".into(), bytes).expect("parse font");
        let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
        faces.insert("liberation".to_string(), Arc::new(face));
        FontStack::from_faces(faces, "liberation")
    }

    #[test]
    fn exports_structural_pdf() {
        let stack = liberation_stack();
        let page = hello_page(&stack);

        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export");

        assert!(out.starts_with(b"%PDF-"), "missing PDF header");
        assert!(out.ends_with(b"%%EOF"), "missing EOF marker");
        assert!(
            out.windows(10).any(|w| w == b"/FontFile2"),
            "font not embedded"
        );
    }

    /// Phase 5b — a `TableBox` exports cleanly. The previous stub
    /// silently skipped tables; this asserts the cell paragraph
    /// contributed a font + the PDF carries the rect-fill + path-
    /// stroke operators a viewer needs to paint shading + borders.
    #[test]
    fn table_exports_with_shading_and_borders() {
        let stack = liberation_stack();
        let spans = vec![StyleSpan {
            start: 0,
            end: "hi".len() as u32,
            px_size: 18.0,
            color: [0, 0, 0, 255],
            bold: false,
            italic: false,
            underline: engine::UnderlineStyle::None,
            strike: false,
            bg_color: None,
            font_family: None,
            caps_transform: false,
            baseline_shift_px: 0.0,
            cs: None,
            fx: Default::default(),
        }];
        let para = layout_paragraph(ParagraphConfig {
            text: "hi",
            fonts: &stack,
            spans: &spans,
            base_direction: ShapingDirection::Ltr,
            max_width: 200.0,
            line_height: 22.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 22.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        let cell_borders = engine::default_word_borders();
        let cell = layout::TableCellBox {
            origin: layout::Point { x: 0.0, y: 0.0 },
            size: layout::Size {
                width: 200.0,
                height: 30.0,
            },
            grid_span: 1,
            v_merge: engine::VMergeRole::None,
            borders: cell_borders.clone(),
            shading: Some([0xFF, 0xEB, 0x78, 0xFF]),
            content: vec![LayoutBlock::Paragraph(para)],
            padding_left: 0.0,
            padding_top: 0.0,
            padding_right: 0.0,
            padding_bottom: 0.0,
            ..Default::default()
        };
        let row = layout::TableRowBox {
            origin: layout::Point { x: 0.0, y: 0.0 },
            size: layout::Size {
                width: 200.0,
                height: 30.0,
            },
            cells: vec![cell].into(),
            header: false,
            cant_split: false,
            source_row: 0,
            exact_height: false,
            border_above: 0.0,
            border_below: 0.0,
            ..Default::default()
        };
        let table = TableBox {
            origin: layout::Point { x: 0.0, y: 100.0 },
            size: layout::Size {
                width: 200.0,
                height: 30.0,
            },
            columns: vec![200.0],
            rows: vec![row],
            outer_borders: cell_borders,
            placement_dx: 0.0,
        };
        let page = PageBox {
            size: Size {
                width: 595.0,
                height: 842.0,
            },
            margins: Margins::uniform(72.0),
            scale: 1.0,
            blocks: vec![LayoutBlock::Table(table)],
            header: None,
            footer: None,
            header_offset: 36.0,
            footer_offset: 36.0,
            footnotes: layout::NoteBand::default(),
            endnotes: layout::NoteBand::default(),
            hf_role: layout::HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        };
        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["hi"],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export table");
        assert!(out.starts_with(b"%PDF-"));
        assert!(out.ends_with(b"%%EOF"));
        /* The cell's paragraph must reach the font-embedding pass —
        without the cell-recursion fix this would be 0 fonts. */
        assert!(
            out.windows(10).any(|w| w == b"/FontFile2"),
            "cell paragraph must contribute its font to the embedded set"
        );
    }

    /// Issue #31 — cell content in the exported PDF is offset by the
    /// resolved `<w:tcMar>` padding, matching render/scene.rs. The padded
    /// export's first glyph text matrix must sit exactly (+left) in x and
    /// (−top) in PDF y relative to the zero-padding export.
    #[test]
    fn cell_padding_offsets_pdf_cell_content() {
        fn first_tm_xy(content: &[u8]) -> (f32, f32) {
            let s = String::from_utf8_lossy(content);
            let tokens: Vec<&str> = s.split_whitespace().collect();
            let idx = tokens.iter().position(|t| *t == "Tm").expect("Tm op");
            (
                tokens[idx - 2].parse().expect("Tm x operand"),
                tokens[idx - 1].parse().expect("Tm y operand"),
            )
        }
        fn table_page(stack: &FontStack, pad_left: f32, pad_top: f32) -> PageBox {
            let para = layout_paragraph(ParagraphConfig {
                text: "hi",
                fonts: stack,
                spans: &[plain_span("hi".len() as u32)],
                base_direction: ShapingDirection::Ltr,
                max_width: 200.0,
                line_height: 22.0,
                line_height_exact: false,
                alignment: Alignment::Start,
                indent_start_px: 0.0,
                indent_end_px: 0.0,
                first_line_indent_px: 0.0,
                hanging_indent_px: 0.0,
                marker_text: None,
                px_size_for_marker: 22.0,
                inline_objects: &[],
                tab_stops_px: &[],
                default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
                font_line: None,
                hyphenation: None,
                breaks: Default::default(),
            });
            let cell = layout::TableCellBox {
                origin: layout::Point { x: 0.0, y: 0.0 },
                size: layout::Size {
                    width: 200.0,
                    height: 40.0,
                },
                grid_span: 1,
                v_merge: engine::VMergeRole::None,
                borders: engine::default_word_borders(),
                shading: None,
                content: vec![LayoutBlock::Paragraph(para)],
                padding_left: pad_left,
                padding_top: pad_top,
                padding_right: 0.0,
                padding_bottom: 0.0,
                ..Default::default()
            };
            let row = layout::TableRowBox {
                origin: layout::Point { x: 0.0, y: 0.0 },
                size: layout::Size {
                    width: 200.0,
                    height: 40.0,
                },
                cells: vec![cell].into(),
                header: false,
                cant_split: false,
                source_row: 0,
                exact_height: false,
                border_above: 0.0,
                border_below: 0.0,
                ..Default::default()
            };
            let table = TableBox {
                origin: layout::Point { x: 0.0, y: 100.0 },
                size: layout::Size {
                    width: 200.0,
                    height: 40.0,
                },
                columns: vec![200.0],
                rows: vec![row],
                outer_borders: engine::default_word_borders(),
                placement_dx: 0.0,
            };
            PageBox {
                size: Size {
                    width: 595.0,
                    height: 842.0,
                },
                margins: Margins::uniform(72.0),
                scale: 1.0,
                blocks: vec![LayoutBlock::Table(table)],
                header: None,
                footer: None,
                header_offset: 36.0,
                footer_offset: 36.0,
                footnotes: layout::NoteBand::default(),
                endnotes: layout::NoteBand::default(),
                hf_role: layout::HeaderRole::Default,
                page_number: 1,
                floats: Vec::new(),
                decor: Default::default(),
            }
        }
        let stack = liberation_stack();
        let fo = test_font_objs(&["liberation"]);
        let (x0, y0) = first_tm_xy(&build_content(&table_page(&stack, 0.0, 0.0), &fo, &stack));
        let (x1, y1) = first_tm_xy(&build_content(&table_page(&stack, 12.0, 8.0), &fo, &stack));
        assert!(
            (x1 - x0 - 12.0).abs() < 0.01,
            "padding_left must inset cell text in x: unpadded {x0}, padded {x1}"
        );
        assert!(
            (y0 - y1 - 8.0).abs() < 0.01,
            "padding_top must lower cell text (smaller PDF y): unpadded {y0}, padded {y1}"
        );
    }

    /// Issue #169 — an exact-height row clips its cell content: the cell
    /// rect becomes a clip path (`W n`) and the lines starting below the
    /// row are not emitted at all; a row that grows to fit emits every
    /// line with no clip.
    #[test]
    fn exact_height_row_clips_cell_content() {
        fn page(stack: &FontStack, exact: bool) -> PageBox {
            let para = layout_paragraph(ParagraphConfig {
                text: "aa bb cc",
                fonts: stack,
                spans: &[plain_span("aa bb cc".len() as u32)],
                base_direction: ShapingDirection::Ltr,
                max_width: 30.0,
                line_height: 22.0,
                line_height_exact: true,
                alignment: Alignment::Start,
                indent_start_px: 0.0,
                indent_end_px: 0.0,
                first_line_indent_px: 0.0,
                hanging_indent_px: 0.0,
                marker_text: None,
                px_size_for_marker: 22.0,
                inline_objects: &[],
                tab_stops_px: &[],
                default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
                font_line: None,
                hyphenation: None,
                breaks: Default::default(),
            });
            assert_eq!(para.lines.len(), 3, "one word per line");
            let h = if exact { 30.0 } else { para.size.height };
            let cell = layout::TableCellBox {
                origin: layout::Point { x: 0.0, y: 0.0 },
                size: layout::Size {
                    width: 200.0,
                    height: h,
                },
                grid_span: 1,
                v_merge: engine::VMergeRole::None,
                borders: engine::default_word_borders(),
                shading: None,
                content: vec![LayoutBlock::Paragraph(para)],
                padding_left: 0.0,
                padding_top: 0.0,
                padding_right: 0.0,
                padding_bottom: 0.0,
                ..Default::default()
            };
            let row = layout::TableRowBox {
                origin: layout::Point { x: 0.0, y: 0.0 },
                size: layout::Size {
                    width: 200.0,
                    height: h,
                },
                cells: vec![cell].into(),
                header: false,
                cant_split: exact,
                source_row: 0,
                exact_height: exact,
                border_above: 0.0,
                border_below: 0.0,
                ..Default::default()
            };
            let table = TableBox {
                origin: layout::Point { x: 0.0, y: 100.0 },
                size: layout::Size {
                    width: 200.0,
                    height: h,
                },
                columns: vec![200.0],
                rows: vec![row],
                outer_borders: engine::default_word_borders(),
                placement_dx: 0.0,
            };
            PageBox {
                size: Size {
                    width: 595.0,
                    height: 842.0,
                },
                margins: Margins::uniform(72.0),
                scale: 1.0,
                blocks: vec![LayoutBlock::Table(table)],
                header: None,
                footer: None,
                header_offset: 36.0,
                footer_offset: 36.0,
                footnotes: layout::NoteBand::default(),
                endnotes: layout::NoteBand::default(),
                hf_role: layout::HeaderRole::Default,
                page_number: 1,
                floats: Vec::new(),
                decor: Default::default(),
            }
        }
        fn ops(content: &[u8], op: &str) -> usize {
            String::from_utf8_lossy(content)
                .split_whitespace()
                .filter(|t| *t == op)
                .count()
        }
        let stack = liberation_stack();
        let fo = test_font_objs(&["liberation"]);
        let exact = build_content(&page(&stack, true), &fo, &stack);
        let grown = build_content(&page(&stack, false), &fo, &stack);
        /* One clip per content pass (shading, text, borders). */
        assert_eq!(ops(&exact, "W"), 3, "the exact cell is clipped");
        assert_eq!(ops(&grown, "W"), 0, "a growing row is not clipped");
        /* 30 pt of a 3 × 22 pt paragraph: lines 1-2 start inside the row
        (line 2 straddles and is cut by the clip), line 3 is dropped. */
        let (te, tg) = (ops(&exact, "Tm"), ops(&grown, "Tm"));
        assert!(te > 0 && te < tg, "exact {te} vs grown {tg} glyph matrices");
    }

    /// Issue #79 — a `<w:bidiVisual>` table (mirrored by
    /// `layout::mirror_bidi_visual`) paints its LOGICAL first cell at the
    /// right: the cell texts' text-matrix x operands, in emission (logical)
    /// order, descend — the order a right-to-left reader / `pdftotext`
    /// reconstructs. The unmirrored table ascends.
    #[test]
    fn bidi_visual_table_paints_logical_first_cell_rightmost() {
        fn tm_xs(content: &[u8]) -> Vec<f32> {
            let s = String::from_utf8_lossy(content);
            let tokens: Vec<&str> = s.split_whitespace().collect();
            tokens
                .iter()
                .enumerate()
                .filter(|(_, t)| **t == "Tm")
                .map(|(i, _)| tokens[i - 2].parse().expect("Tm x operand"))
                .collect()
        }
        fn page(stack: &FontStack, mirrored: bool) -> PageBox {
            let cell = |text: &str, x: f32| {
                let para = layout_paragraph(ParagraphConfig {
                    text,
                    fonts: stack,
                    spans: &[plain_span(text.len() as u32)],
                    base_direction: ShapingDirection::Ltr,
                    max_width: 90.0,
                    line_height: 22.0,
                    line_height_exact: false,
                    alignment: Alignment::Start,
                    indent_start_px: 0.0,
                    indent_end_px: 0.0,
                    first_line_indent_px: 0.0,
                    hanging_indent_px: 0.0,
                    marker_text: None,
                    px_size_for_marker: 22.0,
                    inline_objects: &[],
                    tab_stops_px: &[],
                    default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
                    font_line: None,
                    hyphenation: None,
                    breaks: Default::default(),
                });
                layout::TableCellBox {
                    origin: layout::Point { x, y: 0.0 },
                    size: layout::Size {
                        width: 100.0,
                        height: 30.0,
                    },
                    grid_span: 1,
                    v_merge: engine::VMergeRole::None,
                    borders: engine::default_word_borders(),
                    shading: None,
                    content: vec![LayoutBlock::Paragraph(para)],
                    padding_left: 2.0,
                    padding_top: 0.0,
                    padding_right: 6.0,
                    padding_bottom: 0.0,
                    ..Default::default()
                }
            };
            let row = layout::TableRowBox {
                origin: layout::Point { x: 0.0, y: 0.0 },
                size: layout::Size {
                    width: 300.0,
                    height: 30.0,
                },
                cells: vec![cell("a", 0.0), cell("b", 100.0), cell("c", 200.0)].into(),
                header: false,
                cant_split: false,
                source_row: 0,
                exact_height: false,
                border_above: 0.0,
                border_below: 0.0,
                ..Default::default()
            };
            let mut table = TableBox {
                origin: layout::Point { x: 0.0, y: 100.0 },
                size: layout::Size {
                    width: 300.0,
                    height: 30.0,
                },
                columns: vec![100.0; 3],
                rows: vec![row],
                outer_borders: engine::default_word_borders(),
                placement_dx: 0.0,
            };
            if mirrored {
                layout::mirror_bidi_visual(&mut table);
            }
            PageBox {
                size: Size {
                    width: 595.0,
                    height: 842.0,
                },
                margins: Margins::uniform(72.0),
                scale: 1.0,
                blocks: vec![LayoutBlock::Table(table)],
                header: None,
                footer: None,
                header_offset: 36.0,
                footer_offset: 36.0,
                footnotes: layout::NoteBand::default(),
                endnotes: layout::NoteBand::default(),
                hf_role: layout::HeaderRole::Default,
                page_number: 1,
                floats: Vec::new(),
                decor: Default::default(),
            }
        }
        let stack = liberation_stack();
        let fo = test_font_objs(&["liberation"]);
        let ltr = tm_xs(&build_content(&page(&stack, false), &fo, &stack));
        let rtl = tm_xs(&build_content(&page(&stack, true), &fo, &stack));
        assert_eq!(ltr.len(), 3, "{ltr:?}");
        assert_eq!(rtl.len(), 3, "{rtl:?}");
        assert!(ltr[0] < ltr[1] && ltr[1] < ltr[2], "LTR ascends: {ltr:?}");
        assert!(rtl[0] > rtl[1] && rtl[1] > rtl[2], "RTL descends: {rtl:?}");
        /* Cell 1's text starts at the mirrored cell's visual-left edge
        plus the swapped padding (its `end` margin, 6pt). */
        assert!((rtl[0] - (72.0 + 200.0 + 6.0)).abs() < 0.01, "{rtl:?}");
        assert!((ltr[0] - (72.0 + 2.0)).abs() < 0.01, "{ltr:?}");
    }

    #[test]
    fn empty_page_exports_valid_pdf() {
        let stack = FontStack::from_faces(HashMap::new(), "none");
        let page = PageBox {
            size: Size {
                width: 595.0,
                height: 842.0,
            },
            margins: Margins::uniform(72.0),
            scale: 1.0,
            blocks: vec![],
            header: None,
            footer: None,
            header_offset: 36.0,
            footer_offset: 36.0,
            footnotes: layout::NoteBand::default(),
            endnotes: layout::NoteBand::default(),
            hf_role: layout::HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        };
        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &[],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export empty page");
        assert!(out.starts_with(b"%PDF-"), "missing PDF header");
        assert!(out.ends_with(b"%%EOF"), "missing EOF marker");
    }

    #[test]
    fn exports_pdfa1b_compliance_markers() {
        let stack = liberation_stack();
        let page = hello_page(&stack);

        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::A1b,
            &mut out,
        )
        .expect("export A1b");

        let has = |needle: &[u8]| out.windows(needle.len()).any(|w| w == needle);
        assert!(out.starts_with(b"%PDF-1.4"), "PDF/A-1 must declare PDF 1.4");
        assert!(has(b"/OutputIntent"), "missing output intent");
        assert!(has(b"GTS_PDFA1"), "missing PDF/A output intent subtype");
        assert!(has(b"/DestOutputProfile"), "missing embedded ICC reference");
        assert!(has(b"acsp"), "ICC profile signature absent from stream");
        assert!(has(b"/Metadata"), "missing XMP metadata stream");
        assert!(has(b"pdfaid:part>1"), "missing pdfaid:part");
        assert!(has(b"pdfaid:conformance>B"), "missing pdfaid:conformance");
        assert!(has(b"/ID"), "missing trailer document id");
        assert!(has(b"/FontFile2"), "font not embedded");
        assert!(out.ends_with(b"%%EOF"), "missing EOF marker");
    }

    #[test]
    fn document_id_is_deterministic() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        let mut a = Vec::new();
        let mut b = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::A1b,
            &mut a,
        )
        .expect("export a");
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::A1b,
            &mut b,
        )
        .expect("export b");
        assert_eq!(a, b, "A1b export must be byte-stable for identical input");
    }

    #[test]
    fn exports_pdfa2u_compliance_markers() {
        let stack = liberation_stack();
        let page = hello_page(&stack);

        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::A2u,
            &mut out,
        )
        .expect("export A2u");

        let has = |needle: &[u8]| out.windows(needle.len()).any(|w| w == needle);
        assert!(out.starts_with(b"%PDF-1.7"), "PDF/A-2 must declare PDF 1.7");
        assert!(has(b"/OutputIntent"), "missing output intent");
        assert!(
            has(b"GTS_PDFA1"),
            "missing PDF/A output intent subtype (GTS_PDFA1 covers parts 1-4)"
        );
        assert!(has(b"/DestOutputProfile"), "missing embedded ICC reference");
        assert!(has(b"acsp"), "ICC profile signature absent from stream");
        assert!(has(b"/Metadata"), "missing XMP metadata stream");
        assert!(has(b"pdfaid:part>2"), "missing pdfaid:part 2");
        assert!(has(b"pdfaid:conformance>U"), "missing pdfaid:conformance U");
        assert!(has(b"/ID"), "missing trailer document id");
        assert!(has(b"/FontFile2"), "font not embedded");
        assert!(
            has(b"/ToUnicode"),
            "level U requires the text-to-Unicode mapping"
        );
        assert!(out.ends_with(b"%%EOF"), "missing EOF marker");
    }

    #[test]
    fn a2u_export_is_byte_stable() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        let mut a = Vec::new();
        let mut b = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::A2u,
            &mut a,
        )
        .expect("export a");
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::A2u,
            &mut b,
        )
        .expect("export b");
        assert_eq!(a, b, "A2u export must be byte-stable for identical input");
    }

    #[test]
    fn exports_pdfx3_markers() {
        let stack = liberation_stack();
        let page = hello_page(&stack);

        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::X3,
            &mut out,
        )
        .expect("export X3");

        let has = |needle: &[u8]| out.windows(needle.len()).any(|w| w == needle);
        assert!(
            out.starts_with(b"%PDF-1.4"),
            "PDF/X-3:2003 must declare PDF 1.4"
        );
        assert!(has(b"/OutputIntent"), "missing output intent");
        assert!(
            has(b"/S /GTS_PDFX"),
            "output intent subtype must be GTS_PDFX"
        );
        assert!(
            has(b"/OutputConditionIdentifier"),
            "missing output condition identifier"
        );
        assert!(has(b"/DestOutputProfile"), "missing embedded ICC reference");
        assert!(has(b"acsp"), "ICC profile signature absent from stream");
        assert!(
            has(b"GTS_PDFXVersion"),
            "missing GTS_PDFXVersion in the Info dictionary"
        );
        assert!(has(b"PDF/X-3:2003"), "missing PDF/X version string");
        assert!(has(b"/Title"), "X-3 requires /Title in the Info dictionary");
        assert!(has(b"/CreationDate"), "X-3 requires /CreationDate");
        assert!(has(b"/ModDate"), "X-3 requires /ModDate");
        assert!(
            has(b"/Trapped /False"),
            "X-3 requires an explicit trapped state"
        );
        assert!(has(b"/TrimBox"), "X-3 requires a TrimBox on every page");
        assert!(has(b"/ID"), "missing trailer document id");
        assert!(has(b"/FontFile2"), "font not embedded");
        assert!(
            has(b"pdfxid:GTS_PDFXVersion"),
            "XMP must mirror the Info dict's PDF/X version claim"
        );
        assert!(out.ends_with(b"%%EOF"), "missing EOF marker");
    }

    /// The X-3 TrimBox rides on every page and equals the MediaBox — the
    /// non-X profiles must not grow one.
    #[test]
    fn trim_box_is_x3_only() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        for profile in [PdfProfile::Plain, PdfProfile::A1b, PdfProfile::A2u] {
            let mut out = Vec::new();
            export_pdf(
                std::slice::from_ref(&page),
                &stack,
                &["Hello world"],
                profile,
                &mut out,
            )
            .expect("export");
            assert!(
                !out.windows(8).any(|w| w == b"/TrimBox"),
                "{profile:?} must not emit a TrimBox"
            );
        }
    }

    #[test]
    fn deflate_round_trips() {
        use flate2::read::ZlibDecoder;
        use std::io::Read;
        let data: &[u8] = b"PDF content PDF content PDF content PDF content";
        let z = deflate(data);
        let mut back = Vec::new();
        ZlibDecoder::new(&z[..])
            .read_to_end(&mut back)
            .expect("inflate");
        assert_eq!(back, data, "zlib round-trip must be lossless");
    }

    #[test]
    fn compressed_pdf_declares_filters_and_tounicode() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export");

        let has = |n: &[u8]| out.windows(n.len()).any(|w| w == n);
        assert!(has(b"/FlateDecode"), "streams must declare FlateDecode");
        assert!(
            has(b"/ToUnicode"),
            "Type0 font must reference a ToUnicode CMap"
        );
        /* FontFile2 keeps the uncompressed program length in Length1. */
        assert!(has(b"/Length1"), "FontFile2 missing Length1");
    }

    #[test]
    fn to_unicode_map_covers_source_chars() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        let map = text_map::harvest(std::slice::from_ref(&page), &["Hello world"], &stack);
        let liberation = map.get("liberation").expect("liberation font mapped");
        let covered: HashSet<char> = liberation.values().flatten().copied().collect();
        for ch in "Helo wrd".chars() {
            assert!(covered.contains(&ch), "ToUnicode map missing {ch:?}");
        }
    }

    /* ================================================================
    Issue #327 — font subsetting.
    ================================================================ */

    fn liberation_amiri_stack() -> FontStack {
        let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
        for (id, bytes) in [
            (
                "liberation",
                &include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf")[..],
            ),
            (
                "amiri",
                &include_bytes!("../../../ts/fonts/Amiri-Regular.ttf")[..],
            ),
        ] {
            let face = LoadedFont::parse(id.into(), bytes.to_vec()).expect("parse font");
            faces.insert(id.to_string(), Arc::new(face));
        }
        FontStack::from_faces(faces, "liberation")
    }

    /// One page: a Latin sentence in Liberation Sans, then an Arabic one
    /// in Amiri (explicit families, so each script embeds its own face).
    fn mixed_script_page(stack: &FontStack) -> (PageBox, String) {
        mixed_script_page_with(stack, "liberation", "amiri")
    }

    /// [`mixed_script_page`] with the Latin / Arabic face ids chosen.
    fn mixed_script_page_with(
        stack: &FontStack,
        latin_id: &str,
        arabic_id: &str,
    ) -> (PageBox, String) {
        let latin = "Subset fonts keep a one-page PDF small. ";
        let arabic = "الخط العربي جميل ومتصل.";
        let text = format!("{latin}{arabic}");
        let split = latin.len() as u32;
        let spans = [
            StyleSpan {
                font_family: Some(latin_id.into()),
                ..plain_span(split)
            },
            StyleSpan {
                start: split,
                end: text.len() as u32,
                font_family: Some(arabic_id.into()),
                ..plain_span(0)
            },
        ];
        (page_with(stack, &text, &spans, None), text)
    }

    fn export_bytes(page: &PageBox, stack: &FontStack, text: &str, profile: PdfProfile) -> Vec<u8> {
        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(page),
            stack,
            &[text],
            profile,
            &mut out,
        )
        .expect("export");
        out
    }

    /// The subset program a `FontFile2` stream carries, inflated.
    fn font_files(pdf: &[u8]) -> Vec<(i64, Vec<u8>)> {
        use flate2::read::ZlibDecoder;
        use std::io::Read;
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(p) = find(&pdf[from..], b"/Length1 ").map(|p| p + from) {
            let digits: String = pdf[p + 9..]
                .iter()
                .take_while(|b| b.is_ascii_digit())
                .map(|&b| b as char)
                .collect();
            let start = find(&pdf[p..], b"stream\n").expect("stream body") + p + 7;
            let end = find(&pdf[start..], b"endstream").expect("endstream") + start;
            let mut program = Vec::new();
            ZlibDecoder::new(&pdf[start..end])
                .read_to_end(&mut program)
                .expect("inflate font program");
            out.push((digits.parse().expect("Length1"), program));
            from = end;
        }
        out
    }

    /// Issue #327's acceptance bound, in-process (the browser twin lives
    /// in `tools/pdf-validate`): a one-page mixed-script document's PDF is
    /// under 10 % of the raw size of the font files it embeds, under every
    /// profile — impossible with the old full embedding (either face alone
    /// is far larger than 10 % of the pair).
    #[test]
    fn one_page_export_is_under_ten_percent_of_raw_fonts() {
        let stack = liberation_amiri_stack();
        let (page, text) = mixed_script_page(&stack);
        let raw: usize = ["liberation", "amiri"]
            .iter()
            .map(|id| stack.face(id).expect("face").data().len())
            .sum();
        for profile in [
            PdfProfile::Plain,
            PdfProfile::A1b,
            PdfProfile::A2u,
            PdfProfile::X3,
        ] {
            let out = export_bytes(&page, &stack, &text, profile);
            assert_eq!(
                test_support::embedded_font_names(&out),
                ["liberation", "amiri"],
                "{profile:?}: both faces embedded"
            );
            assert!(
                out.len() * 10 < raw,
                "{profile:?}: {} B is not under 10 % of {raw} B of raw font data",
                out.len()
            );
        }
    }

    /// Every place the PDF names a glyph speaks the subset's renumbered
    /// ids: content codes decode back to the source text through
    /// `/ToUnicode`, `/W` covers exactly `.notdef` + the shown glyphs, the
    /// names carry a six-letter subset tag, and (A-1b only) a `/CIDSet`
    /// marks every glyph of the embedded program.
    #[test]
    fn subset_dictionaries_follow_the_renumbering() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        for profile in [
            PdfProfile::Plain,
            PdfProfile::A1b,
            PdfProfile::A2u,
            PdfProfile::X3,
        ] {
            let out = export_bytes(&page, &stack, "Hello world", profile);
            let has = |n: &[u8]| find(&out, n).is_some();
            let body = String::from_utf8_lossy(&out);

            /* Subset tag `ABCDEF+liberation` on Type0, CIDFont, FontName. */
            let tagged = body
                .match_indices("+liberation")
                .filter(|(i, _)| {
                    body[..*i].len() >= 7
                        && body.as_bytes()[i - 7] == b'/'
                        && body.as_bytes()[i - 6..*i]
                            .iter()
                            .all(u8::is_ascii_uppercase)
                })
                .count();
            assert_eq!(tagged, 3, "{profile:?}: tagged BaseFont x2 + FontName");

            /* Content codes → text through the font's own ToUnicode. */
            let cmaps = test_support::to_unicode_cmaps(&out);
            assert_eq!(cmaps.len(), 1, "{profile:?}");
            let shown: String = test_support::content_streams(&out)
                .iter()
                .flat_map(|s| test_support::text_blocks(s))
                .map(|b| test_support::decode_codes(&b, &cmaps[0]))
                .collect();
            assert_eq!(shown, "Hello world", "{profile:?}");
            /* "Hello world" has 8 distinct glyphs (H e l o space w r d):
            codes 1..=8, plus .notdef at 0 in /W. */
            assert_eq!(
                cmaps[0].keys().copied().collect::<Vec<_>>(),
                (1..=8).collect::<Vec<u16>>(),
                "{profile:?}: ToUnicode keyed by the subset codes"
            );
            let w_start = body.find("/W [0 [").expect("/W array") + "/W [0 [".len();
            let w_len = body[w_start..].find(']').expect("/W end");
            assert_eq!(
                body[w_start..w_start + w_len].split_whitespace().count(),
                9,
                "{profile:?}: /W covers .notdef + 8 shown glyphs"
            );

            /* The program is a real subset, CIDToGIDMap stays Identity. */
            let files = font_files(&out);
            assert_eq!(files.len(), 1, "{profile:?}");
            let (length1, program) = &files[0];
            assert_eq!(*length1 as usize, program.len(), "{profile:?}: Length1");
            let raw = stack.face("liberation").expect("face").data().len();
            assert!(program.len() * 50 < raw, "{profile:?}: {} B", program.len());
            assert!(has(b"/CIDToGIDMap /Identity"), "{profile:?}");
            let maxp = font_program::sfnt_table(program, *b"maxp").expect("maxp");
            let num_glyphs = u16::from_be_bytes([maxp[4], maxp[5]]);
            assert!(num_glyphs >= 9, "{profile:?}: {num_glyphs}");

            /* /CIDSet: PDF/A-1b alone, covering 0..num_glyphs. */
            assert_eq!(
                has(b"/CIDSet"),
                profile == PdfProfile::A1b,
                "{profile:?}: /CIDSet"
            );
            if profile == PdfProfile::A1b {
                let bits = font_program::cid_set_bytes(num_glyphs);
                assert!(find(&out, &bits).is_some(), "CIDSet stream bytes");
            }
        }
    }

    /// The tab-leader fill glyph joins the subset (and its `/ToUnicode`
    /// entry follows it) only because it is actually shown.
    #[test]
    fn subset_includes_the_tab_leader_fill_glyph() {
        let stack = liberation_stack();
        let page = page_with_tab_leader(&stack, Some(TabLeaderKind::Dot));
        let out = export_bytes(&page, &stack, "Entry\t1", PdfProfile::A2u);
        let cmaps = test_support::to_unicode_cmaps(&out);
        let texts: Vec<String> = test_support::content_streams(&out)
            .iter()
            .flat_map(|s| test_support::text_blocks(s))
            .map(|b| test_support::decode_codes(&b, &cmaps[0]))
            .collect();
        assert!(texts.iter().any(|t| t == "Entry1"), "{texts:?}");
        assert!(
            texts
                .iter()
                .any(|t| !t.is_empty() && t.chars().all(|c| c == '.')),
            "dot leader decodes to periods: {texts:?}"
        );
    }

    /// A face the subsetter rejects falls back to the pre-#327 full
    /// embedding — whole program, untagged name, shaped glyph ids as codes,
    /// no `/CIDSet` — and the other faces keep subsetting.
    #[test]
    fn unsubsettable_face_falls_back_to_full_embedding() {
        let stack = liberation_stack();
        let page = hello_page(&stack);
        font_program::REJECT_SUBSET.with(|r| r.set(true));
        let out = export_bytes(&page, &stack, "Hello world", PdfProfile::A1b);
        font_program::REJECT_SUBSET.with(|r| r.set(false));

        let face = stack.face("liberation").expect("face");
        let files = font_files(&out);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].1, face.data(), "the whole font file, verbatim");
        assert_eq!(files[0].0 as usize, face.data().len(), "Length1");
        assert!(find(&out, b"/BaseFont /liberation").is_some(), "untagged");
        assert!(find(&out, b"/CIDSet").is_none(), "no subset, no CIDSet");
        let expected: Vec<u16> = "Helloworld"
            .chars()
            .map(|c| face.glyph_id(c).expect("glyph"))
            .collect();
        let shown: Vec<u16> = test_support::content_streams(&out)
            .iter()
            .flat_map(|s| test_support::text_blocks(s))
            .flatten()
            .filter(|&g| Some(g) != face.glyph_id(' '))
            .collect();
        assert_eq!(shown, expected, "codes are the shaped glyph ids");
    }

    /* ================================================================
    Issue #361 — a CFF-flavoured OpenType face embeds as `CIDFontType0`
    with its bare CFF program in a `FontFile3 /Subtype /CIDFontType0C`.
    ================================================================ */

    const LIBERATION_TTF: &[u8] = include_bytes!("../../../ts/fonts/LiberationSans-Regular.ttf");
    const NASKH_TTF: &[u8] = include_bytes!("../../../ts/fonts/NotoNaskhArabic-Regular.ttf");

    /// A Latin + Arabic stack under ids `{prefix}-latin` / `{prefix}-arabic`:
    /// the shipped OFL TrueType faces (Liberation Sans, Noto Naskh Arabic),
    /// or — `cff` — their CFF twins synthesized at test time. Returns the
    /// stack and the summed raw size of its two font files.
    fn script_stack(prefix: &str, cff: bool) -> (FontStack, usize) {
        let mut faces: HashMap<String, Arc<LoadedFont>> = HashMap::new();
        let mut raw = 0;
        for (script, ttf, family) in [
            ("latin", LIBERATION_TTF, "NGE Synth Sans"),
            ("arabic", NASKH_TTF, "NGE Synth Naskh"),
        ] {
            let bytes = if cff {
                cff_test_font::cff_from_truetype(ttf, family)
            } else {
                ttf.to_vec()
            };
            raw += bytes.len();
            let id = format!("{prefix}-{script}");
            let face = LoadedFont::parse(id.clone(), bytes).expect("parse font");
            faces.insert(id, Arc::new(face));
        }
        (
            FontStack::from_faces(faces, &format!("{prefix}-latin")),
            raw,
        )
    }

    /// Every `FontFile3` program in `pdf`, inflated, in file order.
    fn font_file3_programs(pdf: &[u8]) -> Vec<Vec<u8>> {
        use flate2::read::ZlibDecoder;
        use std::io::Read;
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(p) = find(&pdf[from..], b"/Subtype /CIDFontType0C").map(|p| p + from) {
            let start = find(&pdf[p..], b"stream\n").expect("stream body") + p + 7;
            let end = find(&pdf[start..], b"endstream").expect("endstream") + start;
            let mut program = Vec::new();
            ZlibDecoder::new(&pdf[start..end])
                .read_to_end(&mut program)
                .expect("inflate CFF program");
            out.push(program);
            from = end;
        }
        out
    }

    #[test]
    fn cff_faces_embed_as_cid_font_type0_with_bare_cff_programs() {
        let (stack, raw) = script_stack("cff", true);
        let (page, text) = mixed_script_page_with(&stack, "cff-latin", "cff-arabic");
        for profile in [
            PdfProfile::Plain,
            PdfProfile::A1b,
            PdfProfile::A2u,
            PdfProfile::X3,
        ] {
            let out = export_bytes(&page, &stack, &text, profile);
            let count = |n: &[u8]| out.windows(n.len()).filter(|w| w == &n).count();
            assert_eq!(
                test_support::embedded_font_names(&out),
                ["cff-latin", "cff-arabic"],
                "{profile:?}"
            );
            assert_eq!(
                count(b"/Subtype /CIDFontType0\n"),
                2,
                "{profile:?}: CIDFont type"
            );
            assert_eq!(count(b"/FontFile3"), 2, "{profile:?}: descriptor key");
            assert_eq!(count(b"/Subtype /CIDFontType0C"), 2, "{profile:?}");
            for absent in [
                &b"/CIDFontType2"[..],
                b"/FontFile2",
                b"/Length1",
                b"/CIDToGIDMap",
            ] {
                assert_eq!(
                    count(absent),
                    0,
                    "{profile:?}: {}",
                    String::from_utf8_lossy(absent)
                );
            }
            assert!(
                out.len() * 10 < raw,
                "{profile:?}: {} B vs {raw} B of raw CFF font data",
                out.len()
            );

            /* Each program is a CID-keyed bare CFF whose glyphs are exactly
            CIDs 0..n (identity charset) — what the /CIDSet must list. */
            let programs = font_file3_programs(&out);
            assert_eq!(programs.len(), 2, "{profile:?}");
            for program in &programs {
                assert_eq!(&program[..4], &[1, 0, 4, 4], "{profile:?}: CFF header");
                let cff =
                    rustybuzz::ttf_parser::cff::Table::parse(program).expect("CFF program parses");
                let n = cff.number_of_glyphs();
                assert!(n > 2, "{profile:?}");
                for g in 0..n {
                    assert_eq!(
                        cff.glyph_cid(rustybuzz::ttf_parser::GlyphId(g)),
                        Some(g),
                        "{profile:?}"
                    );
                }
                if profile == PdfProfile::A1b {
                    let bits = font_program::cid_set_bytes(n);
                    assert!(find(&out, &bits).is_some(), "CIDSet covers 0..{n}");
                }
            }
            assert_eq!(
                count(b"/CIDSet"),
                2 * usize::from(profile == PdfProfile::A1b)
            );

            /* /ToUnicode follows the subset codes: the Latin face maps back
            to the Latin sentence's characters, the Arabic one to Arabic. */
            let cmaps = test_support::to_unicode_cmaps(&out);
            assert_eq!(cmaps.len(), 2, "{profile:?}");
            let latin: String = cmaps[0].values().map(String::as_str).collect();
            for ch in "SubsetfonkpaPDFml.".chars() {
                assert!(latin.contains(ch), "{profile:?}: Latin CMap lacks {ch:?}");
            }
            assert!(
                cmaps[1]
                    .values()
                    .flat_map(|s| s.chars())
                    .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c)),
                "{profile:?}: Arabic CMap"
            );
            assert_eq!(
                cmaps[0].keys().copied().collect::<Vec<_>>(),
                (1..=cmaps[0].len() as u16).collect::<Vec<_>>(),
                "{profile:?}: codes are the subset's dense ids"
            );
        }
    }

    /// The CFF branch leaves TrueType output alone: a TrueType face still
    /// embeds as `CIDFontType2` + `FontFile2` (+ `/Length1`, Identity map).
    #[test]
    fn truetype_faces_keep_cid_font_type2() {
        let (stack, _) = script_stack("tt", false);
        let (page, text) = mixed_script_page_with(&stack, "tt-latin", "tt-arabic");
        let out = export_bytes(&page, &stack, &text, PdfProfile::A2u);
        let count = |n: &[u8]| out.windows(n.len()).filter(|w| w == &n).count();
        assert_eq!(count(b"/Subtype /CIDFontType2"), 2);
        assert_eq!(count(b"/FontFile2"), 2);
        assert_eq!(count(b"/Length1"), 2);
        assert_eq!(count(b"/CIDToGIDMap /Identity"), 2);
        assert_eq!(count(b"/FontFile3"), 0);
    }

    /// Issue #392 — every `/FontDescriptor` carries its own face's metrics
    /// (`font_descriptor`), not the old shared constants: the same values
    /// for a TrueType face and its CFF twin, and in every profile (the
    /// tagged one packs its objects into an object stream). Noto Naskh has
    /// a zero `sCapHeight` / `sxHeight` and no `H` / `x`: its cap height is
    /// its ascent and `/XHeight` is left out.
    #[test]
    fn font_descriptors_carry_each_faces_own_metrics() {
        /* `/FontName` suffix → the keys from `/Flags` to `/StemV`. */
        let descriptors = |pdf: &str| -> BTreeMap<String, String> {
            pdf.split("/Type /FontDescriptor")
                .skip(1)
                .map(|d| {
                    let d = &d[..d.find(">>").expect("dict end")];
                    let tokens: Vec<&str> = d.split_whitespace().collect();
                    let name = tokens[1].rsplit('+').next().expect("name").to_string();
                    let from = tokens.iter().position(|t| *t == "/Flags").expect("/Flags");
                    let to = tokens.iter().position(|t| *t == "/StemV").expect("/StemV");
                    (name, tokens[from..to + 2].join(" "))
                })
                .collect()
        };
        let latin = "/Flags 4 /FontBBox [-544 -303 1302 980] /ItalicAngle 0 \
                     /Ascent 905 /Descent -212 /CapHeight 688 /XHeight 528 /StemV 86";
        let arabic = "/Flags 4 /FontBBox [-249 -610 6092 1056] /ItalicAngle 0 \
                      /Ascent 1069 /Descent -634 /CapHeight 1069 /StemV 86";
        for (prefix, cff) in [("tt", false), ("cff", true)] {
            let (stack, _) = script_stack(prefix, cff);
            let (page, text) = mixed_script_page_with(
                &stack,
                &format!("{prefix}-latin"),
                &format!("{prefix}-arabic"),
            );
            for profile in [
                PdfProfile::Plain,
                PdfProfile::A1b,
                PdfProfile::A2u,
                PdfProfile::X3,
                PdfProfile::Ua1,
            ] {
                let out = export_bytes(&page, &stack, &text, profile);
                let got = descriptors(&test_support::searchable_text(&out));
                let want = BTreeMap::from([
                    (format!("{prefix}-arabic"), arabic.to_string()),
                    (format!("{prefix}-latin"), latin.to_string()),
                ]);
                assert_eq!(got, want, "{prefix} {profile:?}");
            }
        }
    }

    /// `tools/pdf-validate --native` (issue #361): write the CFF fixture —
    /// and its TrueType twin, for the visual comparison — under every
    /// profile, to `$PDF_VALIDATE_NATIVE_OUT/<profile>/` (default
    /// `<repo>/tmp/pdf-validate/native`), for veraPDF. Each `<name>.pdf`
    /// gets a `<name>.font-sizes.json` sidecar (face id → raw font-file
    /// bytes) so the harness's one-page size gate covers these faces too.
    /// `#[ignore]`d: it writes files rather than asserting, like the
    /// fixture regenerators.
    #[test]
    #[ignore = "writes tmp/pdf-validate/native/*.pdf for tools/pdf-validate --native"]
    fn write_native_pdf_validate_outputs() {
        let root = std::env::var_os("PDF_VALIDATE_NATIVE_OUT")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("../../tmp/pdf-validate/native")
            });
        let (cff, _) = script_stack("cff", true);
        let (tt, _) = script_stack("tt", false);
        let sizes = |stack: &FontStack, prefix: &str| {
            let entry = |script: &str| {
                let id = format!("{prefix}-{script}");
                let len = stack.face(&id).expect("face").data().len();
                format!("\"{id}\": {len}")
            };
            format!("{{ {}, {} }}\n", entry("latin"), entry("arabic"))
        };
        for (profile, dir) in [
            (PdfProfile::Plain, "plain"),
            (PdfProfile::A1b, "1b"),
            (PdfProfile::A2u, "2u"),
            (PdfProfile::X3, "x3"),
            /* Issue #360 — tagged; `--profile ua1` also size-compares
            each file against its `2u` twin. */
            (PdfProfile::Ua1, "ua1"),
        ] {
            let dir = root.join(dir);
            std::fs::create_dir_all(&dir).expect("create output dir");
            for (name, stack, prefix) in [("cff-mixed", &cff, "cff"), ("truetype-mixed", &tt, "tt")]
            {
                let (page, text) = mixed_script_page_with(
                    stack,
                    &format!("{prefix}-latin"),
                    &format!("{prefix}-arabic"),
                );
                let path = dir.join(format!("{name}.pdf"));
                std::fs::write(&path, export_bytes(&page, stack, &text, profile))
                    .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
                std::fs::write(
                    dir.join(format!("{name}.font-sizes.json")),
                    sizes(stack, prefix),
                )
                .expect("write font-size sidecar");
                eprintln!("wrote {}", path.display());
            }
            /* Issue #680 — the text layer (harakat, a ligature glyph
            shared with U+FB01, an NBSP sharing the space glyph, Kashida)
            with its `/ActualText` spans, tagged under ua1: veraPDF checks
            every profile; `text_map_tests` checks the text itself. */
            let (stack, page, texts) = text_map_tests::text_layer_fixture();
            let mut pdf = Vec::new();
            export_pdf(
                std::slice::from_ref(&page),
                &stack,
                &texts,
                profile,
                &mut pdf,
            )
            .expect("export the text-layer page");
            std::fs::write(dir.join("text-layer.pdf"), &pdf).expect("write text-layer.pdf");
            let sizes_of = |ids: &[&str]| {
                let sizes: Vec<String> = ids
                    .iter()
                    .filter_map(|id| {
                        stack
                            .face(id)
                            .map(|f| format!("\"{id}\": {}", f.data().len()))
                    })
                    .collect();
                format!("{{ {} }}\n", sizes.join(", "))
            };
            std::fs::write(
                dir.join("text-layer.font-sizes.json"),
                sizes_of(&["liberation", "amiri", "carlito", "noto-naskh"]),
            )
            .expect("write font-size sidecar");
            eprintln!("wrote {}", dir.join("text-layer.pdf").display());
            /* Issue #192 — a photo in the four inks of a printing house. */
            let path = dir.join("four-inks.pdf");
            std::fs::write(&path, image_export_tests::four_inks(profile))
                .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
            std::fs::write(
                dir.join("four-inks.font-sizes.json"),
                sizes_of(&["liberation"]),
            )
            .expect("write font-size sidecar");
            eprintln!("wrote {}", path.display());
            /* Issue #856 — every paint of a drawing: colours, alpha,
            gradients, a fading one, dashes, turned text, a picture. */
            let path = dir.join("drawings.pdf");
            std::fs::write(&path, drawing_tests::every_paint(profile))
                .unwrap_or_else(|e| panic!("write {}: {e}", path.display()));
            std::fs::write(
                dir.join("drawings.font-sizes.json"),
                sizes_of(&["liberation"]),
            )
            .expect("write font-size sidecar");
            eprintln!("wrote {}", path.display());
            /* Issue #191 — cropped, padded, turned and mirrored pictures:
            the clip and the matrices inside `q` / `Q` (and, under ua1,
            inside each picture's `Figure` sequence). */
            let (stack, page, media, text) = image_export_tests::framed_pictures_fixture();
            let mut pdf = Vec::new();
            export_pdf_with_media(
                std::slice::from_ref(&page),
                &stack,
                &[text],
                &media,
                profile,
                &mut pdf,
            )
            .expect("export the framed pictures");
            std::fs::write(dir.join("framed-pictures.pdf"), &pdf)
                .expect("write framed-pictures.pdf");
            let raw = stack.face("liberation").expect("face").data().len();
            std::fs::write(
                dir.join("framed-pictures.font-sizes.json"),
                format!("{{ \"liberation\": {raw} }}\n"),
            )
            .expect("write font-size sidecar");
            eprintln!("wrote {}", dir.join("framed-pictures.pdf").display());
            /* Issue #861 — colour emoji, as pictures. */
            let (stack, page, texts) = text_map_tests::emoji_fixture();
            let mut pdf = Vec::new();
            export_pdf(
                std::slice::from_ref(&page),
                &stack,
                &texts,
                profile,
                &mut pdf,
            )
            .expect("export the emoji page");
            std::fs::write(dir.join("emoji.pdf"), &pdf).expect("write emoji.pdf");
            let size = stack.face("liberation").expect("face").data().len();
            std::fs::write(
                dir.join("emoji.font-sizes.json"),
                format!("{{ \"liberation\": {size} }}\n"),
            )
            .expect("write font-size sidecar");
            eprintln!("wrote {}", dir.join("emoji.pdf").display());
        }
    }

    /* ================================================================
    Issue #144 — tab leaders (`<w:tab w:leader>`; TOC dot leaders) reach
    the exported PDF as real, extractable ink.
    ================================================================ */

    /// One line, a right tab stop near the end, optionally leadered —
    /// the TOC entry shape ("Entry" + tab + "1").
    fn page_with_tab_leader(stack: &FontStack, leader: Option<TabLeaderKind>) -> PageBox {
        let text = "Entry\t1";
        let mut para = layout_paragraph(ParagraphConfig {
            text,
            fonts: stack,
            spans: &[plain_span(text.len() as u32)],
            base_direction: ShapingDirection::Ltr,
            max_width: 300.0,
            line_height: 22.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 18.0,
            inline_objects: &[],
            tab_stops_px: &[(250.0, layout::paragraph::TabKind::Right, leader)],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        para.source_paragraph_id = 0;
        PageBox {
            size: Size {
                width: 595.0,
                height: 842.0,
            },
            margins: Margins::uniform(72.0),
            scale: 1.0,
            blocks: vec![LayoutBlock::Paragraph(para)],
            header: None,
            footer: None,
            header_offset: 36.0,
            footer_offset: 36.0,
            footnotes: layout::NoteBand::default(),
            endnotes: layout::NoteBand::default(),
            hf_role: layout::HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        }
    }

    /// The dot-leader tiling in `emit_tab_leader_glyphs` must add exactly
    /// one more shown glyph each time the tab's advance grows by exactly
    /// one period's width — the invariant a correctly fixed-pitch tiler
    /// holds regardless of the exact padding/anchoring constants it uses
    /// internally. This is the "expected count" half of #144's acceptance
    /// (the text-extraction half is `tab_leader_dot_glyph_maps_to_unicode_dot`
    /// below).
    #[test]
    fn emit_tab_leader_glyphs_dot_count_scales_with_span() {
        let stack = liberation_stack();
        let face = stack.face("liberation").expect("liberation face");
        let px = 18.0_f32;
        let step = face
            .glyph_metrics('.', px)
            .expect("liberation must shape a period")
            .advance_width;
        assert!(step > 0.0);
        let fo = test_font_objs(&["liberation"]);
        let font = LeaderFont {
            face,
            fo: &fo[0].1,
            px_size: px,
        };
        let count = |b: &[u8]| b.windows(4).filter(|w| w == b" Tj\n").count();

        let mut narrow = Content::new();
        assert!(emit_tab_leader_glyphs(
            &mut narrow,
            200.0,
            &font,
            '.',
            0.0,
            300.0,
            50.0
        ));
        let narrow_bytes = narrow.finish().to_vec();
        let base = count(&narrow_bytes);
        assert!(base > 0, "a 300 pt tab at 18 px must fit at least one dot");

        let mut wider = Content::new();
        assert!(emit_tab_leader_glyphs(
            &mut wider,
            200.0,
            &font,
            '.',
            0.0,
            300.0 + step,
            50.0
        ));
        let wider_bytes = wider.finish().to_vec();
        assert_eq!(
            count(&wider_bytes),
            base + 1,
            "widening the tab by exactly one glyph's advance must show exactly one more dot"
        );

        /* A tab narrower than the padding shapes nothing (but is not a
        missing-glyph failure — the caller must not fall back to a rule). */
        let mut empty = Content::new();
        assert!(emit_tab_leader_glyphs(
            &mut empty, 200.0, &font, '.', 0.0, 2.0, 50.0
        ));
        assert!(count(&empty.finish()) == 0);
    }

    /// A leadered right tab adds glyph shows to the content stream that a
    /// plain (unleadered) tab at the same stop does not — mirrors
    /// `list_marker_glyphs_reach_the_content_stream`'s technique. A
    /// document with no leader tabs is byte-for-byte unaffected (every
    /// pre-existing test in this module still passes unchanged).
    #[test]
    fn tab_leader_dot_glyphs_reach_the_content_stream() {
        let stack = liberation_stack();
        let leadered = page_with_tab_leader(&stack, Some(TabLeaderKind::Dot));
        let plain = page_with_tab_leader(&stack, None);
        let fo = test_font_objs(&["liberation"]);
        let shows = |c: &[u8]| c.windows(4).filter(|w| w == b" Tj\n").count();
        let with_leader = shows(&build_content(&leadered, &fo, &stack));
        let without = shows(&build_content(&plain, &fo, &stack));
        assert!(
            with_leader > without,
            "a leadered tab must add glyph shows: {with_leader} vs {without}"
        );
    }

    /// The leader glyph's id is synthesized on the fly (it never rides a
    /// layout-produced cluster), so `add_run_mappings` alone would leave
    /// it out of `/ToUnicode` — a viewer would then extract the dots as
    /// nothing. `text_map::harvest` must map it straight to `'.'`.
    #[test]
    fn tab_leader_dot_glyph_maps_to_unicode_dot() {
        let stack = liberation_stack();
        let page = page_with_tab_leader(&stack, Some(TabLeaderKind::Dot));
        let map = text_map::harvest(std::slice::from_ref(&page), &["Entry\t1"], &stack);
        let liberation = map.get("liberation").expect("liberation font mapped");
        let dot_gid = stack
            .face("liberation")
            .expect("liberation face")
            .glyph_id('.')
            .expect("liberation must shape a period");
        assert_eq!(
            liberation.get(&dot_gid).map(Vec::as_slice),
            Some(['.'].as_slice()),
            "the leader glyph id must decode to a literal '.' for text extraction"
        );
    }

    /// `Heavy` / `MiddleDot` leaders are Word's plain-rule kinds (see
    /// `leader_fill_char`): they must reach the content stream as fills
    /// (`re`/`f`), never as glyph shows, and must not disturb the
    /// unleadered baseline's show count.
    #[test]
    fn tab_leader_heavy_paints_a_rule_not_glyphs() {
        let stack = liberation_stack();
        let heavy = page_with_tab_leader(&stack, Some(TabLeaderKind::Heavy));
        let dot = page_with_tab_leader(&stack, Some(TabLeaderKind::Dot));
        let plain = page_with_tab_leader(&stack, None);
        let fo = test_font_objs(&["liberation"]);
        let heavy_bytes = build_content(&heavy, &fo, &stack);
        let dot_bytes = build_content(&dot, &fo, &stack);
        let plain_bytes = build_content(&plain, &fo, &stack);
        let shows = |c: &[u8]| c.windows(4).filter(|w| w == b" Tj\n").count();
        let fills = |c: &[u8]| c.windows(4).filter(|w| w == b" re\n").count();
        assert!(
            shows(&heavy_bytes) <= shows(&plain_bytes),
            "a heavy leader must not add glyph shows over the plain tab"
        );
        assert!(
            shows(&dot_bytes) > shows(&heavy_bytes),
            "a dot leader must add glyph shows a heavy leader does not"
        );
        assert!(
            fills(&heavy_bytes) > fills(&plain_bytes),
            "a heavy leader must paint a fill rule"
        );
    }

    /// List markers ("1.", "•") must reach the content stream as glyph
    /// shows — a numbered list exported without them silently loses the
    /// numbering.
    #[test]
    fn list_marker_glyphs_reach_the_content_stream() {
        let stack = liberation_stack();
        let marked = page_with(&stack, "item", &[plain_span(4)], Some("1."));
        let plain = page_with(&stack, "item", &[plain_span(4)], None);
        assert!(
            marked.blocks[0]
                .as_paragraph()
                .expect("paragraph block")
                .marker
                .is_some(),
            "layout must produce a marker box"
        );
        let fo = test_font_objs(&["liberation"]);
        let shows = |c: &[u8]| c.windows(4).filter(|w| w == b" Tj\n").count();
        let with_marker = shows(&build_content(&marked, &fo, &stack));
        let without = shows(&build_content(&plain, &fo, &stack));
        assert!(
            with_marker > without,
            "marker glyphs must add shows: {with_marker} vs {without}"
        );
    }

    /// Issue #360 — a marker glyph that shows nowhere else ("7)" over a
    /// body without a 7 or a parenthesis) still maps to Unicode: the
    /// `/ToUnicode` CMap decodes the marker's own text.
    #[test]
    fn list_marker_glyphs_map_to_unicode() {
        let stack = liberation_stack();
        let page = page_with(&stack, "item", &[plain_span(4)], Some("7)"));
        let mut out = Vec::new();
        export_pdf(&[page], &stack, &["item"], PdfProfile::A2u, &mut out).expect("export");
        let cmaps = test_support::to_unicode_cmaps(&out);
        let mapped: String = cmaps.iter().flat_map(|m| m.values()).cloned().collect();
        assert!(mapped.contains('7'), "marker digit unmapped: {mapped:?}");
        assert!(
            mapped.contains(')'),
            "marker punctuation unmapped: {mapped:?}"
        );
    }

    /// The used-font collection must see the marker run — a marker-only
    /// paragraph (no line runs) still embeds its font.
    #[test]
    fn marker_font_reaches_the_embedded_set() {
        let stack = liberation_stack();
        let run = VisualRun {
            glyphs: vec![PositionedGlyph {
                id: 20,
                cluster: 0,
                x_advance: 10.0,
                y_advance: 0.0,
                x_offset: 0.0,
                y_offset: 0.0,
                synthetic: false,
                inline_picture: None,
                inline_footnote_marker: None,
                inline_note_anchor: None,
                inline_object_height: 0.0,
                float: None,
                leader: None,
            }],
            font: "liberation".to_string(),
            direction: ShapingDirection::Ltr,
            source_range: 0..0,
            attrs: TextAttrs {
                px_size: 18.0,
                color: [0, 0, 0, 255],
                faux_bold: false,
                faux_italic: false,
                underline: engine::UnderlineStyle::None,
                strike: false,
                bg_color: None,
                baseline_shift_px: 0.0,
                fx: Default::default(),
            },
            metrics_font: None,
            reads_as: None,
            math: None,
        };
        let para = ParagraphBox {
            origin: Point { x: 36.0, y: 0.0 },
            size: Size {
                width: 100.0,
                height: 26.0,
            },
            lines: vec![],
            direction: ShapingDirection::Ltr,
            marker: Some(MarkerBox {
                line: LineBox {
                    origin: Point { x: -20.0, y: 0.0 },
                    baseline: 14.0,
                    height: 26.0,
                    spare: 0.0,
                    width: 10.0,
                    runs: vec![run].into(),
                    alignment: Alignment::Start,
                    source_start: 0,
                    segments: Vec::new(),
                    segment: 0,
                    hyphen: Default::default(),
                },
                text: "1.".to_string(),
            }),
            source_paragraph_id: ParagraphBox::NO_SOURCE_ID,
            fields: vec![],
            page_break_after_line: vec![],
            borders: None,
            shading: None,
            bars: Vec::new(),
            keep_next: false,
            flow: layout::ParaFlow::default(),
            review_mark: None,
            source: None,
        };
        let page = PageBox {
            size: Size {
                width: 595.0,
                height: 842.0,
            },
            margins: Margins::uniform(72.0),
            scale: 1.0,
            blocks: vec![LayoutBlock::Paragraph(para)],
            header: None,
            footer: None,
            header_offset: 36.0,
            footer_offset: 36.0,
            footnotes: layout::NoteBand::default(),
            endnotes: layout::NoteBand::default(),
            hf_role: layout::HeaderRole::Default,
            page_number: 1,
            floats: Vec::new(),
            decor: Default::default(),
        };
        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &[],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export marker-only paragraph");
        assert!(
            out.windows(10).any(|w| w == b"/FontFile2"),
            "marker run must contribute its font to the embedded set"
        );
    }

    /// Bold/italic on a regular-only stack resolve to faux synthesis; the
    /// PDF mirrors the canvas via `2 Tr` (fill+stroke) and a sheared Tm.
    #[test]
    fn faux_bold_italic_reach_the_content_stream() {
        let stack = liberation_stack();
        let mut span = plain_span(11);
        span.bold = true;
        span.italic = true;
        let page = page_with(&stack, "Hello world", &[span], None);
        let attrs = page.blocks[0]
            .as_paragraph()
            .expect("paragraph block")
            .lines[0]
            .runs[0]
            .attrs;
        assert!(
            attrs.faux_bold && attrs.faux_italic,
            "regular-only stack must resolve to faux synthesis"
        );
        let content = build_content(&page, &test_font_objs(&["liberation"]), &stack);
        assert!(
            find(&content, b"2 Tr\n").is_some(),
            "faux bold must set fill+stroke text rendering mode"
        );
        assert!(
            find(&content, b"0 Tr\n").is_some(),
            "text rendering mode must reset to fill after the run"
        );
        assert!(
            find(&content, b"1 0 0.22 1 ").is_some(),
            "faux italic must shear the text matrix"
        );
    }

    /// Highlight fills sit behind the `BT`/`ET` block; underline + strike
    /// fills follow it — the same layering as `render/scene.rs`.
    #[test]
    fn decorations_render_highlight_underline_strike() {
        let stack = liberation_stack();
        let mut span = plain_span(11);
        span.underline = engine::UnderlineStyle::Single;
        span.strike = true;
        span.bg_color = Some([0xFF, 0xEB, 0x78, 0xFF]);
        let page = page_with(&stack, "Hello world", &[span], None);
        let content = build_content(&page, &test_font_objs(&["liberation"]), &stack);
        let bt = find(&content, b"BT\n").expect("text block");
        let et = find(&content, b"ET\n").expect("text block end");
        let first_rect = find(&content, b" re\n").expect("highlight rect");
        assert!(
            first_rect < bt,
            "bg highlight must be filled before the text block"
        );
        assert!(
            find(&content[et..], b" re\n").is_some(),
            "underline/strike fills must follow the text block"
        );
        let rects = content.windows(4).filter(|w| w == b" re\n").count();
        assert!(
            rects >= 3,
            "highlight + underline + strike need three fills, got {rects}"
        );
    }

    /// `<w:vertAlign>` — a positive `baseline_shift_px` lifts the glyphs,
    /// i.e. a *larger* y in PDF's bottom-up space.
    #[test]
    fn baseline_shift_lifts_superscript_glyphs() {
        fn first_tm_y(content: &[u8]) -> f32 {
            let s = String::from_utf8_lossy(content);
            let tokens: Vec<&str> = s.split_whitespace().collect();
            let idx = tokens.iter().position(|t| *t == "Tm").expect("Tm op");
            tokens[idx - 1].parse().expect("Tm y operand")
        }
        let stack = liberation_stack();
        let mut shifted_span = plain_span(11);
        shifted_span.baseline_shift_px = 5.0;
        let base = page_with(&stack, "Hello world", &[plain_span(11)], None);
        let shifted = page_with(&stack, "Hello world", &[shifted_span], None);
        let fo = test_font_objs(&["liberation"]);
        let y_base = first_tm_y(&build_content(&base, &fo, &stack));
        let y_shift = first_tm_y(&build_content(&shifted, &fo, &stack));
        assert!(
            (y_shift - y_base - 5.0).abs() < 0.01,
            "positive shift must lift the glyph in PDF space: base {y_base}, shifted {y_shift}"
        );
    }

    /// `<w:pPr><w:shd>` fills behind the text; `<w:pBdr>` strokes after it.
    #[test]
    fn paragraph_shading_and_borders_are_emitted() {
        let stack = liberation_stack();
        let mut page = page_with(&stack, "Hello world", &[plain_span(11)], None);
        let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
            unreachable!("fixture emits one paragraph block");
        };
        para.shading = Some(layout::ParagraphFill {
            shade: [0xE8, 0xF0, 0xFF, 0xFF].into(),
            inset: [0.0; 2],
            lines: [[0.0; 2]; 2],
            scale: 1.0,
        });
        para.set_borders(layout::ParagraphBorders::new(
            &engine::default_word_borders(),
            [0.0; 2],
            1.0,
        ));
        let content = build_content(&page, &test_font_objs(&["liberation"]), &stack);
        let bt = find(&content, b"BT\n").expect("text block");
        let rect = find(&content, b" re\n").expect("shading rect");
        assert!(rect < bt, "paragraph shading must fill behind the text");
        let et = find(&content, b"ET\n").expect("text block end");
        assert!(
            find(&content[et..], b"\nS").is_some(),
            "paragraph borders must stroke after the text"
        );
    }

    /// Issue #307 — the tracked mark of a paragraph is on the page of a PDF
    /// too: four bars in its colour, behind the text.
    #[test]
    fn a_tracked_paragraph_mark_is_drawn() {
        let stack = liberation_stack();
        let mut page = page_with(&stack, "Hello world", &[plain_span(11)], None);
        let plain = build_content(&page, &test_font_objs(&["liberation"]), &stack);
        let LayoutBlock::Paragraph(para) = &mut page.blocks[0] else {
            unreachable!("fixture emits one paragraph block");
        };
        para.review_mark = layout::ReviewMarks::new(Some([0xFF, 0x00, 0x00, 0xFF]), Vec::new());
        let marked = build_content(&page, &test_font_objs(&["liberation"]), &stack);
        let count = |content: &[u8], what: &[u8]| {
            let at = |i: &usize| content[*i..].starts_with(what);
            (0..content.len()).filter(at).count()
        };
        assert_eq!(count(&marked, b" re\n"), count(&plain, b" re\n") + 4);
        let red = find(&marked, b"1 0 0 rg\n").expect("its colour");
        assert!(find(&marked[red..], b"BT\n").is_none(), "behind the text");
        assert!(find(&plain, b"1 0 0 rg\n").is_none());
    }

    /* ================================================================
    Issue #71 — header/footer band + footnote emission.
    ================================================================ */

    #[test]
    fn header_and_footer_bands_reach_the_content_stream() {
        let stack = liberation_stack();
        let mut page = hello_page(&stack);
        /* Reuse the laid body paragraph as band content — same font,
        same glyph machinery. */
        let band_para = match &page.blocks[0] {
            LayoutBlock::Paragraph(p) => p.clone(),
            LayoutBlock::Table(_) => unreachable!(),
        };
        page.header = Some(layout::HeaderFooterBox {
            blocks: vec![LayoutBlock::Paragraph(band_para.clone())].into(),
            source_rid: None,
        });
        page.footer = Some(layout::HeaderFooterBox {
            blocks: vec![LayoutBlock::Paragraph(band_para)].into(),
            source_rid: None,
        });

        /* Baseline: the SAME page without bands paints fewer glyph
        show ops. Content streams are uncompressed for Plain, so count
        `Tj`-family show operators via the 2-byte glyph strings. */
        let mut with_bands = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut with_bands,
        )
        .expect("export with bands");

        let mut without = page.clone();
        without.header = None;
        without.footer = None;
        let mut plain = Vec::new();
        export_pdf(
            std::slice::from_ref(&without),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut plain,
        )
        .expect("export without bands");

        assert!(
            with_bands.len() > plain.len(),
            "band glyphs must add content-stream bytes: {} vs {}",
            with_bands.len(),
            plain.len()
        );
    }

    #[test]
    fn band_only_font_is_embedded() {
        /* Design review hazard — `show_run` silently draws nothing for
        an unembedded font. A font referenced ONLY by a band must
        reach the embedded set. */
        let stack = liberation_stack();
        let page_body_less = {
            let mut page = hello_page(&stack);
            /* Move the paragraph into the FOOTER; body goes empty. */
            let para = match page.blocks.remove(0) {
                LayoutBlock::Paragraph(p) => p,
                LayoutBlock::Table(_) => unreachable!(),
            };
            page.footer = Some(layout::HeaderFooterBox {
                blocks: vec![LayoutBlock::Paragraph(para)].into(),
                source_rid: None,
            });
            page
        };
        let mut out = Vec::new();
        export_pdf(
            std::slice::from_ref(&page_body_less),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut out,
        )
        .expect("export");
        assert!(
            out.windows(10).any(|w| w == b"/FontFile2"),
            "footer-only font must be embedded"
        );
    }

    #[test]
    fn footnote_band_emits_its_separator_and_text() {
        let stack = liberation_stack();
        let mut page = hello_page(&stack);
        let note_para = match &page.blocks[0] {
            LayoutBlock::Paragraph(p) => p.clone(),
            LayoutBlock::Table(_) => unreachable!(),
        };
        page.footnotes = layout::NoteBand {
            entries: vec![layout::boxes::FootnoteEntry {
                id: 1,
                kind: engine::NoteKind::Footnote,
                marker: "1".into(),
                origin: layout::Point { x: 0.0, y: 0.0 },
                width: page.size.width - page.margins.left - page.margins.right,
                blocks: vec![LayoutBlock::Paragraph(note_para)],
                first_block_index: 0,
                continued_from_previous: false,
                continues_on_next: false,
            }],
            y: page.size.height - page.margins.bottom - 20.0,
            ..Default::default()
        };
        let mut with_notes = Vec::new();
        export_pdf(
            std::slice::from_ref(&page),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut with_notes,
        )
        .expect("export");
        let mut without = page.clone();
        without.footnotes = layout::NoteBand::default();
        let mut plain = Vec::new();
        export_pdf(
            std::slice::from_ref(&without),
            &stack,
            &["Hello world"],
            PdfProfile::Plain,
            &mut plain,
        )
        .expect("export");
        assert!(
            with_notes.len() > plain.len(),
            "footnote band adds separator rule + glyphs"
        );
    }

    /// Issue #91 — a table taller than a page is split by the paginator
    /// into per-page fragments (header row repeated); the PDF painter
    /// must paint every continuation row exactly like the canvas path:
    /// each page's content stream carries one text matrix per glyph of
    /// every row on that page, header clone included, plus cell borders.
    #[test]
    fn split_table_continuation_rows_paint_on_every_page() {
        let stack = liberation_stack();
        let para = layout_paragraph(ParagraphConfig {
            text: "hi",
            fonts: &stack,
            spans: &[plain_span("hi".len() as u32)],
            base_direction: ShapingDirection::Ltr,
            max_width: 200.0,
            line_height: 22.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 22.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        let glyphs_per_row: usize = para
            .lines
            .iter()
            .flat_map(|l| l.runs.iter())
            .map(|r| r.glyphs.len())
            .sum();
        assert!(glyphs_per_row > 0);
        let n_rows = 40usize;
        let rows: Vec<layout::TableRowBox> = (0..n_rows)
            .map(|i| layout::TableRowBox {
                origin: layout::Point {
                    x: 0.0,
                    y: i as f32 * 30.0,
                },
                size: layout::Size {
                    width: 200.0,
                    height: 30.0,
                },
                cells: vec![layout::TableCellBox {
                    origin: layout::Point { x: 0.0, y: 0.0 },
                    size: layout::Size {
                        width: 200.0,
                        height: 30.0,
                    },
                    grid_span: 1,
                    v_merge: engine::VMergeRole::None,
                    borders: engine::default_word_borders(),
                    shading: None,
                    content: vec![LayoutBlock::Paragraph(para.clone())],
                    padding_left: 0.0,
                    padding_top: 0.0,
                    padding_right: 0.0,
                    padding_bottom: 0.0,
                    ..Default::default()
                }]
                .into(),
                header: i == 0,
                cant_split: false,
                source_row: i as u32,
                exact_height: false,
                border_above: 0.0,
                border_below: 0.0,
                ..Default::default()
            })
            .collect();
        let table = TableBox {
            origin: layout::Point::default(),
            size: layout::Size {
                width: 200.0,
                height: n_rows as f32 * 30.0,
            },
            columns: vec![200.0],
            rows,
            outer_borders: engine::default_word_borders(),
            placement_dx: 0.0,
        };
        let geom = layout::PaginatePageGeometry {
            width: 595.0,
            height: 842.0,
            margins: Margins::uniform(72.0),
            header_offset: 36.0,
            footer_offset: 36.0,
            exact: Default::default(),
        };
        let mut pag = layout::Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Table(table), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2, "1200 pt of rows on a 698 pt body");
        let fo = test_font_objs(&["liberation"]);
        let mut painted_body_rows = 0usize;
        for (i, page) in pages.iter().enumerate() {
            let rows: Vec<&layout::TableRowBox> = page
                .blocks
                .iter()
                .filter_map(LayoutBlock::as_table)
                .flat_map(|t| t.rows.iter())
                .collect();
            assert!(rows[0].header, "page {i} opens with the header row");
            painted_body_rows += rows.iter().filter(|r| !r.header).count();
            let content = build_content(page, &fo, &stack);
            let text = String::from_utf8_lossy(&content);
            let tms = text.split_whitespace().filter(|t| *t == "Tm").count();
            assert_eq!(
                tms,
                rows.len() * glyphs_per_row,
                "page {i}: every row (header clone included) paints its glyphs"
            );
            assert!(
                text.split_whitespace().any(|t| t == "S"),
                "page {i}: cell borders stroke"
            );
        }
        assert_eq!(painted_body_rows, n_rows - 1);
    }

    /// Issue #155 — a row that does not fit the rest of the page breaks
    /// at a line boundary: both parts of the row paint their own lines
    /// (none lost, none doubled) on their own page.
    #[test]
    fn row_split_at_a_line_boundary_paints_both_parts() {
        let stack = liberation_stack();
        let para = layout_paragraph(ParagraphConfig {
            text: "hi",
            fonts: &stack,
            spans: &[plain_span("hi".len() as u32)],
            base_direction: ShapingDirection::Ltr,
            max_width: 200.0,
            line_height: 22.0,
            line_height_exact: false,
            alignment: Alignment::Start,
            indent_start_px: 0.0,
            indent_end_px: 0.0,
            first_line_indent_px: 0.0,
            hanging_indent_px: 0.0,
            marker_text: None,
            px_size_for_marker: 22.0,
            inline_objects: &[],
            tab_stops_px: &[],
            default_tab_px: layout::tabs::DEFAULT_TAB_GRID_PT,
            font_line: None,
            hyphenation: None,
            breaks: Default::default(),
        });
        let glyphs: usize = para
            .lines
            .iter()
            .flat_map(|l| l.runs.iter())
            .map(|r| r.glyphs.len())
            .sum();
        assert!(glyphs > 0);
        let line_h = para.size.height;
        let row = |i: u32, n_paras: usize, h: f32| {
            let content: Vec<LayoutBlock> = (0..n_paras)
                .map(|k| {
                    let mut p = para.clone();
                    p.origin.y = k as f32 * line_h;
                    LayoutBlock::Paragraph(p)
                })
                .collect();
            layout::TableRowBox {
                origin: layout::Point::default(),
                size: layout::Size {
                    width: 200.0,
                    height: h,
                },
                cells: vec![layout::TableCellBox {
                    origin: layout::Point::default(),
                    size: layout::Size {
                        width: 200.0,
                        height: h,
                    },
                    grid_span: 1,
                    v_merge: engine::VMergeRole::None,
                    borders: engine::default_word_borders(),
                    shading: None,
                    content,
                    padding_left: 0.0,
                    padding_top: 0.0,
                    padding_right: 0.0,
                    padding_bottom: 0.0,
                    ..Default::default()
                }]
                .into(),
                header: false,
                cant_split: false,
                source_row: i,
                exact_height: false,
                border_above: 0.0,
                border_below: 0.0,
                ..Default::default()
            }
        };
        /* 698 pt body: a 650 pt first row leaves 48 pt — two of the
        second row's five lines stay, three continue. */
        let mut rows = vec![row(0, 1, 650.0), row(1, 5, 5.0 * line_h)];
        rows[1].origin.y = 650.0;
        let table = TableBox {
            origin: layout::Point::default(),
            size: layout::Size {
                width: 200.0,
                height: 650.0 + 5.0 * line_h,
            },
            columns: vec![200.0],
            rows,
            outer_borders: engine::default_word_borders(),
            placement_dx: 0.0,
        };
        let geom = layout::PaginatePageGeometry {
            width: 595.0,
            height: 842.0,
            margins: Margins::uniform(72.0),
            header_offset: 36.0,
            footer_offset: 36.0,
            exact: Default::default(),
        };
        let mut pag = layout::Paginator::with_default_bands(geom, None, None);
        pag.push_block(LayoutBlock::Table(table), 0.0, 0.0);
        let (pages, notes) = pag.finish_with_notes();
        assert!(notes.is_empty(), "{notes:?}");
        assert_eq!(pages.len(), 2);
        let fo = test_font_objs(&["liberation"]);
        let per_page: Vec<usize> = pages
            .iter()
            .map(|page| {
                let content = build_content(page, &fo, &stack);
                let text = String::from_utf8_lossy(&content).into_owned();
                text.split_whitespace().filter(|t| *t == "Tm").count()
            })
            .collect();
        let lines_on = |p: &layout::PageBox| -> usize {
            p.blocks
                .iter()
                .filter_map(LayoutBlock::as_table)
                .flat_map(|t| t.rows.iter())
                .map(|r| r.cells[0].content.len())
                .sum()
        };
        assert_eq!(lines_on(&pages[0]), 3, "row 0 + two lines of row 1");
        assert_eq!(lines_on(&pages[1]), 3, "the other three lines");
        assert_eq!(per_page, vec![3 * glyphs, 3 * glyphs]);
    }
}
