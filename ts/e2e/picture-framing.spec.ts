import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { drag, openDocx } from './helpers/tables';
import { clientPoint, pixels, waitForImages, type Img } from './helpers/images';

/* Issue #191 — a picture's crop (`<a:srcRect>`), rotation and mirror
 * (`<a:xfrm rot flipH>`) are painted, and working on the picture keeps them.
 *
 * Everything under test goes through the REAL UI: File > Open takes
 * `framed_pictures.docx` (`tools/roundtrip --gen-seed`), the real mouse clicks
 * and drags the picture and its handles, File > Save downloads the package.
 * Evidence is the worker-side pixel read-back (`probePagePixels` — headless
 * Chrome never composites the interactive canvas, CLAUDE.md), the engine's
 * picture rects and the downloaded `word/document.xml`.
 *
 * The picture is one 80 x 40 flag in five 2 in x 1 in frames: the left half
 * red, the right half blue, a green square in the top-left corner (15 % x
 * 30 %), a yellow band along the bottom (15 %). Points are given as fractions
 * of a frame and taken through the frame's own rotation, so the spec does not
 * depend on zoom or on where the line breaks. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/framed_pictures.docx', import.meta.url),
);

test.use({ viewport: { width: 1280, height: 1400 } });

const RED = [208, 32, 32];
const BLUE = [32, 64, 208];
const GREEN = [32, 176, 64];
const YELLOW = [240, 200, 32];
const PAPER = [255, 255, 255];

/** `<a:srcRect>` of the cropped picture, as the source spells it. */
const CROP = '<a:srcRect l="25000" r="25000" b="15000"/>';
/** The frame's size in the file. */
const FRAME = { w: 1_828_800, h: 914_400 };

type Framed = Img & { rotation_deg: number; floating: boolean };

/** The five pictures by paragraph: whole, cropped, turned, padded, tilted. */
async function framed(page: Page): Promise<Framed[]> {
    const all = (await waitForImages(page, 5)) as Framed[];
    return all.sort((a, b) => a.path.steps[0]!.idx - b.path.steps[0]!.idx);
}

/** Page point of the picture's own `(fx, fy)`: a fraction of the unrotated
 *  frame, turned clockwise with it about its centre. */
function at(img: Framed, fx: number, fy: number): { x: number; y: number } {
    const a = (img.rotation_deg * Math.PI) / 180;
    const [dx, dy] = [(fx - 0.5) * img.rect.w, (fy - 0.5) * img.rect.h];
    return {
        x: img.rect.x + img.rect.w / 2 + dx * Math.cos(a) - dy * Math.sin(a),
        y: img.rect.y + img.rect.h / 2 + dx * Math.sin(a) + dy * Math.cos(a),
    };
}

/** The colour under each `(fx, fy)` of picture `index`, waited for: the
 *  bitmap is decoded after the open's own first paint. */
async function expectColours(
    page: Page,
    index: number,
    want: Array<[fx: number, fy: number, colour: number[], what: string]>,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const img = (await framed(page))[index]!;
                const got = await pixels(
                    page,
                    want.map(([fx, fy]) => at(img, fx, fy)),
                );
                return want
                    .filter(([, , colour], i) =>
                        colour.some((c, k) => Math.abs((got[i]?.[k] ?? -1) - c) > 12),
                    )
                    .map(([, , colour, what]) => `${what} is not ${colour}`);
            },
            { message: `picture ${index}`, timeout: 15_000 },
        )
        .toEqual([]);
}

/** The cropped picture shows the flag's middle half without the band: red and
 *  blue up to every edge. An uncropped one shows green at the first point and
 *  yellow at the last two. */
const CROPPED: Array<[number, number, number[], string]> = [
    [0.06, 0.1, RED, 'its top-left corner'],
    [0.42, 0.5, RED, 'left of the middle'],
    [0.58, 0.5, BLUE, 'right of the middle'],
    [0.25, 0.95, RED, 'its lower left edge'],
    [0.75, 0.95, BLUE, 'its lower right edge'],
];

async function openFixture(page: Page): Promise<void> {
    await boot(page);
    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'framed_pictures.docx', new Uint8Array(readFileSync(FIXTURE)));
    await framed(page);
    await settle(page);
}

/** File > Save, the downloaded package's `word/document.xml`. */
async function saveXml(page: Page): Promise<string> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const bytes = new Uint8Array(readFileSync(await (await download).path()));
    return readZipEntry(bytes, 'word/document.xml');
}

/** The `<w:drawing>` elements of a saved part, in document order. */
const drawings = (xml: string): string[] => xml.match(/<w:drawing>.*?<\/w:drawing>/gs) ?? [];

