import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { drag, openDocx } from './helpers/tables';
import { clientPoint, pixels, waitForImages, type Img } from './helpers/images';
import { docxOfDocumentXml } from '../src/harness/stored-zip';

/* Issue #856 — shapes, lines, groups and VML are drawn, not grey boxes, and a
 * shape is worked with as a picture is.
 *
 * Everything goes through the REAL UI: File > Open takes the text fixture
 * `shapes_document.xml` as a package, the real mouse clicks and drags, the
 * keyboard deletes and undoes, File > Save downloads the result. Evidence is
 * the worker-side pixel read-back (headless Chrome never composites the
 * interactive canvas, CLAUDE.md) and the downloaded `word/document.xml`. */

const DOCUMENT = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/shapes_document.xml', import.meta.url),
    ),
    'utf8',
);

test.use({ viewport: { width: 1280, height: 1400 } });

const BLUE = [0x44, 0x72, 0xc4];
const ORANGE = [0xed, 0x7d, 0x31];
const PAPER = [255, 255, 255];

/** The objects selected like pictures: every shape but the two that hold a
 *  text box's story. */
const SHAPES = 21;

async function shapes(page: Page): Promise<Img[]> {
    const all = await waitForImages(page, SHAPES);
    return all.sort((a, b) => a.path.steps[0]!.idx - b.path.steps[0]!.idx || a.at - b.at);
}

/** The point `(fx, fy)` of an object's frame, page device px. */
const at = (img: Img, fx: number, fy: number): { x: number; y: number } => ({
    x: img.rect.x + fx * img.rect.w,
    y: img.rect.y + fy * img.rect.h,
});

/** Each point's colour, waited for: the open answers before its paint. */
async function expectColours(
    page: Page,
    want: Array<[what: string, point: { x: number; y: number }, colour: number[]]>,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const got = await pixels(
                    page,
                    want.map(([, point]) => point),
                );
                return want
                    .filter(([, , colour], i) =>
                        colour.some((c, k) => Math.abs((got[i]?.[k] ?? -1) - c) > 6),
                    )
                    .map(([what, , colour], i) => `${what}: ${got[i]} is not ${colour}`);
            },
            { timeout: 15_000 },
        )
        .toEqual([]);
}

async function open(page: Page): Promise<Img[]> {
    await boot(page);
    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'shapes.docx', docxOfDocumentXml(DOCUMENT));
    const all = await shapes(page);
    await settle(page);
    return all;
}

async function select(page: Page, img: Img): Promise<void> {
    await expect(async () => {
        const c = at(img, 0.5, 0.5);
        const p = await clientPoint(page, c.x, c.y);
        await page.mouse.click(p.x, p.y);
        await expect(page.locator('.image-handles')).toBeVisible({ timeout: 1_000 });
    }).toPass({ timeout: 15_000 });
}

test('an opened document paints its shapes with their outline and colour', async ({ page }) => {
    test.setTimeout(60_000);
    const all = await open(page);
    const [rect, round, ellipse, triangle, arrow, star] = all;
    const [gradient, dashed, , line, group, oval, yellow, rule] = all.slice(10);
    const middle = (img: Img): { x: number; y: number } => at(img, 0.5, 0.5);
    await expectColours(page, [
        ['the rectangle', middle(rect!), BLUE],
        ['its corner', at(rect!, 0.03, 0.05), BLUE],
        ['the round rectangle', middle(round!), BLUE],
        ['the corner it rounds off', at(round!, 0.015, 0.02), PAPER],
        ['the ellipse', middle(ellipse!), BLUE],
        ['beside the ellipse', at(ellipse!, 0.05, 0.05), PAPER],
        ['the triangle', middle(triangle!), BLUE],
        ['beside its tip', at(triangle!, 0.2, 0.2), PAPER],
        ['the arrow', middle(arrow!), BLUE],
        ['above its shaft', at(arrow!, 0.2, 0.1), PAPER],
        ['the star', middle(star!), ORANGE],
        ['between its points', at(star!, 0.2, 0.15), PAPER],
        ['inside the dashed frame', middle(dashed!), PAPER],
        ['beside the line', at(line!, 0.8, 0.2), PAPER],
        ['the ellipse of the group', at(group!, 0.25, 0.5), [0xa5, 0xa5, 0xa5]],
        ['the rectangle of the group', at(group!, 0.75, 0.5), [0x5b, 0x9b, 0xd5]],
        ['above it', at(group!, 0.75, 0.1), PAPER],
        ['the VML oval', middle(oval!), [0x92, 0xd0, 0x50]],
        ['the VML round rectangle', middle(yellow!), [255, 255, 0]],
        ['the horizontal line', middle(rule!), [0xa0, 0xa0, 0xa0]],
    ]);
    /* Lighter at the top, green at the bottom. */
    const [top, bottom] = await pixels(page, [at(gradient!, 0.5, 0.1), at(gradient!, 0.5, 0.95)]);
    expect(top![0]).toBeGreaterThan(230);
    expect(bottom![0]).toBeLessThan(130);
});

test('a shape is selected, resized, deleted and brought back like a picture', async ({ page }) => {
    test.setTimeout(60_000);
    const [rect] = await open(page);
    /* What the resize will cover: the paper below the first row. */
    const grown = { x: rect!.rect.x + rect!.rect.w * 1.2, y: rect!.rect.y + rect!.rect.h * 1.4 };

    await select(page, rect!);
    await drag(page, at(rect!, 1, 1), at(rect!, 1.5, 1.5));
    await expect
        .poll(async () => (await shapes(page))[0]!.width_emu / rect!.width_emu)
        .toBeCloseTo(1.5, 1);
    const wide = (await shapes(page))[0]!;
    await expectColours(page, [
        ['the grown rectangle', at(wide, 0.95, 0.95), BLUE],
        ['where nothing was', grown, BLUE],
    ]);
    await page.keyboard.press('Control+z');
    await expect
        .poll(async () => (await shapes(page))[0]!.width_emu)
        .toBe(rect!.width_emu);

    await select(page, (await shapes(page))[0]!);
    await page.keyboard.press('Delete');
    await waitForImages(page, SHAPES - 1);
    await expectColours(page, [['the next shape in its place', at(rect!, 0.015, 0.02), PAPER]]);
    await page.keyboard.press('Control+z');
    const back = await shapes(page);
    await expectColours(page, [['the corner again', at(back[0]!, 0.03, 0.05), BLUE]]);

    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const bytes = new Uint8Array(readFileSync(await (await download).path()));
    expect(readZipEntry(bytes, 'word/document.xml')).toBe(DOCUMENT);
});
