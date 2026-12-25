//! `DocxError` — shared error type for every reader / writer / OPC parser.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum DocxError {
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("XML error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("XML attribute error: {0}")]
    XmlAttr(#[from] quick_xml::events::attributes::AttrError),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("required entry missing: {0}")]
    MissingEntry(String),
    #[error("UTF-8 error: {0}")]
    Utf8(#[from] std::str::Utf8Error),
    /// Issue #110 — `check_document_xml_well_formed` found a part that
    /// quick-xml accepted event-by-event but that is not a single
    /// well-formed document (unclosed elements at EOF, no root element).
    #[error("malformed XML: {0}")]
    MalformedXml(String),
    /// Issue #348 — the package exceeded one of the reader's
    /// [`crate::PackageLimits`] (a part or the whole package inflating past
    /// its byte budget, too many entries, an XML part nested too deep or
    /// holding too many elements). The open is refused before anything is
    /// allocated from the attacker-controlled sizes.
    #[error("package too large: {limit} exceeds the reader's limit of {max}{}", part.as_deref().map(|p| format!(" (in `{p}`)")).unwrap_or_default())]
    PackageTooLarge {
        limit: crate::opc::limits::PackageLimit,
        max: u64,
        part: Option<String>,
    },
    /// Issue #353 — a relationship target (or archive path) resolves
    /// outside the package (`../../x`) or carries a NUL: refused instead
    /// of being clamped into some other part's name.
    #[error("unsafe part name: {0}")]
    UnsafePartName(String),
    /// Issue #345 — the bytes are an OLE compound file carrying an
    /// MS-OFFCRYPTO / ECMA-376 Part 2 encrypted package (`EncryptionInfo` +
    /// `EncryptedPackage` streams): the document is password protected.
    /// Refused before the ZIP reader sees it (it used to fail as "invalid
    /// Zip archive").
    #[error("the document is encrypted (password protected)")]
    Encrypted,
    /// Issue #345 — the bytes are an OLE compound file that is NOT an
    /// encrypted OOXML package: a legacy binary Office document (Word
    /// 97–2003 `.doc`, …) or a damaged container.
    #[error(
        "not a .docx package: the file is an OLE compound file (a Word 97-2003 .doc or another \
         legacy binary format)"
    )]
    CompoundFile,
    /// Issue #345 — the password does not open the encrypted package (its
    /// verifier hash did not match).
    #[error("the password is incorrect")]
    WrongPassword,
    /// Issue #345 — the encrypted package uses a scheme the reader does not
    /// decrypt (RC4 / CryptoAPI, extensible or certificate encryption, a
    /// non-AES cipher, a non-SHA hash) or its descriptor is malformed.
    #[error("the document is encrypted with an unsupported scheme: {0}")]
    UnsupportedEncryption(String),
    /// Issue #445 — the password is right, but the encrypted package is not
    /// the one its own HMAC was made of ([MS-OFFCRYPTO] `dataIntegrity`).
    #[error(
        "the encrypted content does not match its checksum: the file was damaged or changed \
         after it was saved"
    )]
    IntegrityFailed,
    /// Issue #445 — the platform gave no random numbers, so no key can be
    /// made and nothing was encrypted.
    #[error("the document could not be encrypted: no random numbers are available")]
    NoRandomNumbers,
}

/// Issue #564 — what a walk that keeps a subtree it cannot type as OPAQUE
/// bytes (a table whose walk failed rides its source bytes whole) does with
/// the failure: a structural refusal ([`DocxError::MalformedXml`] — a block
/// where no block may stand, `parts::document::misplaced_block`) goes UP, so
/// the part is refused like the same defect in the body walk; every other
/// error stays what it was, `Ok(None)` (the caller keeps the subtree opaque).
pub(crate) fn opaque_unless_refused<T>(
    walked: Result<T, DocxError>,
) -> Result<Option<T>, DocxError> {
    match walked {
        Ok(v) => Ok(Some(v)),
        Err(e @ DocxError::MalformedXml(_)) => Err(e),
        Err(_) => Ok(None),
    }
}

