import { test, expect, type Page } from '@playwright/test';
import {
    arabic,
    heading,
    item,
    link,
    openBody,
    para,
    reopens,
    run,
    said,
    table,
} from './helpers/combo';
import { boot } from './helpers/editor';
import { decideAll, setTracking } from './helpers/review';

/* Every test opens its document several times and saves it after each step. */
test.describe.configure({ timeout: 300_000 });

/* The combinations nobody thinks of: sessions of 40 words and keys drawn from a
 * seed, over a heading, a link, a list with levels, a right-to-left line and a
 * table. Whatever they did, Ctrl+Z all the way back is the document that was
 * opened and Ctrl+Y all the way on the one they left, the saved file says the
 * same, and in review mode Reject All is the first document again.
 *
 * Three seeds run every time. `COMBO_SEEDS=200 pnpm exec playwright test
 * combo-text-sessions` runs 200; a session that fails names its keys. */

const SEEDS = Number(process.env.COMBO_SEEDS ?? 3);
const KEYS = 40;

const DOCUMENT =
    heading('Annual report') +
    para(run('See ') + link('the figures') + run(' and ') + run('mind', '<w:b/><w:bCs/>') + run(' them.')) +
    item('Buy') +
    item('white bread', 1) +
    item('Sell') +
    arabic('النتائج جيدة جدا') +
    table(para('in the cell')) +
    para('The last line.');

/** What a hand does, and how often: of 100 keys so many are from this list. */
const HABITS: Array<[number, string[]]> = [
    [22, ['"alpha ', '"beta', '" gamma', '". ', '"x', '"كلمة ', '"12 ', '"one two ']],
    [10, ['Enter']],
    [13, ['Backspace', 'Backspace', 'Delete', 'Control+Backspace', 'Control+Delete']],
    [8, ['ArrowLeft', 'ArrowRight', 'Home', 'End', 'Control+ArrowLeft', 'Control+ArrowRight']],
    [10, ['ArrowUp', 'ArrowDown', 'ArrowDown', 'Control+Home', 'Control+End']],
    [8, ['Shift+ArrowLeft', 'Shift+ArrowRight', 'Shift+Home', 'Shift+End']],
    [6, ['Control+Shift+ArrowLeft', 'Control+Shift+ArrowRight', 'Shift+ArrowDown', 'Shift+ArrowUp']],
    [6, ['Control+b', 'Control+i', 'Control+u', 'Shift+F3', 'Control+Space']],
    [5, ['Control+e', 'Control+r', 'Control+m', 'Control+Shift+m', 'Control+q']],
    [6, ['Control+.', 'Control+/', 'Tab', 'Shift+Tab', 'Control+Alt+0', 'Control+Alt+1']],
    [6, ['Control+z', 'Control+z', 'Control+y']],
];

/** The keys of session `seed`, always the same ones (mulberry32). */
function drawn(seed: number): string[] {
    let state = seed;
    const below = (n: number): number => {
        state = (state + 0x6d2b79f5) | 0;
        let t = Math.imul(state ^ (state >>> 15), state | 1);
        t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
        return Math.floor((((t ^ (t >>> 14)) >>> 0) / 2 ** 32) * n);
    };
    return Array.from({ length: KEYS }, () => {
        let at = below(100);
        const [, keys] = HABITS.find(([share]) => (at -= share) < 0)!;
        return keys[below(keys.length)]!;
    });
}

const often = async (page: Page, key: string, times: number): Promise<void> => {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
};

for (let seed = 1; seed <= SEEDS; seed++) {
    for (const review of [false, true]) {
        test(`session ${seed}${review ? ' in review mode' : ''}`, async ({ page }) => {
            const keys = drawn(seed);
            await boot(page);
            await openBody(page, DOCUMENT);
            if (review) {
                await setTracking(page, true);
                await page.locator('textarea[data-nge-hidden-input]').focus();
            }
            const before = await said(page);
            for (const key of keys) {
                if (key.startsWith('"')) await page.keyboard.type(key.slice(1));
                else await page.keyboard.press(key);
            }
            const session = keys.join(' ');
            /* The last keys may have been Ctrl+Z: on to the newest state. */
            await often(page, 'Control+y', KEYS);
            const after = await said(page);
            await often(page, 'Control+z', KEYS);
            expect(await said(page), `undone: ${session}`).toEqual(before);
            await often(page, 'Control+y', KEYS);
            expect(await said(page), `done again: ${session}`).toEqual(after);
            await reopens(page);
            if (review) {
                await decideAll(page, 'Reject');
                expect(await said(page), `rejected: ${session}`).toEqual(before);
            }
        });
    }
}
