/**
 * Issue #1058 - the question a save asks when the document's file is not the
 * one this window knows (`fileVersion.ts`): its words, and the name proposed
 * for a copy. `saveFlow.ts` asks, `FileConflictDialog.tsx` is the box.
 */
import type { OnDisk } from './fileVersion';

export interface FileConflict {
    readonly name: string;
    /** What is there instead of the file this window knows. */
    readonly now: OnDisk;
}

/** `copy`: choose another place. `replace`: write into the file all the same.
 *  `cancel`: write nothing. */
export type ConflictAnswer = 'copy' | 'replace' | 'cancel';

export interface ConflictWords {
    readonly title: string;
    readonly text: string;
    readonly copy: string;
    readonly replace: string;
}

const dayAndTime = (ms: number): string =>
    new Date(ms).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' });

export function conflictWords({ name, now }: FileConflict, format = dayAndTime): ConflictWords {
    if (now === 'gone') {
        return {
            title: 'The file is no longer there',
            text:
                `“${name}” was moved, renamed or deleted since you opened or last saved it. ` +
                'Your document is complete in this window: save it in a place you choose, ' +
                'or at the old one again.',
            copy: 'Save as…',
            replace: 'Save it there again',
        };
    }
    const from = now.lastModified === undefined ? '' : ` (${format(now.lastModified)})`;
    return {
        title: 'The file was changed elsewhere',
        text:
            `Another program or another tab changed “${name}” since you opened or last saved ` +
            `it here${from}. If you replace it, those changes are lost. A copy keeps both.`,
        copy: 'Save a copy…',
        replace: 'Replace the file',
    };
}

/** A name for a copy beside `name`: "Report.docx", "Report (2).docx",
 *  "Report (3).docx". A longer number is a year or a reference. */
export function copyName(name: string): string {
    const [, stem = '', number, extension = ''] =
        /^(.*?)(?: \((\d{1,2})\))?(\.[^.]+)?$/s.exec(name) ?? [];
    return `${stem} (${number === undefined ? 2 : Number(number) + 1})${extension}`;
}
