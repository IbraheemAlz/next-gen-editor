/**
 * Issue #1058 - the question a save asks when the document's file is not the
 * one this window knows (`fileVersion.ts`): its words, and the name proposed
 * for a copy. `saveFlow.ts` asks, `FileConflictDialog.tsx` is the box.
 *
 * Issue #1209 - or when the file holds more than the document: what could not
 * be read is in there only, so it is never replaced.
 */
import { interfaceLocale, type FileRead } from '@nge/core';
import type { OnDisk } from './fileVersion';
import { t } from './language';

export interface FileConflict {
    readonly name: string;
    /** What is there instead of the file this window knows; of a file that
     *  could not be read as it is, how much of it is in the document. */
    readonly now: OnDisk | Exclude<FileRead, 'whole'>;
}

/** `copy`: choose another place. `replace`: write into the file all the same.
 *  `cancel`: write nothing. */
export type ConflictAnswer = 'copy' | 'replace' | 'cancel';

export interface ConflictWords {
    readonly title: string;
    readonly text: string;
    readonly copy: string;
    /** None: nobody can want that. */
    readonly replace?: string;
}

const dayAndTime = (ms: number): string =>
    new Date(ms).toLocaleString(interfaceLocale(), { dateStyle: 'medium', timeStyle: 'short' });

export function conflictWords({ name, now }: FileConflict, format = dayAndTime): ConflictWords {
    if (now === 'nothing') {
        return {
            title: t('The file could not be read'),
            text: t(
                'Nothing of “{file}” could be read, so this document began empty. The file ' +
                    'stays as it is: what you write here is saved as a new one.',
                { file: name },
            ),
            copy: t('Save as a new file'),
        };
    }
    if (now === 'in-part') {
        return {
            title: t('Not all of the file could be read'),
            text: t(
                'Some of “{file}” could not be read as it was written, and was corrected or ' +
                    'left out here. The file stays as it is: what you see is saved as a new one.',
                { file: name },
            ),
            copy: t('Save as a new file'),
        };
    }
    if (now === 'gone') {
        return {
            title: t('The file is no longer there'),
            text: t(
                '“{file}” was moved, renamed or deleted since you opened or last saved it. ' +
                    'Your document is complete in this window: save it in a place you choose, ' +
                    'or at the old one again.',
                { file: name },
            ),
            copy: t('Save as…'),
            replace: t('Save it there again'),
        };
    }
    return {
        title: t('The file was changed elsewhere'),
        text:
            now.lastModified === undefined
                ? t(
                      'Another program or another tab changed “{file}” since you opened or last ' +
                          'saved it here. If you replace it, those changes are lost. A copy keeps both.',
                      { file: name },
                  )
                : t(
                      'Another program or another tab changed “{file}” since you opened or last ' +
                          'saved it here ({when}). If you replace it, those changes are lost. ' +
                          'A copy keeps both.',
                      { file: name, when: format(now.lastModified) },
                  ),
        copy: t('Save a copy…'),
        replace: t('Replace the file'),
    };
}

/** A name for a copy beside `name`: "Report.docx", "Report (2).docx",
 *  "Report (3).docx". A longer number is a year or a reference. */
export function copyName(name: string): string {
    const [, stem = '', number, extension = ''] =
        /^(.*?)(?: \((\d{1,2})\))?(\.[^.]+)?$/s.exec(name) ?? [];
    return `${stem} (${number === undefined ? 2 : Number(number) + 1})${extension}`;
}
