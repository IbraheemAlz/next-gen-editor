import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool } from './helpers/editor';
import { expectBackInText, input, modal, okOf } from './helpers/dialogs';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { openDocx, p } from './helpers/tables';

/* Issue #1349 - a font whose file does not come (no internet, say) does not
 * stop OK. The Font dialog gives it to the text at once, with everything else
 * that was chosen, and the bar under the ribbon names it, as after a choice in
 * the ribbon. A dropped capital is measured in its font: there the dialog says
 * what is missing. And the engine that stops under either says so in words. */

const CAIRO = '**/Cairo-Regular.ttf';
const NAMES_CAIRO = /<w:rFonts [^>]*w:ascii="Cairo"/;

async function openAndSelect(page: Page): Promise<void> {
    await page.route(CAIRO, (route) => route.abort());
    await boot(page);
    await openDocx(page, 'font.docx', storedDocx(documentXml(p('A line of text'))));
    await expect(page.locator('.a11y-mirror')).toContainText('A line of text');
    await input(page).focus();
    await page.keyboard.press('Control+a');
}

/** OK, and the engine stops inside the `nth` command it gets from it. */
async function okStops(page: Page, nth: number): Promise<void> {
    await page.evaluate(
        (n) => (window as any).__engineClient.armTrap(n, { inside: true }),
        nth,
    );
    await okOf(page).click();
    await expect(modal(page).getByRole('alert')).toHaveText(
        'Nothing was changed because the editor restarted. Try again.',
        { timeout: 60_000 },
    );
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 60_000,
    });
}
const saved = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');

test('the Font dialog gives the text a font whose file does not come', async ({ page }) => {
    test.setTimeout(120_000);
    await openAndSelect(page);
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const latin = (name: string) =>
        modal(page).locator(`[data-nge-font-slot="Latin"][data-nge-field="${name}"]`);
    await latin('family').selectOption('cairo');
    await latin('size').fill('20');

    await okStops(page, 1);
    await okOf(page).click();
    await expectBackInText(page);

    const xml = await saved(page);
    expect(xml).toMatch(NAMES_CAIRO);
    expect(xml).toContain('<w:sz w:val="40"/>');
    const notice = page.locator('.nge-recovery-banner__notice[data-kind="awaited-font"]');
    await expect(notice).toContainText('The font “Cairo” could not be loaded');
});

test('Drop Cap says that its font does not come, and drops the letter when it does', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await openAndSelect(page);
    await (await ribbonTool(page, 'Insert', 'Drop Cap')).click();
    await page.getByRole('menuitem', { name: 'Drop Cap Options...' }).click();
    const field = (name: string) => modal(page).getByLabel(name, { exact: true });
    await field('Dropped').check();
    await field('Font').selectOption('cairo');
    await okOf(page).click();
    await expect(modal(page).getByRole('alert')).toHaveText(
        'The font “Cairo” could not be loaded. Check your internet connection, or choose another font.',
    );

    /* The first command brings the font, the second drops the letter. */
    await page.unroute(CAIRO);
    await okStops(page, 2);
    await okOf(page).click();
    await expectBackInText(page);
    const xml = await saved(page);
    expect(xml).toMatch(/<w:framePr [^>]*w:dropCap="drop"/);
    expect(xml).toMatch(NAMES_CAIRO);
});
