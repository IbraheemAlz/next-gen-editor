import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { docxOfDocumentXml } from '../src/harness/stored-zip';
import { boot, settle } from './helpers/editor';
import { at, saveXml, type Framed } from './helpers/framed-pictures';
import { clientPoint, images, pixels } from './helpers/images';
import { middle, pull, tool, undoButton } from './helpers/picture-tools';
import { drag, openDocx } from './helpers/tables';
import { click, handles } from './helpers/text-boxes';

/* Issue #1099 — a shape, a line and a group are turned and mirrored with the
 * tools of a picture: the round handle, the Rotate menu on the Shape tab, the
 * angle in "Size and Position". One undo step each, and the saved file opens
 * as the page was. A text box, whose text cannot be turned yet (#166), says so.
 *
 * The page: an arrow, a group (a green square at its left end, a red one at its
 * right end), a text box. Evidence is the colours the worker painted
 * (`probePagePixels`), the engine's rects and the downloaded package. */

const [HEAD] = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/shapes_document.xml', import.meta.url),
    ),
    'utf8',
).split('<w:body>');

test.use({ viewport: { width: 1280, height: 1400 } });

const BLUE = [0, 0, 255];
const GREEN = [0, 160, 0];
const RED = [255, 0, 0];
const PAPER = [255, 255, 255];
const hex = (colour: number[]): string =>
    colour.map((c) => c.toString(16).padStart(2, '0')).join('');

const [W, H] = [1_828_800, 914_400];
const transform = (x: number, y: number, w: number, h: number, space = ''): string =>
    `<a:xfrm><a:off x="${x}" y="${y}"/><a:ext cx="${w}" cy="${h}"/>${space}</a:xfrm>`;
const shape = (frame: string, preset: string, colour: number[], story = ''): string =>
    `<wps:wsp><wps:cNvSpPr/><wps:spPr>${frame}<a:prstGeom prst="${preset}"><a:avLst/></a:prstGeom>` +
    `<a:solidFill><a:srgbClr val="${hex(colour)}"/></a:solidFill><a:ln><a:noFill/></a:ln></wps:spPr>` +
    `${story}<wps:bodyPr/></wps:wsp>`;
const drawing = (id: number, content: string): string =>
    `<w:p><w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0">` +
    `<wp:extent cx="${W}" cy="${H}"/><wp:docPr id="${id}" name="Object ${id}"/><a:graphic>` +
    `<a:graphicData uri="u">${content}</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>`;

const ARROW = drawing(1, shape(transform(0, 0, W, H), 'rightArrow', BLUE));
/* A quarter of the width each, at the ends; the group's own space is as wide
   as it is on the page. */
const GROUP = drawing(
    2,
    '<wpg:wgp><wpg:cNvGrpSpPr/><wpg:grpSpPr>' +
        transform(0, 0, W, H, `<a:chOff x="0" y="0"/><a:chExt cx="${W}" cy="${H}"/>`) +
        '</wpg:grpSpPr>' +
        shape(transform(0, 0, W / 4, H), 'rect', GREEN) +
        shape(transform((3 * W) / 4, 0, W / 4, H), 'rect', RED) +
        '</wpg:wgp>',
);
const BOX = drawing(
    3,
    shape(
        transform(0, 0, W, H),
        'rect',
        PAPER,
        '<wps:txbx><w:txbxContent><w:p><w:r><w:t>words</w:t></w:r></w:p></w:txbxContent></wps:txbx>',
    ),
);

/* A turned object reaches out of its line. */
const ROOM = '<w:p/>'.repeat(5);

const ARROW_AT = 0;
const GROUP_AT = 1;

/** The arrow and the group. */
const shapes = async (page: Page): Promise<Framed[]> => {
    await settle(page);
    const all = (await images(page)) as Framed[];
    return all.sort((a, b) => a.path.steps[0]!.idx - b.path.steps[0]!.idx);
};

