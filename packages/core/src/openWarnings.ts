/**
 * Issue #406 — turn the reader's warning report (`DOCUMENT_LOADED.warnings`,
 * `createEditorState().openWarnings()`) into user-facing text.
 *
 * The engine reports every non-fatal diagnostic of an open — a page margin
 * clamped into range, a measure that was ignored, a part read through
 * namespace normalisation (regenerate-only on save), a field closed early,
 * a relationship that escaped the package — as a typed `ReadWarningKind`
 * plus a one-line `detail` (the attribute and its raw value, the limit,
 * the target). Honest UX: a document that opened degraded must not look
 * like a clean open. Headless and pure: `@nge/ui`'s `OpenWarningsBanner`
 * renders these, and a host with its own chrome can render them however
 * it likes.
 */
import { t, tEngine, tn } from './i18n';
import type { Event, ReadWarning, ReadWarningKind } from './types';

/** One sentence per warning class: what happened and what it means. */
export const READ_WARNING_LABELS: Record<ReadWarningKind, string> = {
    TableNestingTooDeep:
        'A table is nested too deeply to edit; it is kept as-is and saved unchanged.',
    InvalidMeasure: 'A measurement could not be read; the default value is used instead.',
    MeasureClamped: 'A measurement was out of range and has been limited to the nearest valid value.',
    UnclosedField: 'A field has no end in the file; its text stays as it is and is not updated.',
    StrayFieldChar: 'A stray field marker with no field was ignored.',
    FieldNestingTooDeep: 'Fields are nested too deeply; the innermost levels are shown as code.',
    NonCanonicalNamespaces:
        'A part of the file uses unusual XML namespace prefixes; it was read after normalising them and will be rewritten on save.',
    NotWordprocessingMl: 'The main document part is not a Word document body; it opened empty.',
    MainPartFallback:
        "The file's main-part relationship points at a missing part; the standard location was used.",
    UnsafeRelationshipTarget: 'A relationship pointing outside the file was ignored.',
    MalformedPart:
        'A part of the file is not well-formed XML; what could be repaired was repaired, and a repaired part will be rewritten on save.',
    LegacyContentNotImported: 'Not imported from this Word 97-2003 (.doc) file',
    PictureNotLoaded: 'A picture was not loaded',
    DigitallySigned: 'This document is digitally signed',
    MacrosNotRun: 'This document has macros',
    DamagedText: 'Some of the text is missing or has changed',
    DamagedStory: 'Headers, footers or notes are missing or have changed',
    DamagedPicture: 'Pictures are missing or damaged; a grey box stands in for a missing one',
    DamagedLook: 'Styles, lists or settings are missing: the document may look different',
    DamagedPart: 'Other parts of the file are missing or damaged',
    CutShort: 'Only a part of this is shown, there is too much in it; the file keeps all of it',
};

/** Issue #496 — the user asked to open what can be read of a damaged file. */
const DAMAGED_KINDS: ReadonlySet<ReadWarning['kind']> = new Set([
    'DamagedText',
    'DamagedStory',
    'DamagedPicture',
    'DamagedLook',
    'DamagedPart',
]);

/** Issues #1193 / #1197 - what a file is, and what that means for the work on
 *  it: nothing went wrong, so these are no issues. */
const FACTS: Partial<Record<ReadWarningKind, string>> = {
    DigitallySigned: 'Saving a change removes the signature.',
    MacrosNotRun: 'They stay in the file. They do not run here.',
};

/** A thing to know about the file that was opened. */
export interface OpenFact {
    readonly kind: ReadWarningKind;
    readonly title: string;
    readonly detail: string;
}

export function openFacts(warnings: readonly ReadWarning[]): OpenFact[] {
    return warnings.flatMap(({ kind }) => {
        const detail = FACTS[kind];
        return detail === undefined
            ? []
            : [{ kind, title: t(READ_WARNING_LABELS[kind]), detail: t(detail) }];
    });
}

/** What the reader had trouble with: the report without its facts. */
export function openIssues(warnings: readonly ReadWarning[]): ReadWarning[] {
    return warnings.filter(({ kind }) => FACTS[kind] === undefined);
}

