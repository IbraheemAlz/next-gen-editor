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
 * cropped the same way. Whoever sees a cropped one sees red and blue up to
 * every edge; the green corner and the yellow band are what the crop hides. */

test.use({ viewport: { width: 1280, height: 1400 } });

const PURPLE = [192, 0, 192];
const BORDER_EMU = 76_200;
const BORDER =
    `<a:ln w="${BORDER_EMU}"><a:solidFill><a:srgbClr val="C000C0"/></a:solidFill>` +
    '<a:miter lim="800000"/></a:ln>';
const CROP = '<a:srcRect l="25000" r="25000" b="15000"/>';
const RECT = '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>';
const IN_LINE = 1;
const FLOATING = 4;

const source = (): string[] => drawings(new TextDecoder().decode(document()));

/** The fixture's `word/document.xml` with both borders and both crops. */
function document(): Uint8Array {
    const xml = new TextDecoder().decode(
        zipEntries(new Uint8Array(readFileSync(FIXTURE))).get('word/document.xml')!(),
    );
    const flags = drawings(xml);
    const bordered = flags.map((flag, i) => {
        if (i !== IN_LINE && i !== FLOATING) return flag;
        return flag.replace('<a:srcRect/>', CROP).replace(RECT, `${RECT}${BORDER}`);
    });
    return new TextEncoder().encode(flags.reduce((all, flag, i) => all.replace(flag, bordered[i]!), xml));
}

function file(): Uint8Array {
    let zip: Uint8Array = new Uint8Array(22);
    new DataView(zip.buffer).setUint32(0, 0x06054b50, true);
    for (const [name, read] of zipEntries(new Uint8Array(readFileSync(FIXTURE)))) {
        zip = appendStoredEntry(zip, name, name === 'word/document.xml' ? document() : read());
    }
    return zip;
}

type Seen = Parameters<typeof expectColours>[2];

/** The border, the same width on every side of picture `img`. */
function border(img: Framed): Seen {
    const [dx, dy] = [BORDER_EMU / 2 / img.width_emu, BORDER_EMU / 2 / img.height_emu];
    return [
        [-dx, 0.5, PURPLE, 'the border on its left'],
        [1 + dx, 0.5, PURPLE, 'the border on its right'],
        [0.5, -dy, PURPLE, 'the border above it'],
        [0.5, 1 + dy, PURPLE, 'the border below it'],
    ];
}

/** Picture `i` shows its part of the flag, in its border. */
async function shows(page: Page, i: number, part: Seen): Promise<void> {
    await expectColours(page, i, [...part, ...border((await framed(page))[i]!)]);
}

const HALVES: Seen = [
    [0.06, 0.1, RED, 'its corner'],
    [0.42, 0.5, RED, 'left of the middle'],
    [0.58, 0.5, BLUE, 'right of the middle'],
    [0.25, 0.95, RED, 'its lower left edge'],
    [0.75, 0.95, BLUE, 'its lower right edge'],
];
const mirrored = (part: Seen): Seen => part.map(([x, y, colour, what]) => [1 - x, y, colour, what]);

const turn = async (page: Page, i: number): Promise<number> => (await framed(page))[i]!.rotation_deg;

/** Drags the turn handle to `deg`, in steps of 15 degrees. */
async function turnTo(page: Page, i: number, deg: number): Promise<void> {
    const box = (await page.locator('.image-handles').boundingBox())!;
    const centre = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
    const knob = await middle(page, '.image-rotate');
    const a = (deg * Math.PI) / 180;
    const to = { x: centre.x + 200 * Math.sin(a), y: centre.y - 200 * Math.cos(a) };
    await pull(page, '.image-rotate', to.x - knob.x, to.y - knob.y, 'Shift');
    await expect.poll(() => turn(page, i)).toBe(deg);
}

async function opened(page: Page): Promise<Framed[]> {
    await boot(page);
    await openDocx(page, 'bordered.docx', file());
    const before = await framed(page);
    await settle(page);
    return before;
}