async function open(page: Page, docx: Uint8Array): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'shapes.docx', docx);
    await expect.poll(async () => (await shapes(page)).length).toBe(2);
}

async function start(page: Page): Promise<void> {
    await boot(page);
    const objects = [ARROW, GROUP, BOX].join(ROOM);
    const body = `${objects}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>`;
    await open(page, docxOfDocumentXml(`${HEAD}<w:body>${body}</w:body></w:document>`));
}

/** A real click into the shape. The middle of the group is paper, and holds it
 *  all the same. */
async function select(page: Page, index: number): Promise<void> {
    await expect(async () => {
        const c = at((await shapes(page))[index]!, 0.5, 0.5);
        const p = await clientPoint(page, c.x, c.y);
        await page.mouse.click(p.x, p.y);
        await expect(handles(page)).toBeVisible({ timeout: 1_000 });
    }).toPass({ timeout: 15_000 });
}

/** The colour at the shape's own `(fx, fy)`, taken along when it turns. */
async function expectColours(
    page: Page,
    index: number,
    want: Array<[fx: number, fy: number, colour: number[], what: string]>,
): Promise<void> {
    await expect
        .poll(async () => {
            const img = (await shapes(page))[index]!;
            const got = await pixels(
                page,
                want.map(([fx, fy]) => at(img, fx, fy)),
            );
            return want
                .filter(([, , colour], i) =>
                    colour.some((c, k) => Math.abs((got[i]?.[k] ?? -1) - c) > 12),
                )
                .map(([, , colour, what]) => `${what} is not ${colour}`);
        })
        .toEqual([]);
}

/** The arrow points where its own right side is. */
const POINTS_RIGHT: Array<[number, number, number[], string]> = [
    [0.95, 0.5, BLUE, 'the tip'],
    [0.1, 0.5, BLUE, 'the shaft'],
    [0.95, 0.12, PAPER, 'beside the tip'],
    [0.1, 0.12, PAPER, 'beside the shaft'],
];
const GREEN_LEFT: Array<[number, number, number[], string]> = [
    [0.12, 0.5, GREEN, 'the left end'],
    [0.5, 0.5, PAPER, 'the middle'],
    [0.88, 0.5, RED, 'the right end'],
];
const mirrored = (
    want: Array<[number, number, number[], string]>,
): Array<[number, number, number[], string]> => want.map(([x, y, c, what]) => [1 - x, y, c, what]);

const turnOf = async (page: Page, index: number): Promise<number> =>
    (await shapes(page))[index]!.rotation_deg;

test('the round handle turns an arrow, with Shift in steps of 15°, in one step', async ({
    page,
}) => {
    await start(page);
    await expectColours(page, ARROW_AT, POINTS_RIGHT);
    await select(page, ARROW_AT);
    const frame = (await handles(page).boundingBox())!;
    const knob = await middle(page, '.image-rotate');
    const centre = { x: frame.x + frame.width / 2, y: frame.y + frame.height / 2 };
    const angle = (40 * Math.PI) / 180;
    const to = {
        x: centre.x + 200 * Math.sin(angle) - knob.x,
        y: centre.y - 200 * Math.cos(angle) - knob.y,
    };
    await pull(page, '.image-rotate', to.x, to.y, 'Shift');
    await expect.poll(async () => turnOf(page, ARROW_AT)).toBe(45);
    await expectColours(page, ARROW_AT, POINTS_RIGHT);
    await expect(handles(page), 'it stays selected').toBeVisible();

    await page.keyboard.press('Control+z');
    await expect.poll(async () => turnOf(page, ARROW_AT)).toBe(0);
    await expectColours(page, ARROW_AT, POINTS_RIGHT);
    await expect(undoButton(page), 'it was one step').toBeDisabled();
});

