/**
 * Issue #1307 — where the user's own font files are kept: a database of this
 * browser on this computer, apart from the event log (it holds no document, and
 * a new session does not clear it). Nothing of it is sent or logged.
 *
 * Two stores with one key: what a list says of a face, and its file, read when
 * the engine is to have it. The browser may refuse the database (blocked, full):
 * then every function rejects.
 */

/** One font file of the user's. */
export interface OwnFace {
    /** `own:<random>`: the engine's id of the face. It names nothing, so it may
     *  stand in a warning. */
    id: string;
    family: string;
    bold: boolean;
    italic: boolean;
    /** Bytes of the file. */
    size: number;
}

let opened: Promise<IDBDatabase> | undefined;

function open(): Promise<IDBDatabase> {
    if (opened) return opened;
    const asked = new Promise<IDBDatabase>((resolve, reject) => {
        const request = indexedDB.open('nge-fonts', 1);
        request.onupgradeneeded = () => {
            request.result.createObjectStore('faces', { keyPath: 'id' });
            request.result.createObjectStore('files');
        };
        request.onerror = () => reject(request.error);
        request.onsuccess = () => {
            const db = request.result;
            db.onversionchange = () => {
                db.close();
                opened = undefined;
            };
            resolve(db);
        };
    });
    opened = asked;
    asked.catch(() => {
        if (opened === asked) opened = undefined;
    });
    return asked;
}

async function within<T>(
    mode: IDBTransactionMode,
    work: (faces: IDBObjectStore, files: IDBObjectStore) => IDBRequest<T> | undefined,
): Promise<T | undefined> {
    const db = await open();
    return new Promise((resolve, reject) => {
        const tx = db.transaction(['faces', 'files'], mode);
        const asked = work(tx.objectStore('faces'), tx.objectStore('files'));
        tx.oncomplete = () => resolve(asked?.result);
        tx.onerror = () => reject(tx.error);
        tx.onabort = () => reject(tx.error);
    });
}

export const listOwnFaces = async (): Promise<OwnFace[]> =>
    (await within<OwnFace[]>('readonly', (faces) => faces.getAll())) ?? [];

export const readOwnFile = (id: string): Promise<Uint8Array | undefined> =>
    within<Uint8Array>('readonly', (_, files) => files.get(id));

/** Keeps `face`, in the place of the faces `instead`. */
export async function keepOwnFace(
    face: OwnFace,
    file: Uint8Array,
    instead: readonly string[],
): Promise<void> {
    await within('readwrite', (faces, files) => {
        for (const id of instead) {
            faces.delete(id);
            files.delete(id);
        }
        faces.put(face);
        files.put(file, face.id);
        return undefined;
    });
}

export async function dropOwnFaces(ids: readonly string[]): Promise<void> {
    await within('readwrite', (faces, files) => {
        for (const id of ids) {
            faces.delete(id);
            files.delete(id);
        }
        return undefined;
    });
}
