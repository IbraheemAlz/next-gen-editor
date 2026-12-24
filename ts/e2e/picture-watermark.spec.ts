import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { pixels } from './helpers/images';
import { png } from './helpers/picture-docx';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';

/* Issue #934 — Layout > Watermark > Custom Watermark > Picture watermark: a file
 * from this device behind the text of every page, pale or as it is, as large as
 * the margins allow or in a size of its own; saved the way Word writes it. */

const INPUT = 'textarea[data-nge-hidden-input]';
const WHITE = [255, 255, 255];
/** C00000 as Word washes it out (measured, issue #1033). */
const PALE = [255, 205, 205];

/** The colours in the middle of page `index`, `dx` CSS px beside it (A4). */
async function beside(page: Page, dx: number): Promise<number[] | undefined> {
    const [got] = await pixels(page, [{ x: 794 / 2 + dx, y: 1123 / 2 }]);
    return got?.slice(0, 3);
}

async function customWatermark(page: Page) {
    await page.getByRole('button', { name: 'Watermark', exact: true }).click();
    const list = page.getByRole('menu', { name: 'Watermark' });
    await list.getByRole('menuitem', { name: 'Custom Watermark…' }).click();
    const dialog = page.getByRole('dialog', { name: 'Watermark' });
    await dialog.getByLabel('Picture watermark').check();
    return dialog;
}

/** From now on a file takes its time: until the page is told to go on. */
async function slowFiles(page: Page): Promise<() => Promise<unknown>> {
    await page.evaluate(() => {
        const read = Blob.prototype.arrayBuffer;
        const goOn = new Promise((done) => addEventListener('go-on', done, { once: true }));
        Blob.prototype.arrayBuffer = async function (this: Blob) {
            await goOn;
            return read.call(this);
        };
    });
    return () => page.evaluate(() => dispatchEvent(new Event('go-on')));
}

test('a picture from this device stands pale behind the text', async ({ page }) => {
    await boot(page);
    await openTab(page, 'Layout');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('Body');
    await settle(page);
    await expect.poll(() => beside(page, 100)).toEqual(WHITE);

    let dialog = await customWatermark(page);
    const ok = () => dialog.getByRole('button', { name: 'OK' });
    await expect(ok()).toBeDisabled();
    /* What is no picture is said in the dialog. */
    await dialog.getByLabel('Picture file').setInputFiles({
        name: 'notes.png',
        mimeType: 'image/png',
        buffer: Buffer.from('only words'),
    });
    await expect(dialog.getByRole('alert')).toContainText('notes.png');
    await expect(ok()).toBeDisabled();
    /* 4 x 1: as wide as the text, and low. */
    const seal = {
        name: 'seal.png',
        mimeType: 'image/png',
        buffer: Buffer.from(png(40, 10, [0xc0, 0, 0])),
    };
    await dialog.getByLabel('Picture file').setInputFiles(seal);
    await expect(dialog.getByText('seal.png')).toBeVisible();
    await expect(dialog.getByRole('alert')).toHaveCount(0);
    await expect(dialog.getByLabel('Washout')).toBeChecked();
    await ok().click();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => beside(page, 290)).toEqual(PALE);
    expect(await beside(page, 310)).toEqual(WHITE);

    /* The keys are the document's again. */
    await page.keyboard.type(' text');
    expect(await documentText(page)).toBe('Body text');
    const saved = await saveThroughFileMenu(page);
    const rels = partXml(saved, 'word/_rels/document.xml.rels');
    const target = /Type="[^"]*\/header" Target="([^"]+)"/.exec(rels)?.[1];
    const header = partXml(saved, `word/${target}`);
    expect(header).toContain('<v:shape id="WordPictureWatermark');
    expect(header).toContain('gain="19661f" blacklevel="22938f"');

    /* Its own size and colour, in place of the pale one: 40 px wide. */
    dialog = await customWatermark(page);
    await dialog.getByLabel('Picture file').setInputFiles(seal);
    await dialog.getByLabel('Scale').selectOption('100%');
    await dialog.getByLabel('Washout').uncheck();
    await ok().click();
    await expect.poll(() => beside(page, 15)).toEqual([0xc0, 0, 0]);
    expect(await beside(page, 25)).toEqual(WHITE);

    /* One step each. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await expect.poll(() => beside(page, 290)).toEqual(PALE);

    await page.getByRole('button', { name: 'Watermark', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Remove Watermark' }).click();
    await expect.poll(() => beside(page, 290)).toEqual(WHITE);

    /* Opened again it is there, and the dialog knows its kind. */
    await openThroughFileMenu(page, saved);
    await expect.poll(() => beside(page, 290)).toEqual(PALE);
    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Watermark', exact: true }).click();
    await page.getByRole('menuitem', { name: 'Custom Watermark…' }).click();
    await expect(dialog.getByLabel('Picture watermark')).toBeChecked();
    await expect(dialog.getByLabel('Picture watermark')).toBeFocused();

    /* Issue #1347 - and how it stands, which changes without the file. */
    const size = dialog.getByLabel('Scale').locator('option:checked');
    const washout = dialog.getByLabel('Washout');
    await expect(size).toHaveText('Auto');
    await expect(washout).toBeChecked();
    await dialog.getByLabel('Scale').selectOption('200%');
    await washout.uncheck();
    await ok().click();
    await expect.poll(() => beside(page, 35)).toEqual([0xc0, 0, 0]);
    expect(await beside(page, 45)).toEqual(WHITE);
    await customWatermark(page);
    await expect(size).toHaveText('200%');
    await expect(washout).not.toBeChecked();
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await expect.poll(() => beside(page, 290)).toEqual(PALE);
});

