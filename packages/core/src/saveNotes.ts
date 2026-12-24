/**
 * Issue #485 — turn the writer's save report (`DOCUMENT_SAVED.notes`, kept
 * by `createEditorState().lastSaveNotes()`) into user-facing text.
 *
 * `format_docx` repairs a few things at save time instead of failing: a
 * character XML cannot carry is written as U+FFFD, stale markup is written
 * at a clamped position, a content control is widened around a regenerated
 * wrapper. Before #485 nothing told the user; a file that was repaired
 * looked exactly like a faithful one. Honest UX: say what changed.
 *
 * Headless and pure (no DOM, no engine): `@nge/ui`'s `RecoveryBanner`
 * renders the notice, a host with its own chrome can word it differently.
 */
import { t, tn } from './i18n';
import type { RecoveryNotice } from './recovery';
import type { SaveNote, SaveNoteKind } from './types';

/** How many occurrences the report stands for (all kinds). */
export function saveNoteCount(notes: readonly SaveNote[]): number {
    let total = 0;
    for (const n of notes) total += noteCount(n);
    return total;
}

function noteCount(n: SaveNote): number {
    switch (n.type) {
        case 'FORBIDDEN_CHARACTERS_REPLACED':
            return n.count;
        case 'STALE_MARKUP_CLAMPED':
            return n.markers;
        case 'INLINE_WRAPPER_WIDENED':
        case 'BINDINGS_REMOVED':
            return n.count;
        case 'MACROS_LEFT_OUT':
        case 'SIGNATURE_REMOVED':
            return 1;
    }
}


/** The PascalCase class of a note (the telemetry code). A `Record`, so a
 *  new bridge variant fails `tsc` until it is classified here. */
const NOTE_KIND: Record<SaveNote['type'], SaveNoteKind> = {
    FORBIDDEN_CHARACTERS_REPLACED: 'ForbiddenCharactersReplaced',
    STALE_MARKUP_CLAMPED: 'StaleMarkupClamped',
    INLINE_WRAPPER_WIDENED: 'InlineWrapperWidened',
    MACROS_LEFT_OUT: 'MacrosLeftOut',
    SIGNATURE_REMOVED: 'SignatureRemoved',
    BINDINGS_REMOVED: 'BindingsRemoved',
};

export function saveNoteKind(n: SaveNote): SaveNoteKind {
    return NOTE_KIND[n.type];
}

/** One line for one note: what was changed in the saved file. */
export function describeSaveNote(n: SaveNote): string {
    switch (n.type) {
        case 'FORBIDDEN_CHARACTERS_REPLACED':
            return tn(
                n.count,
                '1 character could not be saved and was replaced.',
                '{n} characters could not be saved and were replaced.',
            );
        case 'STALE_MARKUP_CLAMPED':
            return tn(
                n.markers,
                '1 form-field or content-control marker could not be placed exactly and was ' +
                    'moved to the nearest valid position.',
                '{n} form-field or content-control markers could not be placed exactly and were ' +
                    'moved to the nearest valid position.',
            );
        case 'INLINE_WRAPPER_WIDENED':
            return tn(
                n.count,
                '1 content control was widened to keep the file valid.',
                '{n} content controls were widened to keep the file valid.',
            );
        case 'MACROS_LEFT_OUT':
            return t('The macros are not in the saved copy.');
        case 'SIGNATURE_REMOVED':
            return t('The digital signature was removed because the document was changed.');
        case 'BINDINGS_REMOVED':
            return tn(
                n.count,
                '1 field you changed is no longer filled in from the document’s properties or data.',
                '{n} fields you changed are no longer filled in from the document’s properties or data.',
            );
    }
}

/** What a changed file cannot keep, and why (issues #1190, #1193, #1197).
 *  Nothing is wrong with the text, so there is nothing to review. `undefined`
 *  for a repair. */
function leftOut(n: SaveNote): RecoveryNotice | undefined {
    const notice = (detail: string): RecoveryNotice => ({
        kind: 'save-notes',
        title: describeSaveNote(n),
        detail,
    });
    switch (n.type) {
        case 'MACROS_LEFT_OUT':
            return notice(
                t('A .docx or .dotx file cannot hold macros. The file you opened still has them.'),
            );
        case 'SIGNATURE_REMOVED':
            return notice(t('It vouched for the document as it was signed.'));
        case 'BINDINGS_REMOVED':
            return notice(
                t('What you typed is saved. Word would have put the old text back.'),
            );
        case 'FORBIDDEN_CHARACTERS_REPLACED':
        case 'STALE_MARKUP_CLAMPED':
        case 'INLINE_WRAPPER_WIDENED':
            return undefined;
    }
}

/** The file is not quite the document on the screen: the user should look. */
export const isSaveRepair = (n: SaveNote): boolean => leftOut(n) === undefined;

/**
 * The notices a save report warrants; `[]` for a clean save (and for an
 * empty report): one for the repairs, a line per kind in the order the engine
 * sent, and one for each thing the file could not keep.
 */
export function saveNotices(notes: readonly SaveNote[]): RecoveryNotice[] {
    const repairs = notes.filter(isSaveRepair);
    const notices = notes.map(leftOut).filter((n) => n !== undefined);
    if (repairs.length === 0) return notices;
    return [
        {
            kind: 'save-notes',
            title: t('Your file was saved with repairs'),
            detail: t('The saved file differs from the document on screen:'),
            lines: repairs.map(describeSaveNote),
            action: t('Review the affected text, then save again.'),
        },
        ...notices,
    ];
}
