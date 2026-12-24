/**
 * noteOptionsModel — the draft behind "Footnote and Endnote Options" (issue
 * #1339). Pure and DOM-free.
 */
import type {
    BridgeSectionGeometry,
    LineNumberRestart,
    NoteNumbering,
    NotesToConvert,
    ReferenceTarget,
} from '@nge/core';
import { t } from './language';
import { LINE_NUMBER_RESTARTS, readCount } from './lineNumbersModel';
import { ARABIC_DIGITS } from './listFormats';
import { numberFormats, PAGE_FORMATS } from './pageNumbersModel';
import { toWesternDigits } from './typedNumber';

export type NoteSort = 'Footnotes' | 'Endnotes';
export const NOTE_SORTS: readonly NoteSort[] = ['Footnotes', 'Endnotes'];

/** Word's limits for the first number (`engine::MAX_NOTE_START`). */
export const START_AT = { min: 1, max: 16_383 } as const;

const ARABIC = [
    { id: ARABIC_DIGITS, label: '١، ٢، ٣، …' },
    ...PAGE_FORMATS.filter((f) => f.id.startsWith('arabic')),
];
const LATIN = [
    ...PAGE_FORMATS.filter((f) => !f.id.startsWith('arabic') && f.id !== 'numberInDash'),
    { id: 'chicago', label: '*, †, ‡, §, …' },
];

type Numberings = Pick<BridgeSectionGeometry, 'footnote_numbering' | 'endnote_numbering'>;

/** How the section numbers these notes; Word's way where it says nothing. */
function found(g: Numberings | undefined, notes: NoteSort): NoteNumbering {
    const own = notes === 'Footnotes' ? g?.footnote_numbering : g?.endnote_numbering;
    const format = notes === 'Footnotes' ? 'decimal' : 'lowerRoman';
    return own ?? { format, start_at: 1, restart: 'Continuous' };
}

/** A choice of format is a `w:numFmt` value or, for one of its own, the
 *  pattern. */
const choice = (n: NoteNumbering) => n.pattern ?? n.format;

/** Word's formats and the Arabic ones, those first beside Arabic text; the
 *  section's own stays choosable. */
export const noteFormats = (g: Numberings | undefined, notes: NoteSort, rtl: boolean) =>
    numberFormats(choice(found(g, notes)), rtl ? [...ARABIC, ...LATIN] : [...LATIN, ...ARABIC]);

/** Endnotes stand behind a section or the document, not on every page. */
export const noteRestarts = (notes: NoteSort) =>
    LINE_NUMBER_RESTARTS.filter((r) => notes === 'Footnotes' || r.id !== 'EachPage');

export interface NoteOptionsDraft {
    notes: NoteSort;
    /** A choice of `noteFormats`. */
    format: string;
    /** What the box holds. */
    start: string;
    restart: LineNumberRestart;
}

export function noteOptionsDraft(g: Numberings | undefined, notes: NoteSort): NoteOptionsDraft {
    const n = found(g, notes);
    return {
        notes,
        format: choice(n),
        start: String(n.start_at),
        restart: noteRestarts(notes).some((r) => r.id === n.restart) ? n.restart : 'Continuous',
    };
}

/** Do the two number the notes alike? */
export const sameNumbering = (a: NoteOptionsDraft, b: NoteOptionsDraft): boolean =>
    a.format === b.format && a.start === b.start && a.restart === b.restart;

/** The first number belongs to a count that goes on ([MS-DOC] 2.6.4): one that
 *  begins anew begins with 1, or with what the section says there already. */
export function withRestart(
    d: NoteOptionsDraft,
    restart: LineNumberRestart,
    g: Numberings | undefined,
): NoteOptionsDraft {
    const n = found(g, d.notes);
    return { ...d, restart, start: String(n.restart === restart ? n.start_at : 1) };
}

/** What `setNoteNumbering` gets, or why the first number is none. */
export function noteNumbering(
    d: NoteOptionsDraft,
    g: Numberings | undefined,
): { numbering: NoteNumbering } | { refusal: string } {
    const start_at = readCount(toWesternDigits(d.start), START_AT);
    if (start_at === undefined) {
        return { refusal: t('Enter a first number from {min} to {max}.', START_AT) };
    }
    const patterns = [ARABIC_DIGITS, found(g, d.notes).pattern];
    const format = patterns.includes(d.format)
        ? { format: 'custom', pattern: d.format }
        : { format: d.format };
    return { numbering: { ...format, start_at, restart: d.restart } };
}

/** How many notes of each kind the document has. */
export type NoteCounts = Readonly<Record<NoteSort, number>>;
export const NO_NOTES: NoteCounts = { Footnotes: 0, Endnotes: 0 };

export const noteCounts = (targets: readonly Pick<ReferenceTarget, 'kind'>[]): NoteCounts => {
    const of = (kind: ReferenceTarget['kind']) => targets.filter((t) => t.kind === kind).length;
    return { Footnotes: of('Footnote'), Endnotes: of('Endnote') };
};

export interface NoteConversion {
    id: Exclude<NotesToConvert, 'This'>;
    label: string;
    /** There are notes to do it with. */
    possible: boolean;
}

/** Word's three ways to convert all notes (issue #1340). */
export const noteConversions = (has: NoteCounts): NoteConversion[] => [
    {
        id: 'Footnotes',
        label: 'Convert all footnotes to endnotes',
        possible: has.Footnotes > 0,
    },
    {
        id: 'Endnotes',
        label: 'Convert all endnotes to footnotes',
        possible: has.Endnotes > 0,
    },
    {
        id: 'All',
        label: 'Swap footnotes and endnotes',
        possible: has.Footnotes > 0 && has.Endnotes > 0,
    },
];