/** A real click on picture `index`; its handles show. */
async function select(page: Page, index: number): Promise<void> {
    await expect(async () => {
        const c = at((await framed(page))[index]!, 0.5, 0.5);
        const p = await clientPoint(page, c.x, c.y);
        await page.mouse.click(p.x, p.y);
        await expect(page.locator('.image-handles')).toBeVisible({ timeout: 1_000 });
    }).toPass({ timeout: 15_000 });
}

/** Drag the handle at `(fx, fy)` of picture `index` along the picture's OWN
 *  axes: `right` along its width, `down` along its height, page device px. */
async function dragHandle(
    page: Page,
    index: number,
    [fx, fy]: [number, number],
    right: number,
    down: number,
): Promise<void> {
    const img = (await framed(page))[index]!;
    await drag(
        page,
        at(img, fx, fy),
        at(img, fx + right / img.rect.w, fy + down / img.rect.h),
    );
}

test('an opened document paints its pictures cropped, turned, padded and mirrored', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const [whole, cropped, turned, padded, tilted] = await framed(page);
    /* The engine reports the unrotated frames and their turns. */
    for (const img of [whole, cropped, turned, padded, tilted]) {
        expect([img!.width_emu, img!.height_emu]).toEqual([FRAME.w, FRAME.h]);
        expect(img!.rect.w / img!.rect.h).toBeCloseTo(2, 2);
    }
    expect([whole, cropped, turned, padded, tilted].map((i) => i!.rotation_deg)).toEqual([
        0, 0, 90, 0, 30,
    ]);

    await expectColours(page, 0, [
        [0.07, 0.15, GREEN, 'the corner square'],
        [0.35, 0.5, RED, 'the left half'],
        [0.75, 0.5, BLUE, 'the right half'],
        [0.5, 0.94, YELLOW, 'the band'],
    ]);
    await expectColours(page, 1, CROPPED);
    /* On its side: the same picture seen along the frame's own axes … */
    await expectColours(page, 2, [
        [0.07, 0.15, GREEN, 'the corner square'],
        [0.35, 0.5, RED, 'the left half'],
        [0.75, 0.5, BLUE, 'the right half'],
        [0.5, 0.94, YELLOW, 'the band'],
    ]);
    /* … and so clockwise on the page: the square top right, the band left. */
    const frame = turned!.rect;
    const centre = { x: frame.x + frame.w / 2, y: frame.y + frame.h / 2 };
    const onPage = await pixels(page, [
        { x: centre.x + frame.h * 0.35, y: centre.y - frame.w * 0.43 },
        { x: centre.x - frame.h * 0.44, y: centre.y },
        /* Beside it, where the frame lay before the turn: paper. */
        { x: frame.x + 2, y: centre.y },
        { x: frame.x + frame.w - 2, y: centre.y },
    ]);
    const colours = onPage.map((px) => px?.slice(0, 3));
    expect(colours).toEqual([GREEN, YELLOW, PAPER, PAPER]);

    /* A quarter of its size padded on every side: the picture fills the
       middle two thirds, the padding is empty. */
    const inner = (f: number): number => 1 / 6 + (f * 2) / 3;
    await expectColours(page, 3, [
        [0.08, 0.5, PAPER, 'the left padding'],
        [0.92, 0.5, PAPER, 'the right padding'],
        [0.5, 0.08, PAPER, 'the top padding'],
        [0.5, 0.92, PAPER, 'the bottom padding'],
        [inner(0.07), inner(0.15), GREEN, 'the corner square'],
        [inner(0.35), inner(0.5), RED, 'the left half'],
        [inner(0.75), inner(0.5), BLUE, 'the right half'],
        [inner(0.5), inner(0.93), YELLOW, 'the band'],
    ]);
    /* Mirrored, then tilted: left and right swap inside the frame. */
    await expectColours(page, 4, [
        [0.93, 0.15, GREEN, 'the corner square'],
        [0.65, 0.5, RED, 'the left half'],
        [0.25, 0.5, BLUE, 'the right half'],
        [0.5, 0.94, YELLOW, 'the band'],
    ]);
});

test('a resize through the handles keeps the crop, on the page and in the file', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    await expectColours(page, 1, CROPPED);
    const before = (await framed(page))[1]!;

    await select(page, 1);
    await dragHandle(page, 1, [1, 1], before.rect.w / 2, before.rect.h / 2);
    await expect
        .poll(async () => (await framed(page))[1]!.width_emu / FRAME.w)
        .toBeCloseTo(1.5, 1);
    const after = (await framed(page))[1]!;
    expect(after.width_emu / after.height_emu).toBeCloseTo(2, 2);
    /* Bigger, and still only the middle of the flag. */
    await expectColours(page, 1, CROPPED);

    const source = drawings(readZipEntry(new Uint8Array(readFileSync(FIXTURE)), 'word/document.xml'));
    const saved = drawings(await saveXml(page));
    expect(saved[1]).toContain(CROP);
    /* Its three extents are the only change; the others are untouched. */
    const size = (w: number, h: number): string => `cx="${w}" cy="${h}"`;
    expect(saved).toEqual([
        source[0],
        source[1]!.replaceAll(size(FRAME.w, FRAME.h), size(after.width_emu, after.height_emu)),
        ...source.slice(2),
    ]);
});

