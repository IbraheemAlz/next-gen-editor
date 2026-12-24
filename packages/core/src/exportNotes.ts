/**
 * Issue #190 — turn what a PDF export left out (`PDF_EXPORTED.notes`, kept
 * by `createEditorState().lastExportNotes()`) into user-facing text.
 *
 * The exporter never fails over one picture it cannot embed or one
 * character no font draws: it leaves it out and goes on. Before #190 only
 * the console heard of it, so a PDF with a blank rectangle looked exactly
 * like a complete one — on paper too, a print being a PDF export (#849).
 * Honest UX: say what is missing and why.
 *
 * Headless and pure (no DOM, no engine): `@nge/ui`'s `RecoveryBanner`
 * renders the notice, a host with its own chrome can word it differently.
 */
import { t, tList, tn } from './i18n';
import type { RecoveryNotice } from './recovery';
import type { ExportNote, ExportNoteKind } from './types';


/** What a kind is about: something missing from the pages (a picture, text,
 *  what a see-through shape covers), text in another font, a complete file
 *  with an accessibility gap, or a file that shows everything (nothing to tell
 *  the user). */
type NoteClass = 'picture' | 'text' | 'drawing' | 'font' | 'accessibility' | 'complete';

interface NoteCopy {
    about: NoteClass;
    line: (n: ExportNote) => string;
}

/** The copy, per kind. A `Record`, so a new bridge kind fails `tsc` until
 *  it is classified and worded here. */
const COPY: Record<ExportNoteKind, NoteCopy> = {
    PictureDataMissing: {
        about: 'picture',
        line: (n) =>
            tn(
                n.count,
                '1 picture has no data in the document.',
                '{n} pictures have no data in the document.',
            ),
    },
    PictureFormatUnsupported: {
        about: 'picture',
        line: (n) => {
            const formats = n.formats?.join(t(', '));
            return formats
                ? tn(
                      n.count,
                      '1 picture is in a format a PDF cannot carry ({formats}).',
                      '{n} pictures are in a format a PDF cannot carry ({formats}).',
                      { formats },
                  )
                : tn(
                      n.count,
                      '1 picture is in a format a PDF cannot carry.',
                      '{n} pictures are in a format a PDF cannot carry.',
                  );
        },
    },
    PictureEncodingUnsupported: {
        about: 'picture',
        line: (n) =>
            tn(
                n.count,
                '1 picture uses colours or a compression a PDF cannot carry (a JPEG with ' +
                    '12 bits, for example).',
                '{n} pictures use colours or a compression a PDF cannot carry (a JPEG with ' +
                    '12 bits, for example).',
            ),
    },
    PictureDamaged: {
        about: 'picture',
        line: (n) =>
            tn(
                n.count,
                '1 picture is damaged and could not be read.',
                '{n} pictures are damaged and could not be read.',
            ),
    },
    PictureTooLarge: {
        about: 'picture',
        line: (n) =>
            tn(
                n.count,
                '1 picture has too many pixels for a PDF.',
                '{n} pictures have too many pixels for a PDF.',
            ),
    },
    PictureBudgetSpent: {
        about: 'picture',
        line: (n) =>
            tn(
                n.count,
                '1 picture was left out because the document holds more picture data than one ' +
                    'PDF can take.',
                '{n} pictures were left out because the document holds more picture data than ' +
                    'one PDF can take.',
            ),
    },
    TextFontMissing: {
        about: 'text',
        line: (n) =>
            tn(
                n.count,
                '1 character uses a font that could not be put in the PDF.',
                '{n} characters use a font that could not be put in the PDF.',
            ),
    },
    TextNotDrawable: {
        about: 'text',
        line: (n) => {
            const which = n.characters?.join(' ');
            return which
                ? tn(
                      n.count,
                      '1 character is in none of the fonts that are loaded: {which}',
                      '{n} characters are in none of the fonts that are loaded: {which}',
                      { which },
                  )
                : tn(
                      n.count,
                      '1 character is in none of the fonts that are loaded.',
                      '{n} characters are in none of the fonts that are loaded.',
                  );
        },
    },
    TextNotPlaceable: {
        about: 'text',
        line: (n) =>
            tn(
                n.count,
                '1 character has no usable position on the page.',
                '{n} characters have no usable position on the page.',
            ),
    },
    FontNotEmbeddable: {
        about: 'font',
        line: (n) => {
            const names = tList((n.fonts ?? []).map((f) => `“${f}”`), 'en');
            return tn(
                n.count,
                'Text in {names} is in another font: the font does not allow use in a file, or ' +
                    'no PDF can hold it.',
                'Text in {names} is in other fonts: these do not allow use in a file, or no PDF ' +
                    'can hold them.',
                { names },
            );
        },
    },
    TransparencyFlattened: {
        about: 'drawing',
        line: (n) =>
            tn(
                n.count,
                '1 see-through fill or line is solid, so what lies under it does not show.',
                '{n} see-through fills or lines are solid, so what lies under them does not show.',
            ),
    },
    PictureWithoutAltText: {
        about: 'accessibility',
        line: (n) =>
            tn(
                n.count,
                '1 picture has no alternative text: a screen reader only says that there is an ' +
                    'image.',
                '{n} pictures have no alternative text: a screen reader only says that there is ' +
                    'an image.',
            ),
    },
    WrittenUnpacked: {
        about: 'complete',
        line: () => t('The file is larger than usual; nothing is missing from it.'),
    },
};

