import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, settle } from './helpers/editor';
import {
    BLUE,
    FIXTURE,
    FRAME,
    RED,
    drawings,
    expectColours,
    framed,
    saveXml,
    select,
    type Framed,
} from './helpers/framed-pictures';
import { cropLayer, handle, middle, pull, share, startCrop, tool } from './helpers/picture-tools';
import { openDocx } from './helpers/tables';
import { appendStoredEntry, zipEntries } from './zip-append';

/* Issue #1338 — a picture with a border is painted as a drawing, and that
 * drawing holds its crop. The tools of a picture change ONE part of what the
 * list of pictures says and send all of it back, so a crop the list does not
 * know is a crop the next turn takes away.
 *
 * `framed_pictures.docx` with a border around two of its flags: the cropped one
 * in the line, and the floating one (tilted by 30 degrees, mirrored), which is
 * cropped the same way. A cropped flag is red and blue up to every edge; the
 * green corner and the yellow band are what the crop hides. */

test.use({ viewport: { width: 1280, height: 1400 } });

const DEGREE = 60_000;
const PURPLE = [192, 0, 192];
const BORDER_EMU = 76_200;
const BORDER =
    `<a:ln w="${BORDER_EMU}"><a:solidFill><a:srgbClr val="C000C0"/></a:solidFill>` +
    '<a:miter lim="800000"/></a:ln>';
const CROP = '<a:srcRect l="25000" r="25000" b="15000"/>';
const RECT = '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>';
const IN_LINE = 1;
const FLOATING = 4;

const PARTS = zipEntries(new Uint8Array(readFileSync(FIXTURE)));

/** The fixture's `word/document.xml` with both borders and both crops. */
const DOCUMENT = ((): string => {
    const xml = new TextDecoder().decode(PARTS.get('word/document.xml')!());
    return drawings(xml).reduce((all, flag, i) => {
        if (i !== IN_LINE && i !== FLOATING) return all;
        const cropped = flag.replace('<a:srcRect/>', CROP);
        return all.replace(flag, cropped.replace(RECT, `${RECT}${BORDER}`));
    }, xml);
})();

/** The same with the paragraph of the cropped flag in a cell whose text runs
 *  up. Its margins of 10 pt hold the border, for which the file asks no room in
 *  the line (issue #1276). */
const MARGINS = ['top', 'left', 'bottom', 'right'].map((s) => `<w:${s} w:w="200" w:type="dxa"/>`);
const IN_TURNED_TEXT = DOCUMENT.replace(
    /<w:p><w:r><w:t xml:space="preserve">Cropped .*?<\/w:p>/s,
    (paragraph) =>
        '<w:tbl><w:tblPr><w:tblLayout w:type="fixed"/></w:tblPr>' +
        '<w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid>' +
        '<w:tr><w:trPr><w:trHeight w:val="3800"/></w:trPr><w:tc><w:tcPr>' +
        `<w:tcW w:w="5000" w:type="dxa"/><w:tcMar>${MARGINS.join('')}</w:tcMar>` +
        `<w:textDirection w:val="btLr"/></w:tcPr>${paragraph}</w:tc></w:tr></w:tbl>`,
);

async function opened(page: Page, xml: string): Promise<Framed[]> {
    let zip: Uint8Array = new Uint8Array(22);
    new DataView(zip.buffer).setUint32(0, 0x06054b50, true);
    for (const [name, read] of PARTS) {
        const document = name === 'word/document.xml';
        zip = appendStoredEntry(zip, name, document ? new TextEncoder().encode(xml) : read());
    }
    await boot(page);
    await openDocx(page, 'bordered.docx', zip);
    const pictures = await framed(page);
    await settle(page);
    return pictures;
}

type Seen = Parameters<typeof expectColours>[2];

/** What the crop of the file leaves of the flag … */
const HALVES: Seen = [
    [0.06, 0.1, RED, 'its corner'],
    [0.42, 0.5, RED, 'left of the middle'],
    [0.58, 0.5, BLUE, 'right of the middle'],
    [0.25, 0.95, RED, 'its lower left edge'],
    [0.75, 0.95, BLUE, 'its lower right edge'],
];
/** … and without another eighth of it on the right. */
const THIRDS: Seen = [
    [0.06, 0.1, RED, 'its corner'],
    [0.6, 0.5, RED, 'left of the middle of the flag'],
    [0.74, 0.5, BLUE, 'right of it'],
    [0.3, 0.95, RED, 'its lower left edge'],
    [0.9, 0.95, BLUE, 'its lower right edge'],
];
const mirrored = (part: Seen): Seen => part.map(([x, y, colour, what]) => [1 - x, y, colour, what]);

/** Picture `i` shows `part` of the flag, and its border on every side. */
async function shows(page: Page, i: number, part: Seen): Promise<void> {
    const { width_emu, height_emu } = (await framed(page))[i]!;
    const [dx, dy] = [BORDER_EMU / 2 / width_emu, BORDER_EMU / 2 / height_emu];
    await expectColours(page, i, [
        ...part,
        [-dx, 0.5, PURPLE, 'the border on its left'],
        [1 + dx, 0.5, PURPLE, 'the border on its right'],
        [0.5, -dy, PURPLE, 'the border above it'],
        [0.5, 1 + dy, PURPLE, 'the border below it'],
    ]);
}

