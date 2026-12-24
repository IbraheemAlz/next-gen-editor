import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, burst, openTab, ribbonTool, settle } from './helpers/editor';
import { protectionSettingsXml, readZipEntry, storedDocx } from './helpers/docx';
import { newDocument, saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { clientPoint, images } from './helpers/images';
import { open } from './helpers/picture-places';
import { layoutOptions, undoButton, wrapNow, wrapRow, wrapText } from './helpers/picture-tools';

/* Issue #167 — a text box is an object by its border and a text by its inside.
 * Real mouse and keys; evidence is what the engine lists (`GET_IMAGE_RECTS`),
 * the handles on the page, and the saved package. */

test.use({ viewport: { width: 1280, height: 1400 } });

const NESTED = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/text_boxes_nested.docx', import.meta.url),
);

const handles = (page: Page) => page.locator('.image-handles');

/** The boxes the engine lists, an outer one in front of those in it. */
async function boxes(page: Page): Promise<Framed[]> {
    await settle(page);
    return (await images(page)).filter((i) => i.text_box) as Framed[];
}

const theBox = async (page: Page): Promise<Framed> => (await boxes(page))[0]!;

/** Client coordinates of the box's own `(fx, fy)`. A quarter along an edge is
 *  border and no handle. */
async function on(
    page: Page,
    box: Framed,
    fx: number,
    fy: number,
): Promise<{ x: number; y: number }> {
    return clientPoint(page, box.rect.x + fx * box.rect.w, box.rect.y + fy * box.rect.h);
}

async function click(page: Page, box: Framed, fx: number, fy: number): Promise<void> {
    await settle(page);
    const p = await on(page, box, fx, fy);
    await page.mouse.click(p.x, p.y);
    await settle(page);
}

async function pull(
    page: Page,
    from: { x: number; y: number },
    dx: number,
    dy: number,
): Promise<void> {
    await page.mouse.move(from.x, from.y);
    await page.mouse.down();
    await page.mouse.move(from.x + dx / 2, from.y + dy / 2, { steps: 4 });
    await page.mouse.move(from.x + dx, from.y + dy, { steps: 4 });
    await page.mouse.up();
    await settle(page);
}

/** How far the box went and grew since `was`, CSS px. */
async function change(page: Page, was: Framed): Promise<Record<'x' | 'y' | 'w' | 'h', number>> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const { rect } = await theBox(page);
    /* `|| 0`: no minus zero in a comparison. */
    const by = (side: 'x' | 'y' | 'w' | 'h') =>
        Math.round((rect[side] - was.rect[side]) / dpr) || 0;
    return { x: by('x'), y: by('y'), w: by('w'), h: by('h') };
}

const STAYS = { x: 0, y: 0, w: 0, h: 0 };

const words = (xml: string): string =>
    [...xml.matchAll(/<w:t[^>]*>([^<]*)<\/w:t>/g)].map((m) => m[1]).join('');

/** What the document says around its boxes, and in each of them. */
async function saved(page: Page): Promise<{ body: string; boxes: string[]; xml: string }> {
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    /* Each box is there twice, the second time for a reader of VML. */
    const once = xml.replace(/<mc:Fallback>.*?<\/mc:Fallback>/gs, '');
    const inside = /<w:txbxContent>(.*?)<\/w:txbxContent>/gs;
    return {
        body: words(once.replace(inside, '')),
        boxes: [...once.matchAll(inside)].map((m) => words(m[1]!)),
        xml,
    };
}

/** "around" on an empty page with a text box behind it that says "box". */
async function withBox(page: Page): Promise<Framed> {
    await boot(page);
    await newDocument(page);
    await page.keyboard.type('around');
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await page.keyboard.type('box');
    return theBox(page);
}

