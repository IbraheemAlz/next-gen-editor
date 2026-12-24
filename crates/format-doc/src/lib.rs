//! `format-doc` — a read-only importer for legacy Word 97-2003 binary
//! documents (`.doc`, the "Word Binary File Format", [MS-DOC] in the
//! Microsoft Open Specifications) into the engine's [`engine::DocumentTree`].
//!
//! There is no writer: a document opened from `.doc` saves as `.docx`
//! (through `format-docx`'s minimal-package writer, like any document the
//! engine built itself). The reader follows the public specification —
//! every structure cites its [MS-DOC] section — and parts of it are
//! modified from WordCraft (MIT OR Apache-2.0; each such file says so in
//! its header, and `THIRD-PARTY-NOTICES.md` at the repository root lists
//! them).
//!
//! # From the file to the tree
//!
//! A document with a password is decrypted first, stream by stream ([`crypt`]).
//!
//! The text of the whole document is one sequence of characters, cut into
//! pieces that lie anywhere in the file ([`piece`]); the main text comes
//! first, then the footnotes, the headers and footers, the comments, the
//! endnotes and the text boxes ([`fib::Parts`]). One walk ([`reader`]) reads
//! any story out of it:
//!
//! - characters and paragraphs with their own formatting ([`fkp`] finds it,
//!   [`props`] reads it) apart from what their styles give ([`stsh`],
//!   [`styles`], [`ffn`]): the engine's one cascade puts the two together, as
//!   for a `.docx`;
//! - lists as the engine's numbering definitions, which count them
//!   ([`lists`]);
//! - tables from the cell and row marks ([`table`], [`tap`], [`borders`]);
//! - fields and links ([`fields`]); the notes, the bookmarks and the text the
//!   comments are about, which the table stream attaches to places in the
//!   text ([`anchors`]);
//! - each section's page, columns, numbering and borders ([`sections`],
//!   [`sepx`]), its headers and footers ([`stories`]), and the document's
//!   settings ([`dop`]).
//!
//! What is not (yet) imported is COUNTED and reported
//! ([`DocImport::not_imported`], [`report`]), and so is a structure too
//! damaged to read. Honest UX: the engine turns the report into open
//! warnings, so a partial import never looks like a clean one.
//!
//! The input is attacker-shaped and the wasm worker aborts on a panic: the
//! container goes through `format-docx`'s bounded MS-CFB reader, every offset
//! is range-checked ([`le`], [`plc`]), nothing is allocated for what a size
//! in the file claims, and the whole import has one budget of characters,
//! paragraphs, runs and formatting work ([`budget`]). Hostile input yields a
//! typed [`DocError`] or a best-effort document, never a panic.

mod anchors;
mod art;
#[cfg(test)]
mod art_budget_tests;
#[cfg(test)]
mod art_tests;
mod borders;
#[cfg(test)]
mod bounds_tests;
mod budget;
#[cfg(test)]
mod chapter_page_tests;
mod cp1252;
mod crypt;
#[cfg(test)]
mod describe;
mod dop;
mod drawing;
#[cfg(test)]
mod drawing_tests;
mod error;
mod ffn;
mod fib;
mod fields;
mod fkp;
#[cfg(test)]
mod form_tests;
mod forms;
#[cfg(test)]
mod frame_tests;
mod frames;
mod le;
#[cfg(test)]
mod letter_tests;
mod lists;
#[cfg(test)]
mod locked_field_tests;
mod nfc;
mod officeart;
#[cfg(test)]
mod paragraph_tests;
mod piece;
mod plc;
mod props;
mod reader;
mod report;
#[cfg(test)]
mod revision_tests;
mod revisions;
mod sections;
mod sepx;
mod sprm;
mod stories;
#[cfg(test)]
mod story_tests;
mod stsh;
mod styles;
mod table;
#[cfg(test)]
mod table_look_tests;
mod table_place;
mod tap;
#[doc(hidden)]
pub mod test_builder;
#[cfg(test)]
mod tests;

pub use budget::{MAX_PARAGRAPHS, MAX_TEXT_CHARS};
pub use error::DocError;
pub use report::{LegacyContent, NotImported};

use engine::{DocumentTree, SectionProps};
use format_docx::opc::cfb::{CfbError, CompoundFile};

use crate::anchors::Anchors;
use crate::budget::Budget;
use crate::fib::pair;
use crate::fkp::{BinKind, Bins};
use crate::reader::{Part, Source, Walk};
use crate::report::Report;
use crate::revisions::Authors;
use crate::stories::Bands;

