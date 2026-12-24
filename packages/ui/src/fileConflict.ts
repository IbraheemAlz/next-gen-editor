/**
 * Issue #1058 - the question a save asks when the document's file is not the
 * one this window knows (`fileVersion.ts`): its words, and the name proposed
 * for a copy. `saveFlow.ts` asks, `FileConflictDialog.tsx` is the box.
 */
import { interfaceLocale } from '@nge/core';
import type { OnDisk } from './fileVersion';
import { t } from './language';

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
    new Date(ms).toLocaleString(interfaceLocale(), { dateStyle: 'medium', timeStyle: 'short' });

export function conflictWords({ name, now }: FileConflict, format = dayAndTime): ConflictWords {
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