test('the border takes hold of the box, the inside is its text, Escape goes outwards', async ({
    page,
}) => {
    const box = await withBox(page);
    await expect(handles(page)).toHaveCount(0);

    /* Out of the text, one step at a time. */
    await page.keyboard.press('Escape');
    await expect(handles(page)).toBeVisible();
    await expect(page.locator('.caret')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('1');
    expect(await saved(page)).toMatchObject({ body: 'around1', boxes: ['box'] });

    /* The border, from the text around it. */
    await click(page, box, 0.25, 0);
    await expect(handles(page)).toBeVisible();
    /* The inside, though the box is selected. */
    await click(page, box, 0.5, 0.6);
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('2');
    expect(await saved(page)).toMatchObject({ body: 'around1', boxes: ['box2'] });

    /* The border, from the box's own text; Enter goes in. */
    await click(page, box, 1, 0.25);
    await expect(handles(page)).toBeVisible();
    await page.keyboard.press('Enter');
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.type('3');
    const end = await saved(page);
    expect(end.boxes[0]).toContain('3');
    expect(end.body).toBe('around1');
});

test('two fast Escapes and a letter: the letter stands in the text around', async ({ page }) => {
    await withBox(page);
    await burst(page, [{ key: 'Escape' }, { key: 'Escape' }, '!']);
    expect(await saved(page)).toMatchObject({ body: 'around!', boxes: ['box'] });
});

test('one press on the border selects the box and moves it', async ({ page }) => {
    const box = await withBox(page);
    await page.keyboard.press('Escape');
    await page.keyboard.press('Escape');
    await expect(handles(page)).toHaveCount(0);
    const edge = await on(page, box, 0.25, 0);

    /* The hand is never quite still: that is a click. */
    await pull(page, edge, 2, 1);
    await expect(handles(page)).toBeVisible();
    expect(await change(page, box)).toEqual(STAYS);
    await page.keyboard.press('Escape');

    await pull(page, edge, 120, 80);
    await expect(handles(page)).toBeVisible();
    expect(await change(page, box)).toEqual({ x: 120, y: 80, w: 0, h: 0 });
    /* Again, by the border of the selected box. */
    await pull(page, await on(page, await theBox(page), 0, 0.25), -20, 10);
    expect(await change(page, box)).toEqual({ x: 100, y: 90, w: 0, h: 0 });

    await page.keyboard.press('Control+z');
    expect(await change(page, box)).toEqual({ x: 120, y: 80, w: 0, h: 0 });
    await page.keyboard.press('Control+z');
    expect(await change(page, box)).toEqual(STAYS);
    expect((await saved(page)).boxes).toEqual(['box']);
});

test('handles, arrow keys, Delete: what they do to a picture', async ({ page }) => {
    const box = await withBox(page);
    await click(page, box, 0.25, 0);

    const right = (await page.locator('.image-handle--e').boundingBox())!;
    await pull(page, { x: right.x + right.width / 2, y: right.y + right.height / 2 }, 60, 0);
    expect(await change(page, box)).toEqual({ x: 0, y: 0, w: 60, h: 0 });
    const top = (await page.locator('.image-handle--n').boundingBox())!;
    await pull(page, { x: top.x + top.width / 2, y: top.y + top.height / 2 }, 0, 20);
    expect(await change(page, box)).toEqual({ x: 0, y: 20, w: 60, h: -20 });
    await undoButton(page).click();
    await undoButton(page).click();
    expect(await change(page, box)).toEqual(STAYS);
    await expect(handles(page), 'it stays selected').toBeVisible();

    for (const key of ['ArrowRight', 'ArrowRight', 'ArrowDown']) await page.keyboard.press(key);
    const nudged = await change(page, box);
    expect(nudged.x).toBeGreaterThan(nudged.y);
    expect(nudged.y).toBeGreaterThan(0);

    await page.keyboard.press('Delete');
    await expect.poll(async () => (await boxes(page)).length).toBe(0);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await boxes(page)).length).toBe(1);
    await expect(handles(page)).toBeVisible();
    expect((await saved(page)).boxes).toEqual(['box']);
});

test('Wrap Text and Layout options, saved and opened again', async ({ page }) => {
    const box = await withBox(page);
    await page.keyboard.press('Escape');
    await openTab(page, 'Shape');
    await wrapText(page, 'Top and bottom', 'Shape');
    expect((await theBox(page)).wrap).toBe('top_and_bottom');
    expect(await change(page, box)).toEqual(STAYS);
    let { xml } = await saved(page);
    expect(xml).toContain('<wp:wrapTopAndBottom/>');

    await layoutOptions(page).click();
    await expect(wrapNow(page)).toHaveText('Top and bottom');
    await wrapRow(page, 'In line with text').click();
    await expect.poll(async () => (await theBox(page)).floating).toBe(false);
    await expect(handles(page), 'it stays selected').toBeVisible();
    const inline = await theBox(page);
    ({ xml } = await saved(page));
    expect(xml).toContain('<wp:inline ');

    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await theBox(page)).wrap).toBe('top_and_bottom');
    await page.keyboard.press('Control+y');
    await expect.poll(async () => (await theBox(page)).floating).toBe(false);

    const file = await saveFile(page);
    await open(page, file);
    await expect.poll(async () => (await boxes(page)).length).toBe(1);
    const again = await theBox(page);
    expect(again.floating).toBe(false);
    for (const side of ['x', 'y', 'w', 'h'] as const) {
        expect(Math.abs(again.rect[side] - inline.rect[side]), side).toBeLessThan(1);
    }
});