/// A successful import.
#[derive(Debug, Clone)]
pub struct DocImport {
    /// The document, as the `.docx` reader would have built it (interior
    /// sections on their closing paragraphs, the last one as
    /// `body_section`). No source package: a save writes a fresh `.docx`.
    pub document: DocumentTree,
    /// `false` when the file has no section table: the page setup is then
    /// the host's default, not something the file said.
    pub has_page_setup: bool,
    /// What the importer left out, in [`LegacyContent`] order.
    pub not_imported: Vec<NotImported>,
    /// The document had a password to open, the one it was read with (issue
    /// #582).
    pub had_password: bool,
}

/// `true` when `bytes` are an OLE compound file that is NOT an
/// MS-OFFCRYPTO encrypted OOXML package — the files [`read_doc`] is for
/// (a `.doc`, or another legacy binary format it will refuse by name).
pub fn is_legacy_compound_file(bytes: &[u8]) -> bool {
    matches!(
        format_docx::sniff_compound_file(bytes),
        Some(format_docx::CompoundFileKind::Other)
    )
}

fn container(stream: Option<&'static str>, e: CfbError) -> DocError {
    DocError::Container {
        stream,
        detail: e.0,
    }
}

/// Read the top-level stream `name`: `Ok(None)` when it is absent.
fn stream(cf: &CompoundFile<'_>, name: &'static str) -> Result<Option<Vec<u8>>, DocError> {
    match cf.stream(name) {
        None => Ok(None),
        Some(Ok(bytes)) => Ok(Some(bytes)),
        Some(Err(e)) => Err(container(Some(name), e)),
    }
}

/// The streams of a document.
struct Streams {
    word: Vec<u8>,
    table: Vec<u8>,
    /// Which one `table` is, for an error's text.
    table_name: &'static str,
    /// Empty when the file has none.
    data: Vec<u8>,
}

/// Import a Word 97-2003 binary document.
pub fn read_doc(bytes: &[u8]) -> Result<DocImport, DocError> {
    read_doc_with_password(bytes, None)
}

/// Issue #582 — [`read_doc`] that also opens a document with a password. One is
/// [`DocError::Encrypted`] without it and [`DocError::WrongPassword`] with
/// another; a document that has none does not look at `password`.
pub fn read_doc_with_password(bytes: &[u8], password: Option<&str>) -> Result<DocImport, DocError> {
    let cf = CompoundFile::parse(bytes).map_err(|e| container(None, e))?;
    let word = stream(&cf, "WordDocument")?.ok_or(DocError::NotWordDocument)?;
    let base = fib::Base::parse(&word)?;
    let password = match (base.encrypted, password) {
        (false, _) => None,
        (true, None) => return Err(DocError::Encrypted),
        (true, password) => password,
    };

    /* The FIB names the table stream; a writer that set the wrong bit is
    tolerated by falling back to the other one. */
    let (named, other) = if base.which_tbl_stm {
        ("1Table", "0Table")
    } else {
        ("0Table", "1Table")
    };
    let (table_name, table) = match stream(&cf, named)? {
        Some(t) => (named, t),
        None => match stream(&cf, other)? {
            Some(t) => (other, t),
            None => {
                return Err(error::malformed(
                    "WordDocument: FIB",
                    "the document has neither a 0Table nor a 1Table stream",
                ));
            }
        },
    };
    /* The Data stream holds the pictures, and the properties a PAPX keeps
    out of its page (sprmPHugePapx). */
    let data = stream(&cf, "Data")?.unwrap_or_default();
    let mut streams = Streams {
        word,
        table,
        table_name,
        data,
    };
    if let Some(password) = password {
        crypt::decrypt(&base, password, &mut streams).map_err(|e| e.in_table_stream(table_name))?;
    }
    let fib = fib::Fib::parse(&streams.word)?;
    let mut import = read_streams(&fib, &streams)?;
    import.had_password = password.is_some();
    Ok(import)
}

