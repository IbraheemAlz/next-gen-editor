import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { reviewRows, setTracking } from './helpers/review';

/* Issue #383 — the same word put in twice within a second makes two changes
 * that are alike. Each keeps its own card: two quick clicks, before the pane
 * has heard of the first decision, decide both. */

/** `one two` with ` new` typed behind each word, all in one go. */
async function typeTwice(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const send = (command: unknown): Promise<any> => (window as any).__dispatch(command);
        const at = (offset: number) => ({
            path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
            offset,
        });
        const place = (offset: number) => ({
            type: 'SET_SELECTION',
            range: { start: at(offset), end: at(offset) },
            caret: at(offset),
        });
        const text = { type: 'INSERT_TEXT', at: undefined, text: ' new' };
        await Promise.all([place(7), text, place(3), text].map(send));
    });
    await settle(page);
}

for (const what of ['Accept', 'Reject'] as const) {
    test(`${what} on two changes that are alike, faster than the pane (#383)`, async ({ page }) => {
        await boot(page);
        await page.keyboard.press('Control+a');
        await page.keyboard.type('one two');
        await settle(page);
        await setTracking(page, true);
        await typeTwice(page);
        const rows = reviewRows(page);
        await expect(rows).toHaveCount(2);
        const buttons = rows.getByRole('button', { name: `${what} revision` });
        await buttons.evaluateAll((all) => all.forEach((b) => (b as HTMLElement).click()));
        await expect(rows).toHaveCount(0);
        expect(await documentText(page)).toBe(what === 'Accept' ? 'one new two new' : 'one two');
    });
}
