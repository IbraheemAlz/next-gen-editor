/**
 * Open a file the user picked or dropped: read it, hand it to the engine.
 *
 * Either half can fail without an answer from the engine, and nothing else on
 * the page would say so (issue #1000): a dropped folder looks like a file
 * until it is read, a file can be gone or changed since it was picked, and the
 * editor can restart under the open.
 */
import type { Event } from '@nge/core';
import { t } from './language';

/** The engine's reply, or the sentence for the user when there is none. */
export async function openPickedFile(
    file: Pick<File, 'name' | 'arrayBuffer'>,
    open: (bytes: Uint8Array) => Promise<Event>,
): Promise<Event | string> {
    let bytes: Uint8Array;
    try {
        bytes = new Uint8Array(await file.arrayBuffer());
    } catch {
        return t(
            '“{name}” could not be read. It may have been moved or changed since you chose it, or it is a folder.',
            { name: file.name },
        );
    }
    try {
        return await open(bytes);
    } catch {
        return t('“{name}” could not be opened because the editor restarted. Try again.', {
            name: file.name,
        });
    }
}
