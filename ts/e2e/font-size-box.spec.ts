import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* Issue #838 — what the user types in the toolbar's font-size box stays there
 * until Enter applies it or Escape drops it. The box used to be bound to the
 * engine's value alone, so any reply that landed between two keystrokes put
 * the old size back: 28 stayed 24 (nothing applied), or 2, reply, 8 read 248.
 *
 * The reply is made to land at the bad moment on purpose (a SET_SELECTION to
 * where the caret already is, answered while the box is being edited), so the
 * specs do not depend on the machine's speed. The box is edited and committed
 * through the real element; `__dispatch` only produces that reply and reads
 * the engine's truth back. (Text goes in through the element's value + an
 * `input` event: headless Chrome drops synthesized key text into this
 * `<input type="number" list>`, see mark-format.spec.ts.) */

const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
const sizeBox = (page: Page): Locator => page.getByLabel('Font size (pt)');

const at = (idx: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx }] },
    offset,
});

/** One typed paragraph, an empty one below it, the caret in the empty one. */
async function twoParagraphs(page: Page): Promise<void> {
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('intro');
    await page.keyboard.press('Enter');
    await settle(page);
}

/** An engine reply that says what the box already knew: the caret is where it
 *  was, at the size it had. Resolves once the shell has handled it. */
async function engineReplies(page: Page): Promise<void> {
    await page.evaluate(async (caret) => {
        const evt = await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: caret, end: caret },
            caret,
        });
        if (evt.type !== 'SELECTION_CHANGED') throw new Error(evt.type);
        await new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(r)));
    }, at(1, 0));
}

/** Add `text` to what the focused box holds, as the next key would. */
async function typeOn(page: Page, text: string): Promise<void> {
    await sizeBox(page).evaluate((el: HTMLInputElement, text) => {
        el.focus();
        el.value += text;
        el.dispatchEvent(new InputEvent('input', { bubbles: true, data: text }));
    }, text);
}

/** The size of `[0, len)` of paragraph `idx` (moves the selection). */
async function sizeOf(page: Page, idx: number, len: number): Promise<number> {
    return page.evaluate(
        async ({ s, e }) => {
            const evt = await (window as any).__dispatch({
                type: 'SET_SELECTION',
                range: { start: s, end: e },
                caret: e,
            });
            return evt.attrs_at_caret.font_size as number;
        },
        { s: at(idx, 0), e: at(idx, len) },
    );
}

test('a reply that lands while a size is being typed does not replace it; Enter applies it', async ({
    page,
}) => {
    await boot(page);
    await twoParagraphs(page);
    const before = await sizeBox(page).inputValue();
    expect(before).not.toBe('28');

    await sizeBox(page).fill('28');
    await engineReplies(page);
    await expect(sizeBox(page), 'the typed size stays').toHaveValue('28');
    await sizeBox(page).press('Enter');
    await expect(input(page), 'Enter hands the focus back').toBeFocused();
    await page.keyboard.type('Gal');
    await settle(page);
    await expect(sizeBox(page)).toHaveValue('28');
    expect(await sizeOf(page, 1, 3), 'the text took the size').toBe(28);
    expect(await sizeOf(page, 0, 5), 'the first paragraph did not').toBe(Number(before));
});

test('a reply between two digits does not mix with them: 2, reply, 8 is 28', async ({ page }) => {
    await boot(page);
    await twoParagraphs(page);
    await sizeBox(page).fill('');
    await typeOn(page, '2');
    await engineReplies(page);
    await typeOn(page, '8');
    await expect(sizeBox(page)).toHaveValue('28');
    await sizeBox(page).press('Enter');
    await page.keyboard.type('Gal');
    await settle(page);
    expect(await sizeOf(page, 1, 3)).toBe(28);
});

test('Escape drops the typed size and goes back to the document', async ({ page }) => {
    await boot(page);
    await twoParagraphs(page);
    const before = await sizeBox(page).inputValue();
    await sizeBox(page).fill('40');
    await sizeBox(page).press('Escape');
    await expect(sizeBox(page), 'the size at the caret shows again').toHaveValue(before);
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('Gal');
    await settle(page);
    expect(await sizeOf(page, 1, 3), 'nothing was applied').toBe(Number(before));
});

test('a half size goes through: 10.5', async ({ page }) => {
    await boot(page);
    await twoParagraphs(page);
    await sizeBox(page).fill('10.5');
    await sizeBox(page).press('Enter');
    await page.keyboard.type('Gal');
    await settle(page);
    await expect(sizeBox(page)).toHaveValue('10.5');
    expect(await sizeOf(page, 1, 3)).toBe(10.5);
});
