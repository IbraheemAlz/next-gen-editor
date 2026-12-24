/**
 * recentFiles — what File > Recent files lists (issue #1188): the last files that
 * were opened or saved here, in this browser. Kept is the browser's own handle
 * to a file, its name and the time, in a database of its own; nothing of what
 * the file says. A handle is no permission: the browser asks when a file is
 * opened again.
 *
 * Only Chrome and Edge hand out handles; elsewhere there is no list.
 */
import { createSignal, type Accessor } from 'solid-js';
import type { DiskFile } from './saveFlow';

/** What this needs of the browser's `FileSystemFileHandle`. */
export type RecentHandle = Omit<DiskFile, 'getFile'> & {
    getFile(): Promise<File>;
    isSameEntry?(other: RecentHandle): Promise<boolean>;
    queryPermission?(wanted: { mode: 'read' }): Promise<PermissionState>;
    requestPermission?(wanted: { mode: 'read' }): Promise<PermissionState>;
};

export interface RecentFile {
    readonly id: string;
    readonly name: string;
    /** When it was opened or saved last, ms since the epoch. */
    readonly at: number;
    readonly handle: RecentHandle;
}

/** So many are kept. */
export const RECENT_FILES = 10;

/** Where the list is kept; both reject where the browser keeps nothing. */
export interface RecentStore {
    read(): Promise<RecentFile[]>;
    /** In one step, or not at all. */
    change(put: readonly RecentFile[], drop: readonly string[]): Promise<void>;
}

export interface RecentFiles {
    /** Newest first. */
    readonly files: Accessor<readonly RecentFile[]>;
    /** Read it again: another tab has the same list. */
    refresh(): Promise<void>;
    /** This file was opened or saved just now. */
    add(file: DiskFile): Promise<void>;
    /** This file is not to be listed. */
    forget(file: DiskFile): Promise<void>;
    remove(file: RecentFile): Promise<void>;
    clear(): Promise<void>;
}

const newestFirst = (files: readonly RecentFile[]): RecentFile[] =>
    files.toSorted((a, b) => b.at - a.at);

const isHandle = (file: DiskFile): file is RecentHandle =>
    typeof (file as Partial<RecentHandle>).getFile === 'function';

async function sameFile(a: RecentHandle, b: RecentHandle): Promise<boolean> {
    try {
        return a === b || (await a.isSameEntry?.(b)) === true;
    } catch {
        return false;
    }
}

export function createRecentFiles(
    store: RecentStore,
    now: () => number = Date.now,
): RecentFiles {
    const [files, setFiles] = createSignal<readonly RecentFile[]>([]);

    /** What stays of the list, and what comes to it. */
    type Next = { readonly keep: readonly RecentFile[]; readonly put?: RecentFile };
    let last: Promise<void> = Promise.resolve();
    const change = (next: (known: readonly RecentFile[]) => Next | Promise<Next>): Promise<void> =>
        (last = last.then(async () => {
            try {
                /* The same objects as long as they are listed: a list on the
                   screen keeps its rows, and the row that has the keys. */
                const shown = new Map(files().map((file) => [file.id, file]));
                const stored = (await store.read()).map((file) => shown.get(file.id) ?? file);
                const known = newestFirst(stored);
                const { keep, put } = await next(known);
                const drop = known.filter((file) => !keep.includes(file)).map((file) => file.id);
                if (put !== undefined || drop.length > 0) {
                    await store.change(put === undefined ? [] : [put], drop);
                }
                setFiles(put === undefined ? keep : [put, ...keep]);
            } catch {
                /* This browser keeps nothing here, or not this file. */
            }
        }));

    const others = async (known: readonly RecentFile[], file: RecentHandle) => {
        const same = await Promise.all(known.map((k) => sameFile(k.handle, file)));
        return known.filter((_, i) => same[i] === false);
    };

    return {
        files,
        refresh: () => change((known) => ({ keep: known })),
        add: async (file) => {
            if (!isHandle(file)) return;
            await change(async (known) => ({
                put: { id: crypto.randomUUID(), name: file.name, at: now(), handle: file },
                keep: (await others(known, file)).slice(0, RECENT_FILES - 1),
            }));
        },
        forget: async (file) => {
            if (isHandle(file)) await change(async (known) => ({ keep: await others(known, file) }));
        },
        remove: (gone) => change((known) => ({ keep: known.filter((file) => file.id !== gone.id) })),
        clear: () => change(() => ({ keep: [] })),
    };
}

/** The file as it is now, or why there is none: the user did not let the
 *  browser read it, it is not where it was, or neither is known. Call it right
 *  behind the click: later the browser does not ask. */
export async function readRecent(
    handle: RecentHandle,
): Promise<File | 'refused' | 'gone' | 'unreadable'> {
    const wanted = { mode: 'read' } as const;
    try {
        const known = await handle.queryPermission?.(wanted);
        if (known !== undefined && known !== 'granted') {
            if ((await handle.requestPermission?.(wanted)) !== 'granted') return 'refused';
        }
        return await handle.getFile();
    } catch (e) {
        switch (e instanceof Error ? e.name : '') {
            case 'NotFoundError':
                return 'gone';
            case 'NotAllowedError':
            case 'SecurityError':
                return 'refused';
            default:
                return 'unreadable';
        }
    }
}

/** When that was, as short as it can be said: the time of today, else the day. */
export function shortWhen(at: number, now: number, locale: string | undefined): string {
    const then = new Date(at);
    const today = new Date(now);
    if (then.toDateString() === today.toDateString()) {
        return then.toLocaleTimeString(locale, { hour: 'numeric', minute: '2-digit' });
    }
    return then.toLocaleDateString(locale, {
        day: 'numeric',
        month: 'short',
        ...(then.getFullYear() === today.getFullYear() ? {} : { year: 'numeric' }),
    });
}

const DATABASE = 'nge-recent-files';
const FILES = 'files';

/** The browser's own store: it can keep a handle, which no text could say. */
export function browserRecentStore(): RecentStore {
    const open = (): Promise<IDBDatabase> =>
        new Promise((resolve, reject) => {
            const asked = indexedDB.open(DATABASE, 1);
            asked.onupgradeneeded = () => asked.result.createObjectStore(FILES, { keyPath: 'id' });
            asked.onsuccess = () => resolve(asked.result);
            asked.onerror = () => reject(asked.error);
        });
    /** One transaction: what `work` asked for is done, or nothing is. */
    const inStore = async <T>(
        mode: IDBTransactionMode,
        work: (files: IDBObjectStore) => IDBRequest<T> | undefined,
    ): Promise<T | undefined> => {
        const db = await open();
        try {
            return await new Promise((resolve, reject) => {
                const step = db.transaction(FILES, mode);
                step.onabort = () => reject(step.error);
                try {
                    const asked = work(step.objectStore(FILES));
                    step.oncomplete = () => resolve(asked?.result);
                } catch (e) {
                    /* It cannot be kept: no part of the change is made. */
                    reject(e);
                    step.abort();
                }
            });
        } finally {
            db.close();
        }
    };
    return {
        read: async () => (await inStore<RecentFile[]>('readonly', (files) => files.getAll())) ?? [],
        change: async (put, drop) => {
            await inStore('readwrite', (files) => {
                for (const file of put) files.put(file);
                for (const id of drop) files.delete(id);
                return undefined;
            });
        },
    };
}
