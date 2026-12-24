import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { newDocument, saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { images } from './helpers/images';
import { outline } from './helpers/outline';
import { readZipEntry } from './helpers/docx';
import { undoButton, wrapNow } from './helpers/picture-tools';
import { openLook, painted, pickLook } from './helpers/shape-look';
import { boxes, handles, pull, saved } from './helpers/text-boxes';

/* Issue #1305 - Insert > Shapes with the real mouse and keys: the shape is on
 * the page, selected, and taken over by the tools of the Shape tab; Enter makes
 * it a text box. Evidence is the colour the worker painted, the list of the
 * engine, the handles and the saved package. */

test.use({ viewport: { width: 1280, height: 1400 } });

async function start(page: Page): Promise<void> {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('around');
}

async function insert(page: Page, name: string): Promise<void> {
    await (await ribbonTool(page, 'Insert', 'Shapes')).click();
    await page.getByRole('menuitem', { name, exact: true }).click();
    await expect(page.getByRole('menu')).toHaveCount(0);
    await settle(page);
}

const shapes = async (page: Page): Promise<Framed[]> => (await images(page)) as Framed[];

test('every shape of the menu is put in, selected, and gone with one undo', async ({ page }) => {
    await start(page);
    for (const [name, preset] of [
        ['Line', 'line'],
        ['Arrow', 'straightConnector1'],
        ['Rectangle', 'rect'],
        ['Rounded Rectangle', 'roundRect'],
        ['Oval', 'ellipse'],
        ['Speech Bubble', 'wedgeRectCallout'],
    ] as const) {
        await insert(page, name);
        await expect(handles(page), name).toBeVisible();
        const [shape] = await shapes(page);
        expect([shape!.width_emu, shape!.height_emu], name).toEqual([1_800_000, 900_000]);
        const { xml } = await saved(page);
        expect(xml, name).toContain(`<a:prstGeom prst="${preset}">`);
        expect(outline(xml), name).toEqual(['around[shape]']);
        await undoButton(page).click();
        await expect.poll(async () => (await shapes(page)).length, name).toBe(0);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+End');
    }
});

test('an oval: its colour, its handles, its place, its text', async ({ page }) => {
    await start(page);
    await insert(page, 'Oval');
    let [oval] = await shapes(page);
    const accent = await painted(page, oval!, 0.5, 0.5);
    expect(accent, 'it is filled').not.toBe('#ffffff');
    /* In the corner away from the text, which goes on behind it. */
    expect(await painted(page, oval!, 0.97, 0.05), 'and round').toBe('#ffffff');

    /* What it is, the Shape tab says and changes. */
    await openTab(page, 'Shape');
    await (await ribbonTool(page, 'Shape', 'Wrap Text')).click();
    await expect(wrapNow(page)).toHaveAccessibleName('In front of text');
    await page.keyboard.press('Escape');
    await openLook(page, 'Shape Fill');
    const inUse = page.getByRole('menuitemradio', { checked: true });
    await expect(inUse).toHaveAccessibleName(/, Accent 1$/);
    await expect(inUse, 'the first menu of a session knows the theme').toBeFocused();
    await page.keyboard.press('Escape');
    await pickLook(page, 'Shape Fill', 'Yellow');
    expect(await painted(page, oval!, 0.5, 0.5)).toBe('#ffff00');

    /* Pulled away from the text by its inside, and wider by its handle. */
    const canvas = (await page.locator('.editor-page canvas').first().boundingBox())!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const middle = {
        x: canvas.x + (oval!.rect.x + oval!.rect.w / 2) / dpr,
        y: canvas.y + (oval!.rect.y + oval!.rect.h / 2) / dpr,
    };
    await pull(page, middle, 90, 60);
    const right = (await page.locator('.image-handle--e').boundingBox())!;
    await pull(page, { x: right.x + right.width / 2, y: right.y + right.height / 2 }, 40, 0);
    const [now] = await shapes(page);
    const by = (a: number, b: number) => Math.round((a - b) / dpr);
    expect(by(now!.rect.x, oval!.rect.x)).toBe(90);
    expect(by(now!.rect.y, oval!.rect.y)).toBe(60);
    expect(by(now!.rect.w, oval!.rect.w)).toBe(40);
    [oval] = [now];

    /* Enter: words in the middle of it. */
    await page.keyboard.press('Enter');
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('hello');
    const file = await saved(page);
    expect(file.boxes).toEqual(['hello']);
    expect(file.body).toBe('around');
    expect(file.xml).toContain('<a:prstGeom prst="ellipse">');
    expect(file.xml).toMatch(/<w:txbxContent><w:p\b[^>]*><w:pPr><w:jc w:val="center"\/>/);
    const [boxed] = await boxes(page);
    expect(boxed!.rect).toEqual(oval!.rect);
    expect(await painted(page, boxed!, 0.5, 0.85)).toBe('#ffff00');

    /* Out again and it is a shape with a border to take hold of. */
    await page.keyboard.press('Escape');
    await expect(handles(page)).toBeVisible();
    await page.keyboard.press('Delete');
    await expect.poll(async () => (await boxes(page)).length).toBe(0);
    expect((await saved(page)).body).toBe('around');
});

test('in a header; in a text box the button says why not', async ({ page }) => {
    await start(page);
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    const button = await ribbonTool(page, 'Insert', 'Shapes');
    await expect(button).toBeDisabled();
    await expect(button).toHaveAttribute('title', /text box first/);
    await undoButton(page).click();
    await settle(page);

    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 60);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await insert(page, 'Rectangle');
    await expect(handles(page)).toBeVisible();
    /* A letter goes into the shape as Enter does. */
    await page.keyboard.type('typed on it');
    await settle(page);
    const file = await saveFile(page);
    expect(readZipEntry(file, 'word/document.xml')).not.toContain('<a:prstGeom');
    const headers = ['word/header1.xml', 'word/header2.xml', 'word/header3.xml'].filter((part) => {
        try {
            const xml = readZipEntry(file, part);
            const words = /<w:txbxContent>.*typed on it.*<\/w:txbxContent>/s.test(xml);
            return words && xml.includes('<a:prstGeom prst="rect">');
        } catch {
            return false;
        }
    });
    expect(headers).toHaveLength(1);
});
