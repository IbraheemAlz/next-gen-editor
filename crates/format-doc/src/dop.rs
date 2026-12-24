//! The document properties ([MS-DOC] 2.7.1 `Dop`): the settings that hold for
//! the whole document. Each version of Word wrote a longer structure with the
//! older one at its front, so what an old file does not have reads as absent.

use engine::{
    DocumentProtection, DocumentSettings, MAX_POINT_FIELD_TWIPS, NotePosition, NoteProps,
    PageNumFormat, ProtectionEdit,
};

use crate::le::{u16_at, u32_at};
use crate::sepx::{note_format, note_restart, note_start};

/// Byte offsets (2.7.2 `DopBase`, 84 bytes; `Copts` (2.7.13) in 2.7.5
/// `Dop2000`, after its `Dop97` of 500 bytes and 8 bytes of its own).
const OFF_FLAGS: usize = 0;
const OFF_MORE_FLAGS: usize = 4;
const OFF_COPTS60: usize = 8;
const OFF_DXA_TAB: usize = 10;
const OFF_DXA_HOT_Z: usize = 14;
const OFF_CONSEC_HYP_LIM: usize = 16;
const OFF_ENDNOTES: usize = 52;
const OFF_ENDNOTE_PLACE: usize = 54;
const OFF_PROTECTION_KEY: usize = 78;
const OFF_ZOOM: usize = 82;
const OFF_NFC_FOOTNOTES: usize = 492;
const OFF_NFC_ENDNOTES: usize = 494;
const OFF_COPTS: usize = 508;
/// Behind the 594 bytes of 2.7.6 `Dop2002`: what 2.7.7 `Dop2003` adds.
const OFF_FLAGS_2003: usize = 594;

/// The last version whose notes are numbered as the `Dop` says. In every
/// later one the sections say it (2.6.4 `sprmSRncFtn` and its like).
const LAST_WITH_NOTES: u16 = 0x00D9;

/// What a `.doc` is laid out by ([MS-DOCX] 2.3.5 `compatibilityMode`: 11 is
/// "features specified in \[MS-DOC\]").
const COMPATIBILITY_MODE: u32 = 11;

/// What may still be changed in a protected document (issue #1083): the fields
/// of its forms (`fProtEnabled`), anything if it is tracked (`fLockRev`), its
/// comments (`fLockAtn`). Word 2003 took the last one for "nothing" as well
/// (`fTreatLockAtnAsReadOnly`), and for a hint to older versions of itself
/// that means nothing (`fFakeLockAtn`).
fn protection(dop: &[u8]) -> Option<DocumentProtection> {
    let more = u32_at(dop, OFF_MORE_FLAGS)?;
    let later = u16_at(dop, OFF_FLAGS_2003).unwrap_or(0);
    let edit = if more >> 25 & 1 != 0 {
        ProtectionEdit::Forms
    } else if more >> 30 & 1 != 0 {
        ProtectionEdit::TrackedChanges
    } else if more >> 20 & 1 == 0 || later >> 6 & 1 != 0 {
        return None;
    } else if later & 1 != 0 {
        ProtectionEdit::ReadOnly
    } else {
        ProtectionEdit::Comments
    };
    Some(DocumentProtection {
        edit: Some(edit),
        enforcement: true,
        ..DocumentProtection::default()
    })
}

/// `true` when a password takes the document's protection away. All the file
/// has of it is a number of 32 bits, which is not carried over (issue #1328).
pub(crate) fn protected_by_password(dop: &[u8]) -> bool {
    protection(dop).is_some() && u32_at(dop, OFF_PROTECTION_KEY).is_some_and(|key| key != 0)
}

/// The document's settings; `dop` is empty in a file that has none.
pub(crate) fn settings(dop: &[u8]) -> DocumentSettings {
    let flag = |word: Option<u32>, bit: u32| word.is_some_and(|w| w >> bit & 1 != 0);
    let flags = u32_at(dop, OFF_FLAGS);
    let more = u32_at(dop, OFF_MORE_FLAGS);
    let copts60 = u16_at(dop, OFF_COPTS60).map(u32::from);
    let zoom = u16_at(dop, OFF_ZOOM).map(u32::from);
    /* The options newer than Word 97, behind the `Copts80` they repeat. */
    let copts = u32_at(dop, OFF_COPTS + 4);
    let some = |at: usize| u16_at(dop, at).filter(|&v| v > 0).map(u32::from);
    DocumentSettings {
        even_and_odd_headers: flag(flags, 0),
        do_not_hyphenate_caps: more.is_some() && !flag(more, 11),
        auto_hyphenation: flag(more, 12),
        track_revisions: flag(more, 15),
        mirror_margins: flag(more, 21),
        /* The flag says the opposite of the setting. */
        do_not_expand_shift_return: copts60.is_some() && !flag(copts60, 13),
        default_tab_stop: some(OFF_DXA_TAB).map(|v| v.min(MAX_POINT_FIELD_TWIPS as u32)),
        hyphenation_zone: some(OFF_DXA_HOT_Z),
        consecutive_hyphen_limit: some(OFF_CONSEC_HYP_LIM),
        gutter_at_top: flag(zoom, 15),
        no_html_auto_spacing: flag(copts, 2),
        compatibility_mode: Some(COMPATIBILITY_MODE),
        protection: protection(dop),
        ..DocumentSettings::default()
    }
}

/// How the document of `version` numbers its footnotes and its endnotes, and
/// where they stand.
pub(crate) fn notes(dop: &[u8], version: u16) -> (NoteProps, NoteProps) {
    let mut footnotes = NoteProps::default();
    /* Word counts endnotes i, ii, iii; the engine 1, 2, 3 unless told. */
    let mut endnotes = NoteProps {
        num_format: Some(PageNumFormat::LowerRoman),
        ..NoteProps::default()
    };
    /* `epc`: 0 is the end of the section, 3 the end of the document. */
    if u16_at(dop, OFF_ENDNOTE_PLACE).is_some_and(|v| v & 3 == 0) {
        endnotes.position = Some(NotePosition::SectEnd);
    }
    if version > LAST_WITH_NOTES {
        return (footnotes, endnotes);
    }
    /* `fpc` (bits 5 and 6), `rncFtn` (16 and 17), `nFtn` (18 to 31). */
    if let Some(flags) = u32_at(dop, OFF_FLAGS) {
        footnotes.position = match flags >> 5 & 3 {
            0 => Some(NotePosition::SectEnd),
            2 => Some(NotePosition::BeneathText),
            _ => None,
        };
        footnotes.num_restart = note_restart((flags >> 16 & 3) as u8);
        footnotes.num_start = note_start((flags >> 18) as u16);
    }
    /* `rncEdn` (bits 0 and 1), `nEdn` (2 to 15). */
    if let Some(v) = u16_at(dop, OFF_ENDNOTES) {
        endnotes.num_restart = note_restart((v & 3) as u8);
        endnotes.num_start = note_start(v >> 2);
    }
    let format = |at, usual| u16_at(dop, at).and_then(|nfc| note_format(nfc, usual));
    footnotes.num_format = format(OFF_NFC_FOOTNOTES, PageNumFormat::Decimal);
    let endnote_format = format(OFF_NFC_ENDNOTES, PageNumFormat::LowerRoman);
    endnotes.num_format = endnote_format.or(endnotes.num_format);
    (footnotes, endnotes)
}