test('a tilted picture is clicked on its own shape, resized along its own axes and dragged', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const handles = page.locator('.image-handles');
    const before = (await framed(page))[4]!;

    /* Beside the picture: once inside its bounding box, once inside the frame
       as it lay before the turn. Nothing to select in either place. */
    const { x, y, w, h } = before.rect;
    for (const [px, py] of [
        [x + 2, y + h + w / 6],
        [x + w - 3, y + 3],
    ] as const) {
        const beside = await clientPoint(page, px, py);
        await page.mouse.click(beside.x, beside.y);
        await settle(page);
        await expect(handles).toHaveCount(0);
    }

    await select(page, 4);
    await expect(handles).toHaveCSS('transform', /^matrix\(0\.866\d*, 0\.5/);

    /* The handle on its own right side, pulled along its own width. */
    await dragHandle(page, 4, [1, 0.5], before.rect.w / 2, 0);
    await expect
        .poll(async () => (await framed(page))[4]!.width_emu / FRAME.w)
        .toBeCloseTo(1.5, 1);
    const wide = (await framed(page))[4]!;
    expect(wide.height_emu).toBe(FRAME.h);
    expect(wide.rotation_deg).toBe(30);
    await expectColours(page, 4, [
        [0.93, 0.15, GREEN, 'the corner square'],
        [0.65, 0.5, RED, 'the left half'],
        [0.25, 0.5, BLUE, 'the right half'],
    ]);

    /* The body, dragged up and to the left. */
    await select(page, 4);
    const from = at(wide, 0.5, 0.5);
    const [dx, dy] = [-before.rect.w / 2, before.rect.h / 4];
    await drag(page, from, { x: from.x + dx, y: from.y + dy });
    await expect
        .poll(async () => {
            const now = (await framed(page))[4]!;
            return [now.rect.x - wide.rect.x, now.rect.y - wide.rect.y].map((v, i) =>
                Math.abs(v - [dx, dy][i]!) < 2 ? 'moved' : `off by ${v}`,
            );
        })
        .toEqual(['moved', 'moved']);

    const [drawing] = drawings(await saveXml(page)).slice(4);
    expect(drawing).toContain('<a:xfrm rot="1800000" flipH="1">');
    expect(drawing).toContain(`<wp:extent cx="${wide.width_emu}" cy="${FRAME.h}"/>`);
    expect(drawing).toContain('descr="The mirrored flag, tilted"');
    expect(drawing).not.toContain('<wp:align>');
});

test('a picture on its side is resized by the handle that pulls the way it stands', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = (await framed(page))[2]!;
    await select(page, 2);
    /* A quarter turn: the frame's right-hand handle stands at the bottom. */
    const handle = page.locator('.image-handle--e');
    await expect(handle).toHaveCSS('cursor', 'ns-resize');
    const box = (await handle.boundingBox())!;
    const bottom = at(before, 1, 0.5);
    const client = await clientPoint(page, bottom.x, bottom.y);
    expect(Math.abs(box.x + box.width / 2 - client.x)).toBeLessThan(2);
    expect(Math.abs(box.y + box.height / 2 - client.y)).toBeLessThan(2);

    /* Pulled DOWN the page: wider in the picture's own terms. */
    await drag(page, bottom, { x: bottom.x, y: bottom.y + before.rect.w / 4 });
    await expect
        .poll(async () => (await framed(page))[2]!.width_emu / FRAME.w)
        .toBeCloseTo(1.25, 1);
    const after = (await framed(page))[2]!;
    expect(after.height_emu).toBe(FRAME.h);
    /* It still stands on the baseline, inside its line: the bounding box grew
       downwards with the line, the picture did not slide out of it. */
    const top = (img: Framed): number => img.rect.y + img.rect.h / 2 - img.rect.w / 2;
    expect(Math.abs(top(after) - top(before))).toBeLessThan(2);

    const saved = drawings(await saveXml(page));
    /* The bounding box's share of `effectExtent` follows the new width. */
    const spill = (after.width_emu - FRAME.h) / 2;
    expect(saved[2]).toContain('<a:xfrm rot="5400000">');
    expect(saved[2]).toMatch(/<wp:effectExtent l="0" t="(\d+)" r="0" b="\1"\/>/);
    const t = Number(/<wp:effectExtent l="0" t="(\d+)"/.exec(saved[2]!)![1]);
    expect(Math.abs(t - spill)).toBeLessThanOrEqual(1);
});