test('a box in a box: each border its own', async ({ page }) => {
    await boot(page);
    await open(page, new Uint8Array(readFileSync(NESTED)));
    await expect.poll(async () => (await boxes(page)).length).toBe(2);
    const [outer, inner] = (await boxes(page)) as [Framed, Framed];
    expect(inner.story_rid).toBe('1@0');

    /* From the body straight to the inner border, and back out by Escape. */
    await click(page, inner, 0.25, 1);
    const small = (await handles(page).boundingBox())!;
    await page.keyboard.press('Delete');
    await expect.poll(async () => (await boxes(page)).length).toBe(1);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await boxes(page)).length).toBe(2);
    await page.keyboard.press('Escape');
    await expect(handles(page)).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(handles(page)).toBeVisible();
    expect((await handles(page).boundingBox())!.width).toBeGreaterThan(small.width + 50);

    /* The outer one takes the inner one along. */
    await pull(page, await on(page, outer, 0.25, 0), 40, 30);
    const [out, inn] = (await boxes(page)) as [Framed, Framed];
    expect(out.rect.x).toBeGreaterThan(outer.rect.x);
    expect(Math.round(out.rect.x - outer.rect.x)).toBe(Math.round(inn.rect.x - inner.rect.x));
    expect(Math.round(out.rect.y - outer.rect.y)).toBe(Math.round(inn.rect.y - inner.rect.y));
});

test('a protected document shows the box selected and keeps it as it is', async ({ page }) => {
    const NS =
        'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" ' +
        'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" ' +
        'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape" ' +
        'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
    const body =
        '<w:p><w:r><w:t>Text</w:t></w:r><w:r><w:drawing>' +
        '<wp:anchor distT="0" distB="0" distL="114300" distR="114300" simplePos="0" ' +
        'relativeHeight="2" behindDoc="0" locked="0" layoutInCell="1" allowOverlap="1">' +
        '<wp:simplePos x="0" y="0"/>' +
        '<wp:positionH relativeFrom="column"><wp:posOffset>914400</wp:posOffset></wp:positionH>' +
        '<wp:positionV relativeFrom="paragraph"><wp:posOffset>457200</wp:posOffset></wp:positionV>' +
        '<wp:extent cx="1828800" cy="914400"/><wp:wrapSquare wrapText="bothSides"/>' +
        '<wp:docPr id="1" name="Text Box 1"/><a:graphic><a:graphicData ' +
        'uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp>' +
        '<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/>' +
        '<a:ext cx="1828800" cy="914400"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom>' +
        '<a:ln><a:solidFill><a:srgbClr val="000000"/></a:solidFill></a:ln></wps:spPr>' +
        '<wps:txbx><w:txbxContent><w:p><w:r><w:t>boxed</w:t></w:r></w:p></w:txbxContent>' +
        '</wps:txbx><wps:bodyPr/></wps:wsp></a:graphicData></a:graphic></wp:anchor>' +
        '</w:drawing></w:r></w:p>';
    const document =
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        `<w:document ${NS}><w:body>${body}</w:body></w:document>`;
    await boot(page);
    await open(page, storedDocx(document, undefined, protectionSettingsXml('readOnly')));
    const box = await theBox(page);

    await pull(page, await on(page, box, 0.25, 0), 60, 40);
    await expect(handles(page)).toHaveAttribute('data-locked', 'true');
    expect(await change(page, box)).toEqual(STAYS);
    await page.keyboard.press('Delete');
    await expect(page.locator('.nge-toast')).toBeVisible();
    expect((await boxes(page)).length).toBe(1);
});
