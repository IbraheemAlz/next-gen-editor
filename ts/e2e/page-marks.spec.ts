import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, settle } from './helpers/editor';
import { clickRect, images, pixels, waitForImages } from './helpers/images';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';

/* Issue #860 — the page colour, the watermark and Word's horizontal line, each
 * set by its own control through real clicks and keys, undone, saved through
 * File > Save and opened again through File > Open. What the page shows is read
 * back from the worker's surface (`probePagePixels`): headless Chrome never
 * composites the interactive canvas (CLAUDE.md). */

test.use({ viewport: { width: 1500, height: 1300 } });

const INPUT = 'textarea[data-nge-hidden-input]';
const WHITE = [255, 255, 255];
type Rgb = number[];

/** Page 0 in device px. */
async function pageSize(page: Page): Promise<{ w: number; h: number }> {
    return page.evaluate(() => {
        const c = document.querySelector<HTMLElement>('.editor-page[data-page-index="0"] canvas')!;
        const r = c.getBoundingClientRect();
        const dpr = window.devicePixelRatio || 1;
        return { w: r.width * dpr, h: r.height * dpr };
    });
}

const near = (px: Rgb | null | undefined, want: Rgb): boolean =>
    px != null && want.every((c, i) => Math.abs(px[i]! - c) <= 6);

/** The page's four corners and a point in its margin are `want`. */
async function expectPaper(page: Page, want: Rgb): Promise<void> {
    await expect
        .poll(
            async () => {
                const { w, h } = await pageSize(page);
                const got = await pixels(page, [
                    { x: 3, y: 3 },
                    { x: w - 4, y: 3 },
                    { x: 3, y: h - 4 },
                    { x: w - 4, y: h - 4 },
                    { x: w / 2, y: h - 30 },
                ]);
                return got.filter((p) => !near(p, want));
            },
            { message: `the paper is ${want}`, timeout: 15_000 },
        )
        .toEqual([]);
}

/** The colours in the middle of the page (where a watermark stands), counted
 *  over a grid: how many points are not `paper`. */
async function markedPoints(page: Page, paper: Rgb = WHITE): Promise<Rgb[]> {
    const { w, h } = await pageSize(page);
    const points = Array.from({ length: 900 }, (_, i) => ({
        x: w * (0.25 + 0.5 * ((i % 30) / 29)),
        y: h * (0.35 + 0.3 * (Math.floor(i / 30) / 29)),
    }));
    const got = await pixels(page, points);
    return got.filter((p) => p !== null && !near(p, paper)).map((p) => p!.slice(0, 3));
}

/** The editor with `text` in place of its seed text. */
async function start(page: Page, text: string): Promise<void> {
    await boot(page);
    await openTab(page, 'Layout');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type(text);
    await settle(page);
}

const menu = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

/** What a swatch of the palette shows. */
const colourOf = async (swatch: Locator): Promise<number[]> => {
    const shown = await swatch.evaluate((el) => getComputedStyle(el).backgroundColor);
    return (shown.match(/\d+/g) ?? []).map(Number);
};

