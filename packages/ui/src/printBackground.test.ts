import { beforeEach, describe, expect, it, vi } from 'vitest';

/** A browser's store, and the module as a page that starts finds it. */
const store = new Map<string, string>();
const started = async () => {
    vi.resetModules();
    return import('./printBackground');
};

describe('print background colours (issue #937)', () => {
    beforeEach(() => {
        store.clear();
        vi.stubGlobal('localStorage', {
            getItem: (key: string) => store.get(key) ?? null,
            setItem: (key: string, value: string) => void store.set(key, value),
            removeItem: (key: string) => void store.delete(key),
        });
    });

    it('is off until the user chooses, whatever the storage holds', async () => {
        const { printsBackground, readPrintBackground } = await started();
        expect(printsBackground()).toBe(false);
        expect(readPrintBackground(null)).toBe(false);
        expect(readPrintBackground('true')).toBe(false);
        expect(readPrintBackground('on')).toBe(true);
    });

    it('is kept for the next visit, and forgotten when it is off again', async () => {
        const first = await started();
        first.choosePrintBackground(true);
        expect(first.printsBackground()).toBe(true);
        expect((await started()).printsBackground()).toBe(true);
        first.choosePrintBackground(false);
        expect(store.size).toBe(0);
        expect((await started()).printsBackground()).toBe(false);
    });

    it('holds for this page where the browser keeps nothing', async () => {
        vi.stubGlobal('localStorage', undefined);
        const { choosePrintBackground, printsBackground } = await started();
        choosePrintBackground(true);
        expect(printsBackground()).toBe(true);
    });
});