/** How much of its file a document holds (issue #1209). What could not be read
 *  is in the file only: a save there would be the end of it. */
export type FileRead = 'whole' | 'in-part' | 'nothing';

const readOf = (warnings: readonly ReadWarning[]): FileRead => {
    if (warnings.some(({ kind }) => kind === 'NotWordprocessingMl')) return 'nothing';
    const lost = ({ kind }: ReadWarning) => kind === 'MalformedPart' || DAMAGED_KINDS.has(kind);
    return warnings.some(lost) ? 'in-part' : 'whole';
};

/** How much of the file is in the document that `evt` opened. */
export const fileRead = (evt: Event): FileRead =>
    readOf(evt.type === 'DOCUMENT_LOADED' ? (evt.warnings ?? []) : []);

/** Issue #567 — a class of `.doc` content the importer does not model:
 *  one issue per class (its `count` is how many occurrences, shown in the
 *  details line), not one per table cell. */
const PER_CLASS_KINDS: ReadonlySet<ReadWarning['kind']> = new Set(['LegacyContentNotImported']);

/** Total number of issues (coalesced entries count once per occurrence;
 *  a per-class entry counts once, a fact not at all). */
export function openWarningCount(warnings: readonly ReadWarning[]): number {
    return openIssues(warnings).reduce(
        (n, w) => n + (PER_CLASS_KINDS.has(w.kind) ? 1 : Math.max(1, w.count ?? 1)),
        0,
    );
}

/** The banner's one-sentence summary: a document imported from the legacy
 *  `.doc` format says so (and that a save writes `.docx`, issue #567);
 *  a damaged file says that it is one (issue #496); one that is not all in the
 *  document says so, and what that means for a save (issue #1209); any other
 *  degraded open keeps the #406 wording. */
export function openWarningSummary(warnings: readonly ReadWarning[]): string {
    if (warnings.some((w) => DAMAGED_KINDS.has(w.kind))) {
        return t(
            'This file is damaged. What could be read is open as a new document, and the ' +
                'file itself was not changed. What is missing is listed below.',
        );
    }
    if (readOf(warnings) === 'nothing') {
        return t(
            'Nothing in this file could be read: it is not a Word document, whatever its name ' +
                'says. The document here is empty, and the file itself was not changed.',
        );
    }
    if (readOf(warnings) === 'in-part') {
        return t(
            'Some of this file could not be read as it was written, and was corrected or left ' +
                'out. The file itself was not changed: a save makes a new one.',
        );
    }
    if (warnings.some((w) => w.kind === 'LegacyContentNotImported')) {
        return t(
            'This document was imported from the Word 97-2003 (.doc) format. ' +
                'Content that is not supported yet is listed below; saving writes a .docx file.',
        );
    }
    if (warnings.length > 0 && warnings.every((w) => w.kind === 'CutShort')) {
        return t(
            'Some drawings or charts have more in them than can be shown. They end early here; ' +
                'the file keeps all of them.',
        );
    }
    if (warnings.length > 0 && warnings.every((w) => w.kind === 'PictureNotLoaded')) {
        const missing = tn(
            openWarningCount(warnings),
            '1 picture was not loaded; the text is complete.',
            '{n} pictures were not loaded; the text is complete.',
        );
        return `${missing} ${t('Add a missing picture with Insert \u2192 Image.')}`;
    }
    return t(
        'Some values in this file could not be read as written and were corrected or ignored.',
    );
}

/**
 * One line for a details list: the class label, then the specifics
 * (`w:pgMar/@w:top = "99999" → 31680 twips`), the part when the reader
 * named one, and the repeat count.
 */
export function describeReadWarning(w: ReadWarning): string {
    const label = t(READ_WARNING_LABELS[w.kind] ?? w.kind);
    const where = w.part ? ` [${w.part}]` : '';
    const detail = w.detail ? ` (${tEngine(w.detail)})` : '';
    const times = (w.count ?? 1) > 1 ? ` ×${w.count}` : '';
    return `${label}${detail}${where}${times}`;
}