/// Non-fatal reader diagnostics. The document opened, but some subtree was
/// degraded on the way into the typed model; its bytes still ride the
/// passthrough so a resave loses nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocxWarning {
    /// Issue #111 — a `<w:tbl>` nested `limit` or more levels deep was kept
    /// as an opaque passthrough block (`source_xml` preserved, `rows`
    /// empty) instead of recursing further. Apache POI's
    /// `deep-table-cell.docx` nests 5000 tables; unbounded recursion
    /// overflowed the stack.
    TableNestingTooDeep { limit: u32 },
    /// Issue #349 — a measure attribute (`attr`, e.g. `w:pgSz/@w:w`) held
    /// an unusable `value` (not a number, `NaN`, infinite, a unit its type
    /// does not allow, negative where only non-negative values are legal):
    /// it was ignored and the default applies. The source bytes are kept.
    InvalidMeasure { attr: String, value: String },
    /// Issue #349 — a measure attribute held a finite `value` outside its
    /// spec range; the model uses it clamped to `twips`. The source bytes
    /// are kept. A LIST or COUNT past its bound reports here too, `twips`
    /// carrying the count that is kept: `attr` `w:tabs` (#503), `w:cols` and
    /// `w:cols/@w:num` (#729).
    MeasureClamped {
        attr: String,
        value: String,
        twips: i64,
    },
    /// Issue #407 — a DrawingML / VML EMU coordinate (`wp:extent/@cx`,
    /// `wp:posOffset`, a VML `style` length) held a finite `value` outside
    /// its range (±22 in); the model uses it clamped to `emu`. The source
    /// bytes are kept.
    EmuClamped {
        attr: String,
        value: String,
        emu: i64,
    },
    /// Issue #191 — a picture's crop edge (`a:srcRect/@l`, VML
    /// `v:imagedata/@cropleft`) held a finite `value` outside its range
    /// (`engine::MIN_CROP..=MAX_CROP`); the model uses it clamped to
    /// `thousandths` of a percent. The source bytes are kept.
    CropClamped {
        attr: String,
        value: String,
        thousandths: i32,
    },
    /// Issue #350 — complex fields still open in their instruction part
    /// when their paragraph ended (`count` of them): closed there, so their
    /// hidden instruction never swallows the following paragraphs. Or open in
    /// their result when the text ended (issue #408): the result is text.
    UnclosedField { count: u32 },
    /// Issue #350 — a `separate` / `end` field character with no open
    /// field (`kind` is the `w:fldCharType`): ignored.
    StrayFieldChar { kind: String },
    /// Issue #350 — complex fields nested deeper than `limit`: the extra
    /// levels are not modeled (their text stays hidden code).
    FieldNestingTooDeep { limit: u32 },
    /// Issue #325 — a WordprocessingML part binds WordprocessingML under a
    /// prefix (or as the default namespace) the literal-qname reader does
    /// not match. `part` is the archive entry (issue #394: the main part
    /// and every sibling the reader walks — headers, footers, footnotes,
    /// endnotes, comments, styles, numbering, settings). `normalized` =
    /// the part was re-prefixed into the canonical spelling and read; it
    /// is then **regenerate-only** (its source bytes are not reused: a
    /// zero-edit save re-emits the normalised bytes, and every passthrough
    /// / in-place patch of the part starts from them). `false` =
    /// normalisation itself failed and the part read as-is (likely empty).
    NonCanonicalNamespaces {
        part: String,
        detail: String,
        normalized: bool,
    },
    /// Issue #325 — the main part's root is not a WordprocessingML element
    /// in either namespace family; it reads as an empty document.
    NotWordprocessingMl,
    /// Issue #353 — `_rels/.rels` names an `officeDocument` part the
    /// archive does not contain; the fixed `word/document.xml` was used.
    MainPartFallback { target: String },
    /// Issue #353 — a relationship target of a sibling part escapes the
    /// package; it was ignored (the fixed sibling name applies).
    UnsafeRelationshipTarget { target: String },
    /// Issues #439 / #434 — the WordprocessingML part `part` (the main part
    /// or a sibling the reader walks) is not well-formed XML; `detail`
    /// names the defects. `repaired` = the defects were fixed up front
    /// (`opc::well_formed`) and the repaired bytes were read: the part is
    /// then **regenerate-only** like a #325 normalised part — its source
    /// bytes are never reused, a zero-edit save re-emits the repaired,
    /// well-formed part. `false` = no faithful repair exists; the part was
    /// read as it is (the main part's typed parse refuses what it cannot
    /// walk).
    MalformedPart {
        part: String,
        detail: String,
        repaired: bool,
    },
    /// Issue #1197 — the file is digitally signed. The signature is kept
    /// until something in the file changes, and never checked.
    DigitallySigned,
    /// Issue #1193 — the file holds a macro project. It is kept and never
    /// run.
    MacrosNotRun,
    /// Issue #496 — the file was damaged and opened as far as it can be read
    /// (`read_docx_repaired`): `parts` of the kind `what` are lost or not what
    /// they were. One warning per kind.
    Damaged {
        what: DamagedPart,
        parts: Vec<String>,
    },
}