fn read_streams(fib: &fib::Fib, streams: &Streams) -> Result<DocImport, DocError> {
    let (word, table, data) = (&streams.word[..], &streams.table[..], &streams.data[..]);
    let named = |e: DocError| e.in_table_stream(streams.table_name);
    let mut budget = Budget::new(word.len(), table.len(), data.len());
    let mut report = Report::default();

    let pieces = piece::PieceTable::parse(table, fib.pair(pair::CLX)).map_err(named)?;
    let bins = |kind, part, i| Bins::parse(kind, part, table, fib.pair(i)).map_err(named);
    let chpx = bins(BinKind::Chpx, "Table: PlcfBteChpx", pair::PLCF_BTE_CHPX)?;
    let papx = bins(BinKind::Papx, "Table: PlcfBtePapx", pair::PLCF_BTE_PAPX)?;
    /* The changes stand without the names of who made them. */
    let authors = Authors::read(table, fib.pair(pair::STTBF_RMARK));
    report.add(LegacyContent::TrackedChanges, u32::from(authors.is_err()));
    let authors = authors.unwrap_or_default();
    let sed = fib.pair(pair::PLCF_SED);
    let mut sections = sections::parse(word, table, sed, &authors, &mut budget).map_err(named)?;
    let has_page_setup = !sections.is_empty();
    let sect_ends: Vec<u32> = sections.iter().map(|s| s.end_cp).collect();
    /* The font table and the style sheet (issue #575). Neither refuses
    the document: what a damaged one still holds is used, and the damage
    is reported. */
    let (fonts, fonts_damaged) = ffn::FontTable::parse(table, fib.pair(pair::STTBF_FFN));
    let (stsh, stsh_damaged) = stsh::Stsh::parse(table, fib.pair(pair::STSHF));
    report.add(
        LegacyContent::Styles,
        u32::from(stsh_damaged || fonts_damaged),
    );
    let (lists, lists_damaged) = lists::read(table, fib, &fonts);
    report.add(LegacyContent::Lists, u32::from(lists_damaged));
    let styles = styles::StyleSheet::new(stsh.as_ref(), fonts, &lists, &mut budget)?;
    let anchors = Anchors::read(table, fib, &mut report);
    let art = art::Art::read(word, table, data, fib, &mut budget, &mut report)?;
    let dop = {
        let (fc, lcb) = fib.pair(pair::DOP);
        le::slice(table, fc, lcb).unwrap_or_default()
    };
    let mut settings = dop::settings(dop);
    /* Issue #1328 — a password nobody knows here goes on ending the
    protection: Word hashes the same number for a `.docx`. */
    if let Some(key) = dop::protection_key(dop)
        && let Some(open) = settings.protection.take()
    {
        let sealed = format_docx::with_old_password(open.clone(), key);
        report.add(LegacyContent::Protection, u32::from(sealed.is_err()));
        settings.protection = Some(sealed.unwrap_or(open));
    }

    let source = Source {
        word,
        data,
        pieces: &pieces,
        chpx: &chpx,
        papx: &papx,
        sect_ends: &sect_ends,
        styles: &styles,
        lists: &lists,
        anchors: &anchors,
        authors: &authors,
        art: &art,
    };
    let mut walk = Walk::new(source, budget, report);
    let mut paragraphs = walk.story(fib.parts.main.clone(), Part::Main)?;

    /* The headers and footers (issue #578), which the sections name. A
    document without a section table is one section of its own. */
    let mut no_section = SectionProps::default();
    let bands = if has_page_setup {
        let props = sections.iter_mut().map(|s| &mut s.props);
        Bands::read(&mut walk, table, fib, props)?
    } else {
        Bands::read(&mut walk, table, fib, std::iter::once(&mut no_section))?
    };

    /* Sections (the [MS-DOC] 2.4 algorithm "Determining Section
    Boundaries"): section i ends with the character before its `aCp[i +
    1]`. Every section but the last
    rides the paragraph its section mark closes (`Paragraph::section_end`,
    the engine's marker model); the last one is the body section. */
    let body_section = sections.pop().map_or(no_section, |s| s.props);
    let last_end = paragraphs.last().map(|p| p.end_cp);
    for s in sections {
        if Some(s.end_cp) == last_end {
            continue;
        }
        if let Ok(i) = paragraphs.binary_search_by_key(&s.end_cp, |p| p.end_cp) {
            paragraphs[i].paragraph.section_end = Some(Box::new(s.props));
        }
    }
    /* Tables (2.4.3): the cell and row marks group the paragraphs. A
    document always ends with a paragraph mark after its last table; one
    whose text ends inside a table gets an empty paragraph after it. */
    let mut blocks = walk.blocks(paragraphs);
    let comment_ranges = stories::take_comment_ranges(&mut blocks);

    let mut document = DocumentTree::from_blocks(blocks);
    document.body_section = body_section;
    document.comment_ranges = comment_ranges.into();
    document.settings = settings;
    (document.footnote_props, document.endnote_props) = dop::notes(dop, fib.version);
    bands.install(&mut document);
    stories::notes_and_comments(&mut walk, &mut document)?;
    document.media = std::mem::take(&mut walk.media).into();
    let not_imported = walk.finish();
    *document.numbering_mut() = lists;

    /* The style table and the document defaults, exactly where the
    `.docx` reader puts its `styles.xml` (set after the tree is built: the
    constructors start with an empty table). */
    document.styles = styles.paragraph_styles.into();
    document.char_styles = styles.character_styles.into();
    document.style_defaults = styles.para_defaults;
    document.style_run_defaults = styles.run_defaults;
    /* What no style says is Word's 10 pt Times New Roman, as for a `.docx`
    (issue #932). */
    engine::word_defaults::complete_run_defaults(&mut document.style_run_defaults);
    document.refold_derived_char_styles();
    if document.numbering.has_words() {
        document.restamp_lists();
    }

    Ok(DocImport {
        document,
        has_page_setup,
        not_imported,
        had_password: false,
    })
}