test('Page Color colours the whole page and is saved', async ({ page }) => {
    await start(page, 'Text');
    await expectPaper(page, WHITE);

    await menu(page, 'Page color').click();
    const palette = page.getByRole('menu', { name: 'Page color' });
    await expect(palette.getByRole('group', { name: 'Theme Colors' }).getByRole('menuitemradio')).toHaveCount(60);
    await expect(palette.getByRole('group', { name: 'Standard Colors' }).getByRole('menuitemradio')).toHaveCount(10);
    await expect(palette.getByRole('menuitemradio', { name: 'No Color' })).toHaveAttribute('aria-checked', 'true');
    const light = palette.getByRole('menuitemradio', { name: 'Orange, Accent 2, Lighter 80%' });
    const PEACH = await colourOf(light);
    await light.click();
    await expectPaper(page, PEACH);

    /* The text is painted over the colour, not in a white box. */
    await page.keyboard.type(' more');
    await expectPaper(page, PEACH);
    const saved = await saveThroughFileMenu(page);
    const hex = PEACH.map((v) => v.toString(16).padStart(2, '0')).join('').toUpperCase();
    expect(partXml(saved, 'word/document.xml')).toContain(`<w:background w:color="${hex}"/>`);
    expect(partXml(saved, 'word/settings.xml')).toContain('<w:displayBackgroundShape/>');

    /* A key moves by row: Enter on the swatch below. */
    await menu(page, 'Page color').click();
    await expect(light).toBeFocused();
    await page.keyboard.press('ArrowDown');
    const below = palette.getByRole('menuitemradio', { name: 'Orange, Accent 2, Lighter 60%' });
    await expect(below).toBeFocused();
    const DEEPER = await colourOf(below);
    await page.keyboard.press('Enter');
    await expectPaper(page, DEEPER);

    /* More Colors takes any colour. */
    await menu(page, 'Page color').click();
    await palette.getByRole('menuitem', { name: 'More Colors…' }).click();
    const dialog = page.getByRole('dialog', { name: 'Page color' });
    await dialog.getByLabel('Hex').fill('#102030');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await expectPaper(page, [16, 32, 48]);

    /* Left with Escape, the dialog gives the keys back to the document: the
     * menu it was opened from is gone. */
    await menu(page, 'Page color').click();
    await palette.getByRole('menuitem', { name: 'More Colors…' }).click();
    await expect(dialog).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();

    /* Each choice is one undo step. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await expectPaper(page, DEEPER);
    await page.keyboard.press('Control+z');
    await expectPaper(page, PEACH);

    await menu(page, 'Page color').click();
    await palette.getByRole('menuitemradio', { name: 'No Color' }).click();
    await expectPaper(page, WHITE);
    const bare = await saveThroughFileMenu(page);
    expect(partXml(bare, 'word/document.xml')).not.toContain('w:background');

    await openThroughFileMenu(page, saved);
    await expectPaper(page, PEACH);
    expect(await documentText(page)).toContain('Text more');
});

test('Watermark puts a text behind every page and takes it away again', async ({ page }) => {
    await start(page, 'Body');
    expect(await markedPoints(page)).toEqual([]);

    const open = async () => {
        await menu(page, 'Watermark').click();
        return page.getByRole('menu', { name: 'Watermark' });
    };
    let list = await open();
    await expect(list.getByRole('menuitem', { name: 'Remove Watermark' })).toBeDisabled();
    await expect(list.getByRole('menuitemradio')).toHaveText([
        'DRAFT',
        'CONFIDENTIAL',
        'DO NOT COPY',
        'مسودة',
        'سري',
        'ممنوع النسخ',
    ]);
    await list.getByRole('menuitemradio', { name: 'DRAFT' }).click();
    /* Half of silver on white. */
    await expect.poll(async () => (await markedPoints(page)).length).toBeGreaterThan(40);
    const grey = await markedPoints(page);
    expect(grey.some((p) => near(p, [223, 223, 223]))).toBe(true);
    expect(grey.every((p) => p[0]! > 215)).toBe(true);
    expect(await documentText(page)).toBe('Body');

    const saved = await saveThroughFileMenu(page);
    const rels = partXml(saved, 'word/_rels/document.xml.rels');
    const target = /Type="[^"]*\/header" Target="([^"]+)"/.exec(rels)?.[1];
    const header = partXml(saved, `word/${target}`);
    expect(header).toContain('PowerPlusWaterMarkObject');
    expect(header).toContain('string="DRAFT"');

    /* Its own text, colour and direction. */
    list = await open();
    await expect(list.getByRole('menuitemradio', { name: 'DRAFT' })).toHaveAttribute('aria-checked', 'true');
    await list.getByRole('menuitem', { name: 'Custom Watermark…' }).click();
    const dialog = page.getByRole('dialog', { name: 'Watermark' });
    await expect(dialog.getByLabel('Text', { exact: true })).toHaveValue('DRAFT');
    await dialog.getByLabel('Text', { exact: true }).fill('نسخة أولى');
    await dialog.getByLabel('Font').selectOption('Arial');
    await dialog.getByLabel('Color').fill('#c00000');
    await dialog.getByLabel('Semitransparent').uncheck();
    await dialog.getByLabel('Horizontal').check();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await expect
        .poll(async () => (await markedPoints(page)).some((p) => near(p, [192, 0, 0])))
        .toBe(true);

    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await expect
        .poll(async () => (await markedPoints(page)).some((p) => near(p, [223, 223, 223])))
        .toBe(true);

    list = await open();
    await list.getByRole('menuitem', { name: 'Remove Watermark' }).click();
    await expect.poll(() => markedPoints(page)).toEqual([]);

    await openThroughFileMenu(page, saved);
    await expect.poll(async () => (await markedPoints(page)).length).toBeGreaterThan(40);
    expect(await documentText(page)).toBe('Body');
});

test('Horizontal Line goes in at the caret and is an object', async ({ page }) => {
    await start(page, 'Above');
    await page.keyboard.press('Enter');
    await (await ribbonTool(page, 'Insert', 'Horizontal line')).click();
    let [line] = await waitForImages(page, 1);
    const { w } = await pageSize(page);
    /* As wide as the text: the page without its margins. */
    expect(line!.rect.w / w).toBeGreaterThan(0.7);
    const middle = () => ({ x: line!.rect.x + line!.rect.w / 2, y: line!.rect.y + line!.rect.h / 2 });
    await expect
        .poll(async () => near((await pixels(page, [middle()]))[0], [160, 160, 160]))
        .toBe(true);

    await expect(page.locator('.a11y-mirror [role="separator"]')).toHaveCount(1);

    /* Typing goes on behind it. */
    await page.keyboard.press('Enter');
    await page.keyboard.type('Below');
    expect(await documentText(page)).toBe('Above\n\nBelow');
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/document.xml')).toMatch(/<v:rect [^>]*o:hr="t"/);

    /* A click selects it; Delete takes it; Undo brings it back. */
    [line] = await images(page);
    await clickRect(page, line!.rect);
    await expect(page.locator('.image-handles')).toBeVisible();
    await page.keyboard.press('Delete');
    await waitForImages(page, 0);
    await page.keyboard.press('Control+z');
    await waitForImages(page, 1);

    await openThroughFileMenu(page, saved);
    await waitForImages(page, 1);
    expect(await documentText(page)).toBe('Above\n\nBelow');
});
