import { test, expect, type Page } from '@playwright/test';
import { boot, burst, openTab, rightToLeftHost, settle, viewAtRest } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { openDocx, p } from './helpers/tables';

/* Issue #1475 - the number of pages does not depend on the zoom: once a layout
 * has reached the end of the document, the status bar says it at every zoom,
 * though a zoom lays out anew only what is in view. "3+" is for a document
 * nobody has laid out to its end since it changed. */

const counter = (page: Page) => page.locator('.nge-page-counter__button');

/** The number of pages the status bar says, `3+` for "at least 3". */
const said = async (page: Page): Promise<string> =>
    /(\d+\+?)\D*$/.exec(await counter(page).innerText())?.[1] ?? '';

const zoomTo = async (page: Page, scale: string): Promise<void> => {
    await page.locator('.nge-zoom__select').selectOption(scale);
    await settle(page);
    await viewAtRest(page);
};

/** Whether the engine has all pages laid out now. */
const allLaidOut = (page: Page): Promise<boolean> =>
    page.evaluate(async () => {
        const viewport = { x: 0, y: 0, w: 100, h: 1 };
        const evt = await (window as any).__dispatch({ type: 'REQUEST_PAINT', viewport });
        return evt.is_full_layout as boolean;
    });

/** Four pages, one line to a paragraph: at 50 % all of them are laid out, at
 *  100 % those in view and the next ones. */
async function open(page: Page): Promise<void> {
    await boot(page);
    const body = Array.from({ length: 110 }, (_, i) => p(`${i + 1} of the text`)).join('');
    await openDocx(page, 'four.docx', storedDocx(documentXml(body)));
    await settle(page);
}

test('what the status bar knows at one zoom it says at every other one', async ({ page }) => {
    test.setTimeout(90_000);
    await open(page);
    expect(await said(page), 'nobody has been at the end').toMatch(/^\d\+$/);
    await zoomTo(page, '0.5');
    expect(await said(page)).toBe('4');
    for (const scale of ['1', '2', '0.75', '1.5', '1']) {
        await zoomTo(page, scale);
        expect(await said(page), `at ${scale}`).toBe('4');
    }
    expect(await allLaidOut(page), 'a zoom lays out what is in view').toBe(false);
    await expect(counter(page)).toHaveAccessibleName('Page 1 of 4. Go to page');

    /* The word count says the same, and so does the box for a page. */
    await openTab(page, 'Review');
    await page.getByRole('button', { name: 'Word Count' }).click();
    await expect(page.locator('.nge-word-count dd').first()).toHaveText('4');
    await page.keyboard.press('Escape');
    await counter(page).click();
    await expect(page.locator('.nge-page-box__total')).toHaveText('of 4');
    await page.keyboard.press('Escape');

    /* The document changes: nobody knows until it is laid out again. */
    await burst(page, ['x']);
    await settle(page);
    expect(await said(page)).toMatch(/^\d\+$/);
    await press(page, 'Control+End');
    expect(await said(page)).toBe('4');

    /* A page more is counted once it is laid out, and stays at the next zoom. */
    await press(page, 'Control+Enter');
    expect(await said(page)).toBe('5');
    await press(page, 'Control+Home');
    await zoomTo(page, '2');
    expect(await said(page)).toBe('5');
    await press(page, 'Control+z');
    await press(page, 'Control+End');
    expect(await said(page)).toBe('4');
});

test('with the interface in Arabic too', async ({ page }) => {
    test.setTimeout(90_000);
    await rightToLeftHost(page);
    await open(page);
    expect(await said(page)).toMatch(/^\d\+$/);
    await zoomTo(page, '0.5');
    expect(await said(page)).toBe('4');
    await zoomTo(page, '2');
    expect(await said(page)).toBe('4');
});