/// Issue #496 — what a damaged part of a package was, for the person who reads
/// the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamagedPart {
    /// The text of the document.
    Text,
    /// A header, a footer or notes.
    Story,
    Picture,
    /// Styles, lists, settings, the theme.
    Look,
    Other,
}

impl DocxWarning {
    /// Issue #406 — the archive entry this warning concerns, when the
    /// reader knows it (`None` for diagnostics raised deep inside a part
    /// walk — measures, fields, table nesting).
    pub fn part(&self) -> Option<&str> {
        match self {
            DocxWarning::NonCanonicalNamespaces { part, .. }
            | DocxWarning::MalformedPart { part, .. } => Some(part),
            DocxWarning::MainPartFallback { .. } => Some("_rels/.rels"),
            DocxWarning::TableNestingTooDeep { .. }
            | DocxWarning::InvalidMeasure { .. }
            | DocxWarning::MeasureClamped { .. }
            | DocxWarning::EmuClamped { .. }
            | DocxWarning::CropClamped { .. }
            | DocxWarning::UnclosedField { .. }
            | DocxWarning::StrayFieldChar { .. }
            | DocxWarning::FieldNestingTooDeep { .. }
            | DocxWarning::NotWordprocessingMl
            | DocxWarning::Damaged { .. }
            | DocxWarning::DigitallySigned
            | DocxWarning::MacrosNotRun
            | DocxWarning::UnsafeRelationshipTarget { .. } => None,
        }
    }

    /// Issue #406 — the specifics of this warning in one line, for the
    /// shell's details list (the attribute and its raw value, the limit
    /// that was hit, the relationship target). Never document text.
    pub fn detail(&self) -> String {
        match self {
            DocxWarning::TableNestingTooDeep { limit } => {
                format!("tables nested {limit} or more levels deep kept as-is")
            }
            DocxWarning::InvalidMeasure { attr, value } => format!("{attr} = \"{value}\""),
            /* Issue #503 (residue): a tab-stop LIST longer than Word's 64
            keeps its first 64 - `twips` carries the kept count. */
            DocxWarning::MeasureClamped { attr, value, twips }
                if matches!(attr.as_str(), "w:tabs" | "w:cols") =>
            {
                format!("{attr} holds {value}; the first {twips} are kept")
            }
            /* Issue #729 — a column COUNT, not a length. */
            DocxWarning::MeasureClamped { attr, value, twips } if attr == "w:cols/@w:num" => {
                format!("{attr} = \"{value}\" → {twips} columns")
            }
            DocxWarning::MeasureClamped { attr, value, twips } => {
                format!("{attr} = \"{value}\" → {twips} twips")
            }
            DocxWarning::EmuClamped { attr, value, emu } => {
                format!("{attr} = \"{value}\" → {emu} EMU")
            }
            DocxWarning::CropClamped {
                attr,
                value,
                thousandths,
            } => format!(
                "{attr} = \"{value}\" → {} %",
                f64::from(*thousandths) / 1000.0
            ),
            DocxWarning::UnclosedField { count } => {
                format!("{count} field(s) closed at the end of their paragraph")
            }
            DocxWarning::StrayFieldChar { kind } => format!("fldCharType=\"{kind}\""),
            DocxWarning::FieldNestingTooDeep { limit } => {
                format!("fields nested deeper than {limit} levels")
            }
            DocxWarning::NonCanonicalNamespaces {
                detail, normalized, ..
            } => {
                if *normalized {
                    detail.clone()
                } else {
                    format!("{detail} (normalisation failed; read as-is)")
                }
            }
            DocxWarning::NotWordprocessingMl => {
                "the main part's root is not a WordprocessingML element".to_string()
            }
            /* The kind says it all. */
            DocxWarning::DigitallySigned | DocxWarning::MacrosNotRun => String::new(),
            DocxWarning::MainPartFallback { target }
            | DocxWarning::UnsafeRelationshipTarget { target } => target.clone(),
            DocxWarning::MalformedPart {
                detail, repaired, ..
            } => {
                if *repaired {
                    format!("{detail} (repaired; rewritten on save)")
                } else {
                    format!("{detail} (beyond repair; read as-is)")
                }
            }
            DocxWarning::Damaged { parts, .. } => {
                let named = parts.len().min(MAX_NAMED_PARTS);
                let more = if parts.len() > named { ", …" } else { "" };
                format!("{}{more}", parts[..named].join(", "))
            }
        }
    }
}