/** One line for one note: how much of what is missing, and why. */
export function describeExportNote(n: ExportNote): string {
    return COPY[n.kind].line(n);
}

/** Whether the note is about something the pages do not show. */
export function isMissingFromExport(n: ExportNote): boolean {
    const about = COPY[n.kind].about;
    return n.count > 0 && (about === 'picture' || about === 'text' || about === 'drawing');
}

const PICTURE_ACTION =
    'Save the missing pictures as PNG or JPEG files and insert them again, ' +
    'then export or print once more.';
const TEXT_ACTION =
    'Try another font for that text, or save the document as a Word file and ' +
    'print it from an application that has the font.';

const DRAWING_ACTION = 'This kind of PDF has no transparency. Export as PDF/A-2u to keep it.';

/**
 * The notice an export report warrants; `[]` for a complete PDF. ONE
 * notice for an export and for a print, one line per kind, in the order
 * the engine sent. A file that is only larger than it had to be
 * (`WrittenUnpacked`) says nothing.
 */
export function exportNotices(notes: readonly ExportNote[]): RecoveryNotice[] {
    const told = notes.filter((n) => n.count > 0 && COPY[n.kind].about !== 'complete');
    if (told.length === 0) return [];
    const missing = told.filter(isMissingFromExport);
    const fonts = told.filter((n) => COPY[n.kind].about === 'font');
    if (missing.length === 0 && fonts.length > 0) {
        return [
            {
                kind: 'export-notes',
                title: t('The PDF shows some text in another font'),
                detail: t('Nothing is missing, but lines may break elsewhere than on the screen:'),
                lines: told.map(describeExportNote),
                action: t(
                    'Choose another font for that text to see the pages as the PDF has them.',
                ),
            },
        ];
    }
    if (missing.length === 0) {
        return [
            {
                kind: 'export-notes',
                title: t('The PDF has pictures without a description'),
                detail: t('The PDF shows everything, but not everyone can read it:'),
                lines: told.map(describeExportNote),
                action: t('Add alternative text to the pictures in Word, then export again.'),
            },
        ];
    }
    return [
        {
            kind: 'export-notes',
            title: t('Some of the document is missing from the PDF'),
            detail: t('What was left out of the export or print, and why:'),
            lines: told.map(describeExportNote),
            action: t(
                missing.some((n) => COPY[n.kind].about === 'picture')
                    ? PICTURE_ACTION
                    : missing.some((n) => COPY[n.kind].about === 'text')
                      ? TEXT_ACTION
                      : DRAWING_ACTION,
            ),
        },
    ];
}
