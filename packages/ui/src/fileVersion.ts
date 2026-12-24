/**
 * Issue #1058 - is the file on the disk still the one this window knows?
 *
 * Word, a sync client or another tab may write to it after it was opened or
 * saved here, and a save would replace their work without a word. Size and time
 * stamp tell most of the time; where they cannot, the content decides:
 *
 *   - a sync client touches a file without changing it: another stamp, nothing
 *     to ask;
 *   - a stamp counts in steps, of 2 s on a USB stick: a file written twice
 *     within one step has the same stamp. One that was read younger than that
 *     proves nothing.
 *
 * Without a DOM: unit-tested with files that are not there.
 */

/** A file as the browser hands it out: how it was at that moment. Reading it
 *  fails once the file on the disk is another one. */
export type DiskContent = Pick<File, 'size' | 'lastModified' | 'arrayBuffer'>;

export interface FileVersion {
    readonly size: number;
    /** By the clock of the disk; `undefined`: nobody could tell. */
    readonly lastModified: number | undefined;
    /** When this window read the stamp. */
    readonly readAt: number;
    /** Of the content; `undefined` when it cannot be read any more. */
    hash(): Promise<string | undefined>;
}

/** What is where the document's file was. */
export type OnDisk = FileVersion | 'gone';

/** The longest step of a time stamp (FAT, exFAT). */
export const STAMP_STEP_MS = 2000;

async function sha256(bytes: BufferSource): Promise<string | undefined> {
    try {
        const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', bytes));
        return Array.from(hash, (byte) => byte.toString(16).padStart(2, '0')).join('');
    } catch {
        return undefined;
    }
}

/** The bytes this window read from the file or wrote into it. The caller may
 *  give them away right after: the hash works on a copy. */
export function versionOfBytes(bytes: Uint8Array, lastModified: number | undefined): FileVersion {
    const hash = sha256(bytes as Uint8Array<ArrayBuffer>);
    return { size: bytes.byteLength, lastModified, readAt: Date.now(), hash: () => hash };
}

/** The file as it is now; its content is read when somebody asks for it. */
export async function onDiskNow(file: { getFile(): Promise<DiskContent> }): Promise<OnDisk> {
    let now: DiskContent;
    try {
        now = await file.getFile();
    } catch (e) {
        if (e instanceof Error && e.name === 'NotFoundError') return 'gone';
        throw e;
    }
    let hash: Promise<string | undefined> | undefined;
    return {
        size: now.size,
        lastModified: now.lastModified,
        readAt: Date.now(),
        hash: () => (hash ??= now.arrayBuffer().then(sha256, () => undefined)),
    };
}

/** Whether nobody changed the file between two looks at it. */
export async function isSameVersion(known: OnDisk, now: OnDisk): Promise<boolean> {
    if (known === 'gone' || now === 'gone') return known === now;
    if (known.size !== now.size) return false;
    const sameStamp = known.lastModified === now.lastModified;
    const proves =
        known.lastModified !== undefined && known.readAt - known.lastModified >= STAMP_STEP_MS;
    if (sameStamp && proves) return true;
    const content = await known.hash();
    /* Without a hash the stamp is all there is. */
    return content === undefined ? sameStamp : content === (await now.hash());
}