/// Most parts one [`DocxWarning::Damaged`] names.
const MAX_NAMED_PARTS: usize = 8;

/// Most reader warnings one read collects; later ones are dropped (a
/// hostile part can repeat the same bad value a million times).
const MAX_READ_WARNINGS: usize = 1000;

thread_local! {
    /// Issues #349 / #350 — the warnings sink of the read in progress
    /// ([`collect_read_warnings`]); `None` outside a read, where [`warn`]
    /// is a no-op (the writer re-parses source bytes for its verified
    /// passthroughs and must not report anything).
    static READ_WARNINGS: std::cell::RefCell<Option<Vec<DocxWarning>>> =
        const { std::cell::RefCell::new(None) };
}

/// Report a non-fatal reader diagnostic to the read in progress. Deep
/// helpers (`schema::measure`, the field machinery) have no warnings
/// vector in hand; this is their channel.
pub(crate) fn warn(w: DocxWarning) {
    READ_WARNINGS.with(|c| {
        if let Some(v) = c.borrow_mut().as_mut()
            && v.len() < MAX_READ_WARNINGS
        {
            v.push(w);
        }
    });
}

/// Run `f` with a fresh warnings sink; whatever [`warn`] collected is
/// appended to `out` afterwards (nested scopes each flush into their own
/// `out`). The previous sink is restored even if `f` panics.
pub(crate) fn collect_read_warnings<T>(
    out: &mut Vec<DocxWarning>,
    f: impl FnOnce(&mut Vec<DocxWarning>) -> T,
) -> T {
    struct Restore(Option<Option<Vec<DocxWarning>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            if let Some(prev) = self.0.take() {
                READ_WARNINGS.with(|c| *c.borrow_mut() = prev);
            }
        }
    }
    let prev = READ_WARNINGS.with(|c| c.borrow_mut().replace(Vec::new()));
    let mut guard = Restore(Some(prev));
    let r = f(out);
    let prev = guard.0.take().unwrap_or_default();
    let collected = READ_WARNINGS.with(|c| std::mem::replace(&mut *c.borrow_mut(), prev));
    out.extend(collected.unwrap_or_default());
    r
}

/// Issues #244 / #245 — non-fatal writer diagnostics: a best-effort
/// decision [`crate::writer::write_docx_with_notes`] took to keep
/// unmodeled content instead of dropping it. The file was written and is
/// well-formed; the content may sit at an approximate position.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WriteNote {
    /// A regenerated paragraph's source markup was stale (an edit path
    /// that does not remap its offsets): its must-survive markup — legacy
    /// form fields, content-control boundaries — was written at offsets
    /// clamped to the current text.
    StaleMarkupClamped { markers: u32 },
    /// Issue #245 — the run-level content control `id` (the source byte
    /// offset of its `<w:sdt>`) would have crossed a regenerated wrapper
    /// (hyperlink, revision, field) or another control after an edit; its
    /// range was widened to enclose it so the part stays well-formed.
    InlineWrapperWidened { id: u32 },
    /// Issue #467 — `count` characters XML 1.0 cannot carry (a C0 control
    /// other than TAB / LF / CR, `U+FFFE`, `U+FFFF`) reached the writer
    /// and were written as U+FFFD instead of raw, which would have made the
    /// part malformed. The input boundary (`engine::text_input`) keeps
    /// them out of the model, so a note here means a text entry point
    /// bypassed it (an old snapshot, an unclassified command).
    ForbiddenCharactersReplaced { count: u32 },
    /// Issue #1193 - the file asked for may not hold macros, so the macro
    /// project of the source is not in it.
    MacrosLeftOut,
    /// Issue #1190 - `count` content controls that were edited lost their
    /// data binding: the value behind it could not follow, and Word would
    /// have put the old one back.
    BindingsRemoved { count: u32 },
    /// Issue #1197 - the source was digitally signed and something in it
    /// changed, so the file has no signature.
    SignatureRemoved,
}