/** How far picture `i` is turned as it is seen, whole degrees. */
const turn = async (page: Page, i: number): Promise<number> =>
    Math.round((await framed(page))[i]!.rotation_deg);

/** Drags the turn handle until the picture is seen turned by `deg`. */
async function turnTo(page: Page, i: number, deg: number): Promise<void> {
    const box = (await page.locator('.image-handles').boundingBox())!;
    const centre = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    const knob = await middle(page, '.image-rotate');
    const a = (deg * Math.PI) / 180;
    const to = { x: centre.x + 200 * Math.sin(a), y: centre.y - 200 * Math.cos(a) };
    await pull(page, '.image-rotate', to.x - knob.x, to.y - knob.y, 'Shift');
    await expect.poll(() => turn(page, i)).toBe(deg);
}

/** Crops a quarter of the frame off the picture's own right side. */
async function cropRight(page: Page, i: number): Promise<Framed> {
    const was = (await framed(page))[i]!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const [quarter, a] = [was.rect.w / dpr / 4, (was.rotation_deg * Math.PI) / 180];
    await startCrop(page);
    await pull(page, handle('e'), -quarter * Math.cos(a), -quarter * Math.sin(a));
    await page.keyboard.press('Enter');
    await expect(cropLayer(page)).toHaveCount(0);
    const now = (await framed(page))[i]!;
    share(now.framing?.crop_right, 37_500);
    const { crop_right } = now.framing!;
    expect(now.framing, 'nothing else about it').toEqual({ ...was.framing, crop_right });
    expect(now.width_emu / FRAME.w).toBeCloseTo(0.75, 1);
    expect(now.height_emu).toBe(FRAME.h);
    await shows(page, i, THIRDS);
    return now;
}

/** The saved file has picture `i` turned by `deg`, with both crops and its
 *  border, and all the others as they were. */
async function savedWith(page: Page, i: number, deg: number, xml: string): Promise<void> {
    const { crop_right } = (await framed(page))[i]!.framing!;
    const saved = drawings(await saveXml(page));
    expect(saved[i]).toContain(`<a:srcRect l="25000" r="${crop_right}" b="15000"/>`);
    expect(saved[i]).toContain(`<a:xfrm rot="${deg * DEGREE}"`);
    expect(saved[i]).toContain(`${RECT}${BORDER}`);
    const others = (all: string[]): string[] => all.filter((_, n) => n !== i);
    expect(others(saved)).toEqual(others(drawings(xml)));
}

test('a picture with a border keeps its crop when it is turned, and both when it is cropped again', async ({
    page,
}) => {
    test.slow();
    const before = (await opened(page, DOCUMENT))[IN_LINE]!;
    await shows(page, IN_LINE, HALVES);

    /* The handle, then the ribbon, then the black handles. */
    await select(page, IN_LINE);
    await turnTo(page, IN_LINE, 45);
    await shows(page, IN_LINE, HALVES);
    await (await tool(page, 'Rotate right 90°')).click();
    await expect.poll(() => turn(page, IN_LINE)).toBe(135);
    await shows(page, IN_LINE, HALVES);
    await cropRight(page, IN_LINE);
    await savedWith(page, IN_LINE, 135, DOCUMENT);

    /* Three steps, undone one by one. */
    const state = async (): Promise<unknown> => {
        const { rotation_deg, framing } = (await framed(page))[IN_LINE]!;
        return [Math.round(rotation_deg), framing?.crop_right];
    };
    for (const deg of [135, 45, 0]) {
        await page.keyboard.press('Control+z');
        await expect.poll(state).toEqual([deg, 25_000]);
    }
    expect((await framed(page))[IN_LINE]).toEqual(before);
    await shows(page, IN_LINE, HALVES);
});

test('so does one that floats, tilted and mirrored', async ({ page }) => {
    test.slow();
    await opened(page, DOCUMENT);
    expect(await turn(page, FLOATING)).toBe(30);
    await shows(page, FLOATING, mirrored(HALVES));

    await select(page, FLOATING);
    await turnTo(page, FLOATING, 60);
    await shows(page, FLOATING, mirrored(HALVES));
    await (await tool(page, 'Rotate left 90°')).click();
    await expect.poll(() => turn(page, FLOATING)).toBe(330);
    await shows(page, FLOATING, mirrored(HALVES));
    await savedWith(page, FLOATING, 330, DOCUMENT);
});

test('and one in text that runs up, which turns it as well', async ({ page }) => {
    test.slow();
    await opened(page, IN_TURNED_TEXT);
    expect(await turn(page, IN_LINE), 'as it is seen').toBe(270);
    await shows(page, IN_LINE, HALVES);

    /* An eighth of a turn from there is an eighth of a turn of its own. */
    await select(page, IN_LINE);
    await turnTo(page, IN_LINE, 315);
    expect((await framed(page))[IN_LINE]!.framing?.rotation).toBe(45 * DEGREE);
    await shows(page, IN_LINE, HALVES);
    await cropRight(page, IN_LINE);
    await savedWith(page, IN_LINE, 45, IN_TURNED_TEXT);
});
