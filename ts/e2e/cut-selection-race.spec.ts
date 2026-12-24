import { test, expect, type Page } from '@playwright/test';
import { burst, documentText } from './helpers/editor';
import { expectNoMessage } from './helpers/messages';

/* Issue #650 - the asynchronous cut deletes what it COPIED.
 *
 * On a clipboard-prefetch cache miss, Ctrl+X runs `cut()`: copy the
 * selection (GET_SELECTION_AS_CLIPBOARD), AWAIT the system clipboard write,
 * then delete. The delete used to be DELETE_AT_CARET, i.e. whatever the
 * engine had selected once the write resolved: a click made during the
 * write collapsed the selection first, so the cut removed the character
 * before the click and left the copied text in the document. Now the delete
 * is planned from what was posted meanwhile, and a selection that only
 * moved gets a DELETE_RANGE of exactly the copied range.
 *
 * The prefetch is off (`?clipboardPrefetch=0`, the async path) and the
 * clipboard write is stubbed to take 300 ms, so the click of the burst
 * reaches the worker (pointer.ts posts PLACE_CARET_AT_POINT synchronously)
 * long before the delete. The cut and the click go through the shell's
 * real `HiddenInput` cut handler and `pointer.ts`, in ONE synchronous burst. */

const SLOW_CLIPBOARD_INIT = (): void => {
    (window as any).__clipboardWrites = [];
    const slowWrite = async (text: string): Promise<void> => {
        await new Promise((r) => setTimeout(r, 300));
        (window as any).__clipboardWrites.push(text);
    };
    Object.defineProperty(navigator.clipboard, 'write', {
        value: async (items: ClipboardItem[]) =>
            slowWrite(await (await items[0]!.getType('text/plain')).text()),
        configurable: true,
    });
    Object.defineProperty(navigator.clipboard, 'writeText', {
        value: slowWrite,
        configurable: true,
    });
};

const LINE = 'alpha bravo charlie';

async function seedLine(page: Page): Promise<void> {
    /* Setup only: one known paragraph, then "bravo" selected. */
    await page.evaluate(async (line) => {
        const dispatch = (window as any).__dispatch;
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: line });
    }, LINE);
    expect(await documentText(page)).toBe(LINE);
    await page.evaluate(async (start) => {
        const pos = (offset: number) => ({ path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset });
        await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: pos(start), end: pos(start + 5) },
            caret: pos(start + 5),
        });
    }, LINE.indexOf('bravo'));
}

test('a click during the clipboard write: the cut removes the copied text, not the clicked one', async ({
    page,
}) => {
    await page.addInitScript(SLOW_CLIPBOARD_INIT);
    await page.goto('/?clipboardPrefetch=0');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 30_000,
    });
    await expect(page.locator('textarea[data-nge-hidden-input]')).toHaveAttribute(
        'data-clipboard-prefetch',
        'off',
    );
    await seedLine(page);

    /* Ctrl+X, then a click far right of the line (the caret lands at the
       end of "charlie") while the clipboard write is still pending. */
    await burst(page, ['CUT', { pointerdown: { x: 600, y: 110 } }, { pointerup: true }]);

    await expect
        .poll(() => page.evaluate(() => (window as any).__clipboardWrites as string[]), {
            timeout: 10_000,
        })
        .toEqual(['bravo']);
    /* Exactly the copied word is gone; "charlie", where the click put the
       caret, is whole. The old delete-at-caret left "alpha bravo charli". */
    await expect.poll(() => documentText(page), { timeout: 10_000 }).toBe('alpha  charlie');
    await expectNoMessage(page.locator('.ui-error-banner[role="alert"]'));
});
