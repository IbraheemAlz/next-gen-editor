/* Issue #837 - the pictures of the last large copy, against `fake-indexeddb`. */
import { IDBFactory, IDBObjectStore } from 'fake-indexeddb';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
    COPY_LIFE_MS,
    forgetCopies,
    forgetCopy,
    forgetOldCopies,
    keepCopy,
    keptPictures,
    picturesToKeep,
    whileWriting,
    writtenCopy,
    type KeptPicture,
} from './copy-store';

const picture = (key: string, ...bytes: number[]): KeptPicture => ({
    key,
    fingerprint: `fp-${key}`,
    type: 'image/png',
    bytes: new Uint8Array(bytes),
});
const NOW = Date.UTC(2026, 11, 24, 12);
const names = async (): Promise<Array<string | undefined>> =>
    (await indexedDB.databases()).map((db) => db.name);

beforeEach(() => {
    vi.stubGlobal('indexedDB', new IDBFactory());
});
afterEach(() => {
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
});

describe('the kept copy', () => {
    it('comes back by its name, whole', async () => {
        const pictures = [picture('a', 1, 2), picture('b', 3)];
        await keepCopy('one', NOW, pictures);
        expect(await keptPictures('one', NOW + 1000)).toEqual(pictures);
        expect(await keptPictures('two', NOW + 1000)).toBeUndefined();
    });

    it('is replaced by the next one, a small one too', async () => {
        await keepCopy('one', NOW, [picture('a', 1)]);
        await keepCopy('two', NOW + 1000, [picture('b', 2)]);
        expect(await keptPictures('one', NOW + 1000)).toBeUndefined();
        expect(await keptPictures('two', NOW + 1000)).toHaveLength(1);
        await forgetCopies(NOW + 2000);
        expect(await keptPictures('two', NOW + 2000)).toBeUndefined();
    });

    it('goes when its document gets a password, one from elsewhere stays (#446)', async () => {
        await forgetCopy('one');
        expect(await names(), 'nothing is made for that').toEqual([]);
        await keepCopy('one', NOW, [picture('a', 1)]);
        await forgetCopy('two');
        expect(await keptPictures('one', NOW)).toHaveLength(1);
        await forgetCopy('one');
        expect(await keptPictures('one', NOW)).toBeUndefined();
    });

    it('is not replaced by an older one that was written later', async () => {
        await keepCopy('later', NOW + 500, [picture('b', 2)]);
        await keepCopy('earlier', NOW, [picture('a', 1)]);
        await forgetCopies(NOW + 100);
        expect(await keptPictures('later', NOW + 1000)).toHaveLength(1);
        expect(await keptPictures('earlier', NOW + 1000)).toBeUndefined();
    });

    it('is gone after a day, also when the clock was set back', async () => {
        await keepCopy('one', NOW, [picture('a', 1)]);
        expect(await keptPictures('one', NOW + COPY_LIFE_MS)).toHaveLength(1);
        expect(await keptPictures('one', NOW + COPY_LIFE_MS + 1)).toBeUndefined();
        await forgetOldCopies(NOW + COPY_LIFE_MS);
        expect(await keptPictures('one', NOW)).toHaveLength(1);
        await forgetOldCopies(NOW + COPY_LIFE_MS + 1);
        expect(await keptPictures('one', NOW)).toBeUndefined();

        await keepCopy('ahead', NOW, [picture('a', 1)]);
        await forgetOldCopies(NOW - COPY_LIFE_MS - 1);
        expect(await keptPictures('ahead', NOW)).toBeUndefined();
        /* And a copy from "later" does not stand in the way of a new one. */
        await keepCopy('ahead', NOW, [picture('a', 1)]);
        await keepCopy('now', NOW - 3_600_000, [picture('b', 2)]);
        expect(await keptPictures('now', NOW - 3_600_000)).toHaveLength(1);
    });

    it('leaves nothing of the copy before when it cannot be written', async () => {
        await keepCopy('one', NOW, [picture('a', 1)]);
        vi.spyOn(IDBObjectStore.prototype, 'put').mockImplementation(() => {
            throw new DOMException('full', 'QuotaExceededError');
        });
        await expect(keepCopy('two', NOW + 1000, [picture('b', 2)])).rejects.toThrow('full');
        expect(await keptPictures('one', NOW + 1000)).toBeUndefined();
        expect(await keptPictures('two', NOW + 1000)).toBeUndefined();
    });

    it('makes no database for looking', async () => {
        await forgetCopies(NOW);
        await forgetOldCopies(NOW);
        expect(await keptPictures('one', NOW)).toBeUndefined();
        expect(await names()).toEqual([]);
        await keepCopy('one', NOW, [picture('a', 1)]);
        expect(await names()).toEqual(['nge-clipboard']);
    });
});

describe('picturesToKeep', () => {
    it('takes whole pictures in their order, as long as they fit', () => {
        const [a, b, c] = [picture('a', 1, 2, 3), picture('b', 1, 2, 3), picture('c', 1)];
        expect(picturesToKeep([a, b, c], 4).map((p) => p.key)).toEqual(['a', 'c']);
        expect(picturesToKeep([a, b, c], 7)).toHaveLength(3);
        expect(picturesToKeep([a, b, c])).toHaveLength(3);
    });
});

describe('a paste while the copy is still being written', () => {
    /** Web Locks as far as they are used here: one holder, waiters behind it. */
    const locks = () => {
        const held = new Map<string, Promise<unknown>>();
        return {
            request(name: string, ...rest: unknown[]): Promise<unknown> {
                const work = rest.pop() as () => unknown;
                const options = (rest[0] ?? {}) as { mode?: string; signal?: AbortSignal };
                const before = held.get(name) ?? Promise.resolve();
                const turn = before.then(work);
                if (options.mode !== 'shared') held.set(name, turn);
                const { signal } = options;
                if (!signal) return turn;
                const aborted = new Promise((_, reject) => {
                    signal.addEventListener('abort', () => reject(signal.reason));
                });
                return Promise.race([turn, aborted]);
            },
        };
    };

    it('waits for this copy only', async () => {
        vi.stubGlobal('navigator', { locks: locks() });
        let done = (): void => undefined;
        void whileWriting('one', new Promise<void>((resolve) => (done = resolve)));
        const order: string[] = [];
        const waiting = writtenCopy('one').then(() => order.push('one'));
        await writtenCopy('two').then(() => order.push('two'));
        order.push('written');
        done();
        await waiting;
        expect(order).toEqual(['two', 'written', 'one']);
    });

    it('does not wait for ever', async () => {
        vi.stubGlobal('navigator', { locks: locks() });
        const late = new AbortController();
        const timeout = vi.spyOn(AbortSignal, 'timeout').mockReturnValue(late.signal);
        void whileWriting('one', new Promise(() => undefined));
        const waiting = writtenCopy('one');
        late.abort('late');
        await expect(waiting).resolves.toBeUndefined();
        expect(timeout).toHaveBeenCalledWith(10_000);
    });

    it('goes on where the browser has no locks', async () => {
        vi.stubGlobal('navigator', {});
        await expect(writtenCopy('one')).resolves.toBeUndefined();
    });
});