test('a picture with a border keeps its crop when it is turned, and both when it is cropped again', async ({
    page,
}) => {
    test.setTimeout(60_000);
    const before = (await opened(page))[IN_LINE]!;
    await shows(page, IN_LINE, HALVES);

    /* The handle, then the ribbon. */
    await select(page, IN_LINE);
    await turnTo(page, IN_LINE, 45);
    await shows(page, IN_LINE, HALVES);
    await (await tool(page, 'Rotate right 90°')).click();
    await expect.poll(() => turn(page, IN_LINE)).toBe(135);
    await shows(page, IN_LINE, HALVES);

    /* A quarter of the frame off its own right side: an eighth of the flag. */
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const [quarter, a] = [before.rect.w / dpr / 4, (135 * Math.PI) / 180];
    await startCrop(page);
    await pull(page, handle('e'), -quarter * Math.cos(a), -quarter * Math.sin(a));
    await page.keyboard.press('Enter');
    await expect(cropLayer(page)).toHaveCount(0);
    const after = (await framed(page))[IN_LINE]!;
    share(after.framing?.crop_right, 37_500);
    expect(after.framing).toMatchObject({ crop_left: 25_000, crop_top: 0, crop_bottom: 15_000 });
    expect(after.rotation_deg).toBe(135);
    expect(after.width_emu / FRAME.w).toBeCloseTo(0.75, 1);
    expect(after.height_emu).toBe(FRAME.h);
    /* Two thirds red, one third blue. */
    await shows(page, IN_LINE, [
        [0.06, 0.1, RED, 'its corner'],
        [0.6, 0.5, RED, 'left of the middle of the flag'],
        [0.74, 0.5, BLUE, 'right of it'],
        [0.3, 0.95, RED, 'its lower left edge'],
        [0.9, 0.95, BLUE, 'its lower right edge'],
    ]);

    /* The file says the same, and nothing about the other pictures. */
    const saved = drawings(await saveXml(page));
    const { crop_right } = after.framing!;
    expect(saved[IN_LINE]).toContain(`<a:srcRect l="25000" r="${crop_right}" b="15000"/>`);
    expect(saved[IN_LINE]).toContain('<a:xfrm rot="8100000">');
    expect(saved[IN_LINE]).toContain(`${RECT}${BORDER}`);
    const others = (all: string[]): string[] => all.filter((_, i) => i !== IN_LINE);
    expect(others(saved)).toEqual(others(source()));

    /* Three steps, undone one by one. */
    for (const [deg, right] of [
        [135, 25_000],
        [45, 25_000],
        [0, 25_000],
    ]) {
        await page.keyboard.press('Control+z');
        await expect.poll(() => turn(page, IN_LINE)).toBe(deg);
        expect((await framed(page))[IN_LINE]!.framing?.crop_right).toBe(right);
    }
    expect((await framed(page))[IN_LINE]).toEqual(before);
    await shows(page, IN_LINE, HALVES);
});

test('so does one that floats, tilted and mirrored', async ({ page }) => {
    test.setTimeout(60_000);
    const before = (await opened(page))[FLOATING]!;
    expect(before).toMatchObject({ rotation_deg: 30, floating: true });
    await shows(page, FLOATING, mirrored(HALVES));

    await select(page, FLOATING);
    await turnTo(page, FLOATING, 60);
    await shows(page, FLOATING, mirrored(HALVES));
    await (await tool(page, 'Rotate left 90°')).click();
    await expect.poll(() => turn(page, FLOATING)).toBe(330);
    await shows(page, FLOATING, mirrored(HALVES));

    const saved = drawings(await saveXml(page))[FLOATING]!;
    expect(saved).toContain(CROP);
    expect(saved).toContain('rot="19800000"');
    expect(saved).toContain(`${RECT}${BORDER}`);
});
