import 'fake-indexeddb/auto';
import { describe, expect, it } from 'vitest';
import {
    browserRecentStore,
    createRecentFiles,
    readRecent,
    RECENT_FILES,
    shortWhen,
    type RecentFile,
    type RecentHandle,
    type RecentStore,
} from './recentFiles';
import type { DiskFile } from './saveFlow';

/** A file at a place of the disk; two handles to one place are one file. */
function handleAt(path: string, more: Partial<RecentHandle> = {}): RecentHandle {
    const name = path.split('/').at(-1)!;
    return {
        name,
        createWritable: () => Promise.reject(new Error('not here')),
        getFile: () => Promise.resolve({ name } as File),
        isSameEntry: (other) => Promise.resolve((other as unknown as { path: string }).path === path),
        path,
        ...more,
    } as RecentHandle;
}

function memory(): RecentStore & { rows: RecentFile[] } {
    const store = {
        rows: [] as RecentFile[],
        /* Other objects each time, as from a database. */
        read: () => Promise.resolve(store.rows.map((row) => ({ ...row }))),
        change: (put: readonly RecentFile[], drop: readonly string[]) => {
            store.rows = [...store.rows.filter((row) => !drop.includes(row.id)), ...put];
            return Promise.resolve();
        },
    };
    return store;
}

function list(store: RecentStore = memory()) {
    let clock = 0;
    const recent = createRecentFiles(store, () => (clock += 1));
    return { recent, names: () => recent.files().map((file) => file.name) };
}

describe('the list of recent files (issue #1188)', () => {
    it('has the file opened last at the top, each file once', async () => {
        const { recent, names } = list();
        for (const path of ['/a/One.docx', '/a/Two.docx', '/b/One.docx', '/a/One.docx']) {
            await recent.add(handleAt(path));
        }
        expect(names()).toEqual(['One.docx', 'One.docx', 'Two.docx']);
        const at = recent.files().map((file) => (file.handle as unknown as { path: string }).path);
        expect(at).toEqual(['/a/One.docx', '/b/One.docx', '/a/Two.docx']);
    });

    it('keeps the last ten', async () => {
        const store = memory();
        const { recent, names } = list(store);
        for (let n = 1; n <= RECENT_FILES + 2; n += 1) await recent.add(handleAt(`/${n}.docx`));
        expect(names()).toEqual(
            ['12', '11', '10', '9', '8', '7', '6', '5', '4', '3'].map((n) => `${n}.docx`),
        );
        expect(store.rows).toHaveLength(RECENT_FILES);
    });

    it('takes a file off, forgets one and is cleared, for the other tabs too', async () => {
        const store = memory();
        const { recent, names } = list(store);
        const other = list(store);
        for (const path of ['/1.docx', '/2.docx', '/3.docx']) await recent.add(handleAt(path));
        await other.recent.refresh();
        await recent.remove(recent.files()[1]!);
        expect(names()).toEqual(['3.docx', '1.docx']);
        await recent.forget(handleAt('/3.docx'));
        expect(names()).toEqual(['1.docx']);
        await other.recent.refresh();
        expect(other.names()).toEqual(['1.docx']);
        await recent.clear();
        expect(names()).toEqual([]);
        expect(store.rows).toEqual([]);
    });

    it('keeps the object of a file that stays, so that its row stays', async () => {
        const { recent } = list();
        for (const path of ['/1.docx', '/2.docx', '/3.docx']) await recent.add(handleAt(path));
        const [newest, , oldest] = recent.files();
        await recent.remove(recent.files()[1]!);
        await recent.refresh();
        expect(recent.files()[0]).toBe(newest);
        expect(recent.files()[1]).toBe(oldest);
    });

    it('does what was asked in its order, though each step takes time', async () => {
        const { recent, names } = list();
        void recent.add(handleAt('/1.docx'));
        void recent.clear();
        void recent.add(handleAt('/2.docx'));
        await recent.refresh();
        expect(names()).toEqual(['2.docx']);
    });

    it('is empty, and nothing fails, where the browser keeps nothing', async () => {
        const closed = () => Promise.reject(new DOMException('no', 'SecurityError'));
        const { recent, names } = list({ read: closed, change: closed });
        await recent.refresh();
        await recent.add(handleAt('/1.docx'));
        await recent.clear();
        expect(names()).toEqual([]);
    });

    it('lists no file it could not open again', async () => {
        const { recent, names } = list();
        await recent.add({ name: 'x.docx', createWritable: () => Promise.reject(new Error()) } as DiskFile);
        expect(names()).toEqual([]);
    });
});

describe('the browser’s store', () => {
    const row = (id: string, at: number) =>
        ({ id, name: `${id}.docx`, at, handle: { name: `${id}.docx` } }) as unknown as RecentFile;
    const ids = async () => (await browserRecentStore().read()).map((file) => file.id).sort();

    it('makes a change as a whole, or not at all', async () => {
        const store = browserRecentStore();
        await store.change([row('a', 1), row('b', 2)], []);
        await store.change([row('c', 3)], ['a']);
        expect(await ids()).toEqual(['b', 'c']);
        /* What the browser cannot keep: a function is one such thing. */
        const no = { ...row('d', 4), handle: handleAt('/d.docx') };
        await expect(store.change([no], ['b'])).rejects.toThrow();
        expect(await ids()).toEqual(['b', 'c']);
    });
});

describe('opening one again', () => {
    const file = { name: 'Report.docx' } as File;
    const failing = (name: string) => () => Promise.reject(new DOMException('no', name));
    const asking = (answer: PermissionState, known: PermissionState = 'prompt') => {
        const asked: string[] = [];
        const permission = {
            queryPermission: () => Promise.resolve(known),
            requestPermission: ({ mode }: { mode: string }) => {
                asked.push(mode);
                return Promise.resolve(answer);
            },
            getFile: () => Promise.resolve(file),
        };
        return { asked, handle: handleAt('/Report.docx', permission) };
    };

    it('asks to read it, once, and only when that is not allowed yet', async () => {
        const first = asking('granted');
        expect(await readRecent(first.handle)).toBe(file);
        expect(first.asked).toEqual(['read']);
        const again = asking('granted', 'granted');
        expect(await readRecent(again.handle)).toBe(file);
        expect(again.asked).toEqual([]);
    });

    it('says why there is no file', async () => {
        expect(await readRecent(asking('denied').handle)).toBe('refused');
        expect(await readRecent(asking('prompt').handle)).toBe('refused');
        const at = (name: string) => readRecent(handleAt('/x.docx', { getFile: failing(name) }));
        expect(await at('NotFoundError')).toBe('gone');
        expect(await at('NotAllowedError')).toBe('refused');
        expect(await at('NotReadableError')).toBe('unreadable');
    });
});

describe('shortWhen', () => {
    const noon = new Date(2026, 11, 24, 12, 0).getTime();
    it('says the time of today, else the day', () => {
        const at = (...when: [number, number, number, number, number]) =>
            shortWhen(new Date(...when).getTime(), noon, 'en-US').replace(/\s/g, ' ');
        expect(at(2026, 11, 24, 9, 5)).toBe('9:05 AM');
        expect(at(2026, 11, 23, 9, 5)).toBe('Dec 23');
        expect(at(2025, 11, 31, 9, 5)).toBe('Dec 31, 2025');
    });
});
