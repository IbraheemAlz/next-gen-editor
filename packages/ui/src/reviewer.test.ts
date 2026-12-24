import { beforeEach, describe, expect, it, vi } from 'vitest';

/* Issue #1169 - one name on everything the user writes in review, kept by the
 * browser. */

const kept = new Map<string, string>();
let toldElsewhere: (e: { key: string; newValue: string | null }) => void;

/** The module as a page that has just loaded has it. */
async function load() {
    vi.resetModules();
    return import('./reviewer');
}

beforeEach(() => {
    kept.clear();
    vi.stubGlobal('localStorage', {
        getItem: (key: string) => kept.get(key) ?? null,
        setItem: (key: string, value: string) => void kept.set(key, value),
        removeItem: (key: string) => void kept.delete(key),
    });
    vi.stubGlobal('window', {
        addEventListener: (_type: string, fn: typeof toldElsewhere) => {
            toldElsewhere = fn;
        },
    });
});

describe('the name of the reviewer', () => {
    it('is "You" until somebody gives one, which the next page has too', async () => {
        const page = await load();
        expect(page.signature()).toBe('You');
        page.nameReviewer('Reviewer A');
        expect(page.signature()).toBe('Reviewer A');
        expect((await load()).signature()).toBe('Reviewer A');
    });

    it('can be emptied in its box without signing with nothing', async () => {
        const page = await load();
        page.nameReviewer('Reviewer A');
        page.nameReviewer('  ');
        expect(page.reviewerName()).toBe('  ');
        expect(page.signature()).toBe('You');
        expect((await load()).reviewerName()).toBe('You');
    });

    it('signs without the blanks around it', async () => {
        const page = await load();
        page.nameReviewer(' Reviewer A ');
        expect(page.signature()).toBe('Reviewer A');
    });

    it('follows another tab', async () => {
        const page = await load();
        toldElsewhere({ key: 'nge.theme', newValue: 'dark' });
        expect(page.signature()).toBe('You');
        toldElsewhere({ key: 'nge.reviewer', newValue: 'Reviewer B' });
        expect(page.signature()).toBe('Reviewer B');
        toldElsewhere({ key: 'nge.reviewer', newValue: null });
        expect(page.signature()).toBe('You');
    });
});
