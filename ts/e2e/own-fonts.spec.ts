import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { crash, snapshotted } from './helpers/event-log';
import { openFile } from './helpers/files';
import { caretBox } from './helpers/images';
import { ar, Walk } from './helpers/interface-walk';
import { documentIn, documentWith, madeFont } from './helpers/made-font';

/* Issue #1306 - a document that has its fonts with it is shown in them. Issue
 * #1307 - font files of one's own: added once, there for every document. */

const FAMILY = 'House & Co';
const INPUT = 'textarea[data-nge-hidden-input]';
const fontList = (page: Page) => page.getByRole('combobox', { name: 'Font family' });

/** How wide the line is in the font it is drawn in. */
async function lineWidth(page: Page): Promise<number> {
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return (await caretBox(page))!.x - from;
}

/** The families under a heading of the font list. */
const under = (page: Page, heading: string) =>
    fontList(page).locator(`optgroup[label="${heading}"] option`).allInnerTexts();

/** The width of a made font, times that of Liberation Sans, which it is made of. */
const WIDE = 1.4;

/** How wide the line is in Liberation Sans, chosen from the list. */
async function inLiberation(page: Page): Promise<number> {
    await page.keyboard.press('ControlOrMeta+a');
    await fontList(page).selectOption('liberation');
    return lineWidth(page);
}

const addFonts = async (page: Page) => {
    await openTab(page, 'Home');
    await fontList(page).selectOption({ label: 'Add a font…' });
    return page.getByRole('dialog', { name: 'Your fonts' });
};

const fontFile = (name: string, buffer: Buffer) => ({ name, mimeType: 'font/ttf', buffer });

test('a document is shown in the font it has with it, also after a crash', async ({ page }) => {
    await boot(page);
    await openFile(page, documentIn(FAMILY));
    const substitute = await lineWidth(page);
    expect(await under(page, 'In this document')).toEqual([]);

    await openFile(page, documentWith({ family: FAMILY }));
    const own = await lineWidth(page);
    expect(await under(page, 'In this document')).toEqual([FAMILY]);
    await expect(fontList(page)).toHaveValue('house-&-co');

    expect(own / (await inLiberation(page)), 'in its own letters').toBeCloseTo(WIDE, 1);
    await page.keyboard.press('ControlOrMeta+a');
    await fontList(page).selectOption({ label: FAMILY });
    expect(await lineWidth(page), 'picked from the list').toBeCloseTo(own, 1);

    await snapshotted(page);
    await crash(page);
    expect(await lineWidth(page), 'restored').toBeCloseTo(own, 1);
    expect(await under(page, 'In this document')).toEqual([FAMILY]);

    await openFile(page, documentIn(FAMILY));
    expect(await lineWidth(page), 'it went with its document').toBeCloseTo(substitute, 1);
    expect(await under(page, 'In this document')).toEqual([]);
});

test('a font that may not be used inside a document is not, and the bar says so', async ({
    page,
}) => {
    await boot(page);
    await openFile(page, documentWith({ family: FAMILY, rights: 2 }));
    const substitute = await lineWidth(page);
    expect(substitute / (await inLiberation(page)), 'another font').toBeLessThan(WIDE - 0.2);
    const bar = page.locator('.nge-recovery-banner[data-kinds~="document-fonts"]');
    await expect(bar).toContainText(`“${FAMILY}”: the font does not allow use inside a document.`);
    await bar.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(bar).toHaveCount(0);
});

test('font files are added once, and there for every document until they are removed', async ({
    page,
    context,
}) => {
    await boot(page);
    await openFile(page, documentIn(FAMILY));
    const substitute = await lineWidth(page);

    const dialog = await addFonts(page);
    await expect(dialog.getByText('No fonts added yet.')).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Add font files…' })).toBeFocused();
    await dialog.getByLabel('Font files').setInputFiles([
        fontFile('house.ttf', madeFont({ family: FAMILY })),
        fontFile('house-bold.ttf', madeFont({ family: FAMILY, bold: true })),
        fontFile('broken.ttf', madeFont({ family: 'Broken' }).subarray(0, 5000)),
    ]);
    await expect(dialog.getByRole('status')).toHaveText(`Added ${FAMILY}.`);
    await expect(dialog.getByRole('alert')).toContainText('“broken.ttf” is not a font file');
    await expect(dialog.getByRole('listitem').filter({ hasText: FAMILY })).toContainText(
        'Regular, Bold',
    );
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);

    const own = await lineWidth(page);
    expect(await under(page, 'Your fonts')).toEqual([FAMILY]);
    expect(own / (await inLiberation(page)), 'the open document at once').toBeCloseTo(WIDE, 1);
    await page.keyboard.press('ControlOrMeta+a');
    await fontList(page).selectOption({ label: FAMILY });
    expect(await lineWidth(page), 'picked from the list').toBeCloseTo(own, 1);
    await snapshotted(page);
    await crash(page);
    expect(await lineWidth(page), 'after a crash').toBeCloseTo(own, 1);

    const later = await context.newPage();
    await boot(later);
    await openFile(later, documentIn(FAMILY));
    expect(await lineWidth(later), 'the next document, in another tab').toBeCloseTo(own, 1);

    const again = await addFonts(later);
    await again.getByRole('button', { name: `Remove ${FAMILY}` }).click();
    await expect(again.getByText('No fonts added yet.')).toBeVisible();
    await expect(again.getByRole('button', { name: 'Add font files…' })).toBeFocused();
    await later.keyboard.press('Escape');
    expect(await lineWidth(later)).toBeCloseTo(substitute, 1);
    await expect.poll(() => under(page, 'Your fonts'), 'gone from the other tab').toEqual([]);
});

test('the box and the bar speak Arabic too', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await boot(page);
    const walk = new Walk(page);
    await openFile(page, documentWith({ family: FAMILY, rights: 2 }));
    await expect(page.locator('[data-kinds~="document-fonts"]')).toBeVisible();
    await walk.look('a font that may not be used');

    const families = page.getByRole('combobox', { name: ar('Font family') });
    await families.selectOption({ label: ar('Add a font…') });
    const dialog = page.getByRole('dialog', { name: ar('Your fonts') });
    await expect(dialog.getByText(ar('No fonts added yet.'))).toBeVisible();
    await walk.look('no fonts yet');
    await dialog.getByLabel(ar('Font files')).setInputFiles([
        fontFile('house.ttf', madeFont({ family: FAMILY })),
        fontFile('broken.ttf', madeFont({ family: 'Broken' }).subarray(0, 5000)),
    ]);
    await expect(dialog.getByRole('alert')).toContainText('broken.ttf');
    await expect(dialog.getByRole('listitem').filter({ hasText: FAMILY })).toContainText(
        ar('Regular'),
    );
    await walk.look('a font and a broken file');
    expect(walk.found).toEqual([]);
});
