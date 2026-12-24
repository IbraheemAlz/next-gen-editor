//! What one import may cost. Every size and count in a `.doc` is
//! attacker-chosen, and its structures can name the same bytes again and
//! again (a million pieces one `Prc`, every header story the whole
//! document), so an import spends from fixed allowances and ends in a typed
//! error when one is used up. No document Word wrote comes near them.

use crate::error::DocError;

/// Most characters materialised from one document, whatever its stream
/// claims: well above any real document (Word's own text limit for a .doc
/// is far lower in practice), small enough for the worker's memory budget.
pub const MAX_TEXT_CHARS: u64 = 32 << 20;
/// Most paragraphs one import creates (each one costs a model paragraph;
/// a 500-page document has about ten thousand).
pub const MAX_PARAGRAPHS: usize = 200_000;
/// Most differently formatted runs of text, all stories together. The
/// model keeps a run's whole formatting, several hundred bytes of it.
const MAX_RUNS: u64 = 1_000_000;

/// The bytes of all pictures together.
const MAX_PICTURE_BYTES: u64 = 128 << 20;

/// What finding a property list costs beside its bytes.
const LOOKUP: u64 = 32;
/// The bytes of property lists decoded per byte of the streams that hold
/// them: neighbouring runs of one page may share a list, and every
/// paragraph of a table its properties, so more than one is normal.
const WORK_PER_BYTE: u64 = 64;
const WORK_AT_LEAST: u64 = 16 << 20;
const WORK_AT_MOST: u64 = 1 << 30;

/// So much of one thing, counted down.
#[derive(Debug)]
struct Allowance {
    left: u64,
    max: u64,
    what: &'static str,
}

impl Allowance {
    fn new(max: u64, what: &'static str) -> Allowance {
        Allowance {
            left: max,
            max,
            what,
        }
    }

    fn spend(&mut self, n: u64) -> Result<(), DocError> {
        self.left = self.left.checked_sub(n).ok_or(DocError::TooLarge {
            what: self.what,
            max: self.max,
        })?;
        Ok(())
    }
}

/// The allowances of one import.
#[derive(Debug)]
pub(crate) struct Budget {
    chars: Allowance,
    paragraphs: Allowance,
    runs: Allowance,
    work: Allowance,
    pictures: Allowance,
}

impl Budget {
    /// For a document whose streams are this many bytes long.
    pub(crate) fn new(word: usize, table: usize, data: usize) -> Budget {
        let bytes = [word, table, data].iter().map(|&n| n as u64).sum::<u64>();
        let work = bytes
            .saturating_mul(WORK_PER_BYTE)
            .saturating_add(WORK_AT_LEAST)
            .min(WORK_AT_MOST);
        Budget {
            /* A character takes a byte of the stream at least, so the text
            of every story together is no longer than the stream. */
            chars: Allowance::new(
                (word as u64).min(MAX_TEXT_CHARS),
                "the document text (characters, bounded by the WordDocument stream)",
            ),
            paragraphs: Allowance::new(MAX_PARAGRAPHS as u64, "the number of paragraphs"),
            runs: Allowance::new(MAX_RUNS, "the number of differently formatted runs of text"),
            work: Allowance::new(work, "the formatting to read (bytes of property modifiers)"),
            pictures: Allowance::new(MAX_PICTURE_BYTES, "the pictures and drawings (bytes)"),
        }
    }

    pub(crate) fn character(&mut self) -> Result<(), DocError> {
        self.chars.spend(1)
    }

    pub(crate) fn paragraph(&mut self) -> Result<(), DocError> {
        self.paragraphs.spend(1)
    }

    pub(crate) fn run(&mut self) -> Result<(), DocError> {
        self.runs.spend(1)
    }

    /// An object in the text, or a shape of a drawing, is kept with what it is
    /// and where it stands: as much as a run.
    pub(crate) fn object(&mut self) -> Result<(), DocError> {
        self.runs.spend(1)
    }

    /// A tracked change is kept with its author's name and the formatting it
    /// changed: as much as a run, and more under a long name.
    pub(crate) fn change(&mut self, author: &str) -> Result<(), DocError> {
        self.runs.spend(1 + author.len() as u64 / 256)
    }

    pub(crate) fn picture(&mut self, bytes: usize) -> Result<(), DocError> {
        self.pictures.spend(bytes as u64)
    }

    /// `bytes` of a shape (its outline, its names) are taken over into the
    /// document. Two halves of a point become two whole numbers of the model,
    /// and a quotation mark in a name six characters.
    pub(crate) fn copied(&mut self, bytes: usize) -> Result<(), DocError> {
        self.pictures.spend(4 * bytes as u64)
    }

    /// The property list `grpprl` was looked up and is read once.
    pub(crate) fn decode(&mut self, grpprl: &[u8]) -> Result<(), DocError> {
        self.work.spend(LOOKUP + grpprl.len() as u64)
    }
}