test('Rotate on the Shape tab and the angle in the dialog, saved and opened again', async ({
    page,
}) => {
    await start(page);
    await select(page, ARROW_AT);
    await (await tool(page, 'Rotate right 90°', 'Shape')).click();
    await expect.poll(async () => turnOf(page, ARROW_AT)).toBe(90);
    await expectColours(page, ARROW_AT, POINTS_RIGHT);

    const dialog = page.getByRole('dialog', { name: 'Size and Position' });
    await (await tool(page, 'Size and Position…', 'Shape')).click();
    await dialog.getByLabel('Rotation (°)').fill('30');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect.poll(async () => turnOf(page, ARROW_AT)).toBe(30);
    await (await tool(page, 'Flip horizontal', 'Shape')).click();
    /* Mirrored on the page: it leans the other way and points the other way. */
    await expect.poll(async () => turnOf(page, ARROW_AT)).toBe(330);
    await expectColours(page, ARROW_AT, mirrored(POINTS_RIGHT));

    const xml = await saveXml(page);
    expect(xml).toContain('<a:xfrm rot="19800000" flipH="1"><a:off x="0" y="0"/>');
    await open(page, docxOfDocumentXml(xml));
    await expect.poll(async () => turnOf(page, ARROW_AT)).toBe(330);
    await expectColours(page, ARROW_AT, mirrored(POINTS_RIGHT));
    await expectColours(page, GROUP_AT, GREEN_LEFT);
});

test('a group turns as a whole, and is resized as it stands', async ({ page }) => {
    await start(page);
    await expectColours(page, GROUP_AT, GREEN_LEFT);
    await select(page, GROUP_AT);
    await (await tool(page, 'Rotate right 90°', 'Shape')).click();
    await expect.poll(async () => turnOf(page, GROUP_AT)).toBe(90);
    await expectColours(page, GROUP_AT, GREEN_LEFT);
    /* The left end is on top now. */
    const { rect } = (await shapes(page))[GROUP_AT]!;
    const [top] = await pixels(page, [{ x: rect.x + rect.w / 2, y: rect.y - rect.h * 0.4 }]);
    expect(top!.slice(0, 3)).toEqual(GREEN);

    /* The handle at its own right side, which points down, pulled down. */
    const before = (await shapes(page))[GROUP_AT]!;
    await drag(page, at(before, 1, 0.5), at(before, 1.5, 0.5));
    await expect
        .poll(async () => (await shapes(page))[GROUP_AT]!.width_emu / W)
        .toBeCloseTo(1.5, 1);
    await expectColours(page, GROUP_AT, GREEN_LEFT);

    const xml = await saveXml(page);
    expect(xml).toContain('<wpg:grpSpPr><a:xfrm rot="5400000"><a:off x="0" y="0"/>');
    await open(page, docxOfDocumentXml(xml));
    await expect.poll(async () => turnOf(page, GROUP_AT)).toBe(90);
    await expectColours(page, GROUP_AT, GREEN_LEFT);

    await select(page, GROUP_AT);
    /* Mirrored as it is seen: green stays on top, then it goes to the bottom. */
    await (await tool(page, 'Flip horizontal', 'Shape')).click();
    await expect.poll(async () => turnOf(page, GROUP_AT)).toBe(270);
    await expectColours(page, GROUP_AT, mirrored(GREEN_LEFT));
    await (await tool(page, 'Flip vertical', 'Shape')).click();
    await expect.poll(async () => turnOf(page, GROUP_AT)).toBe(90);
    await expectColours(page, GROUP_AT, mirrored(GREEN_LEFT));
});

test('a text box stays upright and says why', async ({ page }) => {
    await start(page);
    const [box] = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'GET_IMAGE_RECTS' });
        return evt.images.filter((im: { text_box?: boolean }) => im.text_box);
    });
    await click(page, box as Framed, 0.25, 0);
    await expect(handles(page)).toBeVisible();
    await expect(page.locator('.image-rotate')).toHaveCount(0);
    const rotate = await tool(page, 'Rotate', 'Shape');
    await expect(rotate).toBeDisabled();
    await expect(rotate).toHaveAttribute('title', /its text cannot be turned yet/);
});
