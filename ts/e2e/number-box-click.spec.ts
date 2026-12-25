import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { newDocument } from './helpers/files';

/* Found by walking: a click into the size box, 20 typed, Enter, and the text
 * was 1220 points high: the caret stood behind the 12. The click that enters
 * the box marks the number now.
 *
 * Headless Chrome drops the keys of a script in a number box with a list
 * (font-size-box.spec.ts), so the size box is asked what it has marked; the
 * indent takes its keys. */

const marked = (page: Page) => page.evaluate(() => getSelection()?.toString() ?? '');

/** A click behind the number, where the browser puts the caret at its end. */
const clickBehind = async (box: Locator) => {
    const { width, height } = (await box.boundingBox())!;
    await box.click({ position: { x: width * 0.6, y: height / 2 } });
};

test('a click into the size box marks the size', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    const box = page.getByLabel('Font size (pt)');
    const size = await box.inputValue();
    await clickBehind(box);
    expect(await marked(page)).toBe(size);
    /* In use: the caret goes where one clicks. */
    await clickBehind(box);
    expect(await marked(page)).toBe('');
    /* Left and entered again. */
    await page.keyboard.press('Escape');
    await clickBehind(box);
    expect(await marked(page)).toBe(size);
});

test('what is typed behind the click takes the place of an indent', async ({ page }) => {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('indented');
    await openTab(page, 'Layout');
    const box = page.getByLabel(/^Indent left/).first();
    for (const inches of ['0.5', '1']) {
        await clickBehind(box);
        await page.keyboard.type(inches);
        await page.keyboard.press('Enter');
        await settle(page);
        await expect(box).toHaveValue(inches);
    }
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
});