test('Cancel while the picture is being read leaves the page as it is', async ({ page }) => {
    await boot(page);
    await openTab(page, 'Layout');
    const dialog = await customWatermark(page);
    await dialog.getByLabel('Picture file').setInputFiles({
        name: 'seal.png',
        mimeType: 'image/png',
        buffer: Buffer.from(png(40, 10, [0xc0, 0, 0])),
    });
    await expect(dialog.getByText('seal.png')).toBeVisible();
    const goOn = await slowFiles(page);
    await dialog.getByRole('button', { name: 'OK' }).click();
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await expect(dialog).toHaveCount(0);
    await goOn();
    await settle(page);
    expect(await beside(page, 290)).toEqual(WHITE);
});

test('OK means the picture chosen last, also while it is being read', async ({ page }) => {
    await boot(page);
    await openTab(page, 'Layout');
    const dialog = await customWatermark(page);
    const picture = (name: string, color: [number, number, number]) => ({
        name,
        mimeType: 'image/png',
        buffer: Buffer.from(png(40, 10, color)),
    });
    await dialog.getByLabel('Picture file').setInputFiles(picture('red.png', [0xc0, 0, 0]));
    await expect(dialog.getByText('red.png')).toBeVisible();
    const goOn = await slowFiles(page);
    await dialog.getByLabel('Picture file').setInputFiles(picture('blue.png', [0, 0, 0xc0]));
    await dialog.getByRole('button', { name: 'OK' }).click();
    await goOn();
    await expect(dialog).toHaveCount(0);
    await expect.poll(() => beside(page, 290)).toEqual([...PALE].reverse());
});

test('OK over a text watermark nobody changed is no step to undo', async ({ page }) => {
    await boot(page);
    await openTab(page, 'Layout');
    const button = page.getByRole('button', { name: 'Watermark', exact: true });
    await button.click();
    await page.getByRole('menuitemradio', { name: 'DRAFT' }).click();
    await settle(page);
    await button.click();
    await page.getByRole('menuitem', { name: 'Custom Watermark…' }).click();
    const dialog = page.getByRole('dialog', { name: 'Watermark' });
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await settle(page);
    await button.click();
    await expect(page.getByRole('menuitem', { name: 'Remove Watermark' })).toBeDisabled();
});
