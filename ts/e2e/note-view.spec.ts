/* Issue #133 - a double click on the number of a note leads to the note at the
 * foot of the page, one on the note's own number back to the text. The window
 * shows neither end from the other, so the view goes along, as it does with
 * Ctrl+F8 (`note-navigation.spec.ts`). A double click on a word is in view: the
 * page stands still. */
import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, settle, viewAtRest, viewportScroll } from './helpers/editor';

test.use({ viewport: { width: 1280, height: 640 } });

const inNote = (page: Page) => page.getByRole('button', { name: 'Close footnote editing' });

/** The caret, which has to be in the window. */
async function caretInView(page: Page, what: string) {
    await viewAtRest(page);
    const view = (await page.locator('.editor-viewport').boundingBox())!;
    const caret = (await page.locator('.caret').boundingBox())!;
    expect(caret.y, what).toBeGreaterThanOrEqual(view.y);
    expect(caret.y + caret.height, what).toBeLessThanOrEqual(view.y + view.height);
    return caret;
}

/* The caret stands behind the number: to its right, in Arabic to its left. */
for (const [language, word, note, towardsNumber] of [
    ['English', 'one', 'note', -3],
    ['Arabic', 'واحد', 'حاشية', 4],
] as const) {
    test(`${language}: the view follows a double click on the number of a note`, async ({ page }) => {
        test.setTimeout(60_000);
        await boot(page);
        await page.keyboard.press('Control+a');
        await page.keyboard.type(word);
        await (await ribbonTool(page, 'References', 'Insert footnote')).click();
        await expect(inNote(page)).toBeVisible();
        await page.keyboard.type(note);
        await page.keyboard.press('Escape');
        await expect(inNote(page)).toHaveCount(0);

        const number = await caretInView(page, 'behind the number');
        const top = (await viewportScroll(page)).scrollTop;
        await page.mouse.dblclick(number.x + towardsNumber, number.y + number.height / 2);
        await expect(inNote(page)).toBeVisible();
        await caretInView(page, 'in the note');
        const down = (await viewportScroll(page)).scrollTop;
        expect(down).toBeGreaterThan(top + 100);

        /* A word of the note: it is in view, and stays where it is. */
        await page.keyboard.press('End');
        const end = await caretInView(page, 'behind the note');
        await page.mouse.dblclick(end.x + 4 * Math.sign(towardsNumber), end.y + end.height / 2);
        await expect(page.locator('.selection-rect')).toHaveCount(1);
        await viewAtRest(page);
        expect((await viewportScroll(page)).scrollTop).toBe(down);

        /* The note's own number is between its start and the next place. The
           caret is drawn right of its place, in Arabic left of it. */
        const arabic = language === 'Arabic';
        await page.keyboard.press('Home');
        const start = await caretInView(page, "in front of the note's number");
        await page.keyboard.press(arabic ? 'ArrowLeft' : 'ArrowRight');
        const next = await caretInView(page, "behind the note's number");
        const middle = (start.x + next.x) / 2 + (arabic ? start.width : 0);
        await page.mouse.dblclick(middle, start.y + start.height / 2);
        await expect(inNote(page)).toHaveCount(0);
        await settle(page);
        await caretInView(page, 'behind the number again');
        expect((await viewportScroll(page)).scrollTop).toBeLessThan(down - 100);
    });
}
