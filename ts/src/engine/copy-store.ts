/* Issue #837 - where the pictures of a copy wait that were too large for the
 * clipboard: IndexedDB, which every tab of this browser can read.
 *
 * One copy at a time, the last one, as on the clipboard: every copy of the
 * editor, a small one too, takes the place of the one before. It weighs no more
 * than the pictures a document may hold, and is gone after a day. What another
 * program puts on the clipboard nobody tells us; the day is for that. */
import { MAX_DOCUMENT_PICTURE_BYTES } from '@nge/core/picture-files';

const DB = 'nge-clipboard';
const STORE = 'copies';

/** How long a copy is kept. */
export const COPY_LIFE_MS = 24 * 60 * 60 * 1000;

/** What may pass between two copies that are written at the same time. */
const AT_ONCE_MS = 60_000;

/** How long a paste waits for a copy that is still being written. */
const WRITING_MS = 10_000;

export interface KeptPicture {
    key: string;
    fingerprint: string;
    type: string;
    bytes: Uint8Array;
}

/** The time of the copy and its name: the pictures need not be read to find it. */
type CopyKey = [at: number, copy: string];

/** Whole pictures in their order, as long as they fit. */
export function picturesToKeep(
    pictures: readonly KeptPicture[],
    room = MAX_DOCUMENT_PICTURE_BYTES,
): KeptPicture[] {
    const kept: KeptPicture[] = [];
    let left = room;
    for (const picture of pictures) {
        if (picture.bytes.length > left) continue;
        left -= picture.bytes.length;
        kept.push(picture);
    }
    return kept;
}

/** Keep the pictures of `copy`, made at `at`, in place of the copy before. Where
 *  they cannot be written the copy before goes all the same: nothing names it any
 *  more. */
export async function keepCopy(
    copy: string,
    at: number,
    pictures: readonly KeptPicture[],
): Promise<void> {
    try {
        await replaceBy(at, (store) => store.put(picturesToKeep(pictures), [at, copy]));
    } catch (e: unknown) {
        await forgetCopies(at);
        throw e;
    }
}

/** A copy made at `at` has nothing to keep: the one before is replaced. */
export async function forgetCopies(at: number): Promise<void> {
    if (await exists()) await replaceBy(at);
}

/** Forget `copy` and no other: its document has a password now (#446). */
export async function forgetCopy(copy: string): Promise<void> {
    if (!(await exists())) return;
    await inStore('readwrite', async (store) => {
        for (const key of await copyKeys(store)) if (key[1] === copy) store.delete(key);
    });
}

/** Forget a copy that is too old. */
export async function forgetOldCopies(now: number): Promise<void> {
    if (!(await exists())) return;
    await inStore('readwrite', async (store) => {
        for (const key of await copyKeys(store)) if (isOld(key, now)) store.delete(key);
    });
}

/** The pictures of `copy`, if they are (still) here. */
export async function keptPictures(
    copy: string,
    now: number,
): Promise<KeptPicture[] | undefined> {
    if (!(await exists())) return undefined;
    return inStore('readonly', async (store) => {
        const key = (await copyKeys(store)).find((k) => k[1] === copy && !isOld(k, now));
        return key && done<KeptPicture[] | undefined>(store.get(key));
    });
}

/** The page that copies holds this until the copy is written; whoever pastes
 *  that copy meanwhile waits. */
export async function whileWriting(copy: string, written: Promise<unknown>): Promise<void> {
    await navigator.locks?.request(lockOf(copy), () => written);
}

export async function writtenCopy(copy: string): Promise<void> {
    const signal = AbortSignal.timeout(WRITING_MS);
    await navigator.locks
        ?.request(lockOf(copy), { mode: 'shared', signal }, () => undefined)
        .catch(() => undefined);
}

const lockOf = (copy: string): string => `nge-copy.${copy}`;

/** A clock that was set back must not keep a copy for ever. */
const isOld = ([at]: CopyKey, now: number): boolean => Math.abs(now - at) > COPY_LIFE_MS;

/** Two tabs may write at the same time: the later copy stays. */
async function replaceBy(at: number, put?: (store: IDBObjectStore) => void): Promise<void> {
    await inStore('readwrite', async (store) => {
        const later = (await copyKeys(store)).some(([t]) => t > at && t - at < AT_ONCE_MS);
        if (later) return;
        store.clear();
        put?.(store);
    });
}

const copyKeys = (store: IDBObjectStore): Promise<CopyKey[]> =>
    done(store.getAllKeys() as unknown as IDBRequest<CopyKey[]>);

function done<T>(request: IDBRequest<T>): Promise<T> {
    return new Promise((resolve, reject) => {
        request.onsuccess = () => resolve(request.result);
        request.onerror = () => reject(request.error);
    });
}

/** Most people never copy that much: no database is made for looking. */
async function exists(): Promise<boolean> {
    if (typeof indexedDB.databases !== 'function') return true;
    return (await indexedDB.databases()).some((db) => db.name === DB);
}

/** `work` in one transaction; back when it is written. */
async function inStore<T>(
    mode: IDBTransactionMode,
    work: (store: IDBObjectStore) => Promise<T>,
): Promise<T> {
    const open = indexedDB.open(DB, 1);
    open.onupgradeneeded = () => open.result.createObjectStore(STORE);
    const db = await done(open);
    try {
        const tx = db.transaction(STORE, mode);
        const written = new Promise<void>((resolve, reject) => {
            tx.oncomplete = () => resolve();
            tx.onabort = () => reject(tx.error ?? new Error('the copy was not written'));
        });
        const result = await work(tx.objectStore(STORE));
        await written;
        return result;
    } finally {
        db.close();
    }
}
