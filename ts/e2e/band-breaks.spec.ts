import { expect, test, type Page } from '@playwright/test';
import { book, caretAt, clickPage, keys, oneStep, para, parts, start } from './helpers/combo-pages';
import { openTab, ribbonTool } from './helpers/editor';

/* Issue #1302 - with a header or footer open, Layout > Breaks has Page and
 * Column, as in Word for the web, and Ctrl+Enter works there: the text behind
 * the break goes on in the next line, no page begins. Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

/** The Breaks menu, open, and one of its entries. */
async function entry(page: Page, name: RegExp) {
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Insert break' }).click();
    return page.getByRole('menuitem', { name });
}

const text = { default: 'ab' };
for (const { area, y, band: mine } of [
    { area: 'header', y: 60, band: { headers: text } },
    { area: 'footer', y: 1000, band: { footers: text } },
]) {
    test(`an open ${area} takes a page and a column break, no section`, async ({ page }) => {
        await start(page, book([{ body: para('one'), ...mine }]));
        await clickPage(page, 0, 400, y, { double: true });
        const band = page.locator('.story-band');
        await expect(band).toHaveCount(1);

        const breaks: Array<[string, () => Promise<unknown>]> = [
            ['page', async () => (await entry(page, /^Page Break/)).click()],
            ['page', () => page.keyboard.press('Control+Enter')],
            ['column', async () => (await entry(page, /^Column Break/)).click()],
        ];
        for (const [kind, insert] of breaks) {
            await keys(page, 'Home', 'ArrowRight');
            await oneStep(page, insert, kind);
            const below = (await caretAt(page))!;
            await expect(band, `the ${area} is still open`).toHaveCount(1);
            await expect(page.locator('.editor-page[data-page-index]')).toHaveCount(1);
            const file = await parts(page);
            expect(file[`word/${area}1.xml`]).toContain(`<w:br w:type="${kind}"/>`);
            expect(file['word/document.xml']).not.toContain('<w:br');
            /* A footer grows upwards: the line above is where it is now. */
            await keys(page, 'ArrowLeft');
            const above = (await caretAt(page))!;
            expect([above.page, below.page]).toEqual([0, 0]);
            expect(below.y, 'the caret was a line lower').toBeGreaterThan(above.y + 5);
            await keys(page, 'Control+z');
        }

        /* A section begins in the body alone, and the entry says so. */
        const section = await entry(page, /^Section Break \(Next Page\)/);
        await expect(section).toBeDisabled();
        await page.keyboard.press('Escape');
        await expect(band).toHaveCount(1);
        await expect(await ribbonTool(page, 'Insert', 'Page Break')).toBeEnabled();
    });
}
