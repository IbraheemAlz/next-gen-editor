import { test, expect, type Page } from '@playwright/test';
import { settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { clientPoint, dispatch, pixels } from './helpers/images';
import { saveFile } from './helpers/files';
import { drag, openDocx } from './helpers/tables';
import {
    BLUE,
    FRAME,
    GREEN,
    PAPER,
    RED,
    YELLOW,
    at,
    drawings,
    expectColours,
    framed,
    openFixture,
    saveXml,
    select,
    type Framed,
} from './helpers/framed-pictures';
import {
    UNFRAMED,
    cropLayer,
    handle,
    layoutOptions,
    middle,
    pull,
    share,
    startCrop,
    tool,
    undoButton,
} from './helpers/picture-tools';

/* Issue #853 — crop, turn, mirror, "Size and Position" and Reset of a
 * picture, through the real mouse and keyboard: the ribbon's Picture tab, the
 * black crop handles, the rotation handle, the arrow keys. Every tool is one
 * undo step, and undoing it gives back exactly what was there.
 *
 * What is checked: the engine's picture rects, the pixels the worker painted
 * (`probePagePixels`), the DOM of the crop overlay, and the saved package. */

test.use({ viewport: { width: 1280, height: 1400 } });

/** What a picture is, without where it was painted from. */
const state = (pictures: Framed[]): unknown =>
    pictures.map((p) => ({
        path: p.path,
        at: p.at,
        rect: p.rect,
        size: [p.width_emu, p.height_emu],
        framing: p.framing,
        rotation: p.rotation_deg,
    }));

/** One Ctrl+Z gives back exactly `before`, and it was the only step. */
async function undoesTo(page: Page, before: Framed[]): Promise<void> {
    await page.keyboard.press('Control+z');
    await expect.poll(async () => state(await framed(page))).toEqual(state(before));
    await expect(undoButton(page), 'it was one step').toBeDisabled();
}

test('Crop: a black handle dragged inward, Enter keeps it, one undo gives the picture back', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const [w, h] = [before[0]!.rect.w / dpr, before[0]!.rect.h / dpr];
    await select(page, 0);
    await startCrop(page);
    await expect(await tool(page, 'Crop')).toHaveAttribute('aria-pressed', 'true');
    await expect(page.locator('.image-handles'), 'the resize handles make room').toHaveCount(0);
    await expect(page.locator('.image-crop__handle')).toHaveCount(8);

    /* The right quarter off, then the bottom fifth. The picture stays whole
       and dimmed around the part that is kept, and the document waits. */
    await pull(page, handle('e'), -w / 4, 0);
    await pull(page, handle('s'), 0, -h / 5);
    const [layer, kept, whole] = await Promise.all(
        ['.image-crop', '.image-crop__window', '.image-crop__picture'].map(async (s) =>
            (await page.locator(s).boundingBox())!,
        ),
    );
    expect(kept!.width / layer!.width).toBeCloseTo(0.75, 1);
    expect(kept!.height / layer!.height).toBeCloseTo(0.8, 1);
    expect(whole!.width).toBeCloseTo(layer!.width, 0);
    expect(state(await framed(page)), 'nothing is written yet').toEqual(state(before));

    await page.keyboard.press('Enter');
    await expect(cropLayer(page)).toHaveCount(0);
    await expect(page.locator('.image-handles'), 'it stays selected').toBeVisible();
    const after = (await framed(page))[0]!;
    share(after.framing?.crop_right, 25_000);
    share(after.framing?.crop_bottom, 20_000);
    share(after.framing?.crop_left, 0);
    share(after.framing?.crop_top, 0);
    expect(after.width_emu / FRAME.w).toBeCloseTo(0.75, 1);
    expect(after.height_emu / FRAME.h).toBeCloseTo(0.8, 1);
    /* Two thirds red, one third blue, and no band. */
    await expectColours(page, 0, [
        [0.07, 0.15, GREEN, 'the corner square'],
        [0.6, 0.5, RED, 'left of the middle of the flag'],
        [0.74, 0.5, BLUE, 'right of it'],
        [0.3, 0.95, RED, 'the lower edge'],
    ]);

    /* The text did not get the Enter. */
    expect(await framed(page)).toHaveLength(5);
    await undoesTo(page, before);
    await expect(page.locator('.image-handles'), 'and it is selected still').toBeVisible();
    await expectColours(page, 0, [
        [0.5, 0.94, YELLOW, 'the band'],
        [0.95, 0.5, BLUE, 'the right edge'],
    ]);

    await page.keyboard.press('Control+y');
    await expect
        .poll(async () => (await framed(page))[0]!.framing)
        .toEqual(after.framing);
});

test('a crop ends with Escape or a click outside; one that changes nothing is no step', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 0);

    /* Opened and closed: nothing. */
    await startCrop(page);
    await page.keyboard.press('Escape');
    await expect(cropLayer(page)).toHaveCount(0);
    await expect(page.locator('.image-handles')).toBeVisible();
    await expect(undoButton(page)).toBeDisabled();

    /* Escape finishes in Word, it does not take the crop back. */
    await startCrop(page);
    await pull(page, handle('w'), 40, 0);
    await page.keyboard.press('Escape');
    await expect(cropLayer(page)).toHaveCount(0);
    await expect
        .poll(async () => (await framed(page))[0]!.framing?.crop_left ?? 0)
        .toBeGreaterThan(10_000);
    /* The right edge stayed where it was in the picture. */
    share((await framed(page))[0]!.framing?.crop_right, 0);
    await undoesTo(page, before);

    /* A click on the paper beside the picture. */
    await startCrop(page);
    await pull(page, handle('n'), 0, 20);
    const beside = before[0]!.rect;
    const p = await clientPoint(page, beside.x + beside.w * 1.5, beside.y + beside.h / 2);
    await page.mouse.click(p.x, p.y);
    await expect(cropLayer(page)).toHaveCount(0);
    await expect
        .poll(async () => (await framed(page))[0]!.framing?.crop_top ?? 0)
        .toBeGreaterThan(10_000);
    await expect(page.locator('.image-handles'), 'the click went to the text').toHaveCount(0);
    await undoesTo(page, before);
});

test('typing ends a crop and then types; a tool ends it and does its work, a step each', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 0);
    await startCrop(page);
    await pull(page, handle('e'), -48, 0);
    await (await tool(page, 'Rotate right 90°')).click();
    await expect(cropLayer(page)).toHaveCount(0);
    await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(90);
    expect((await framed(page))[0]!.framing?.crop_right ?? 0).toBeGreaterThan(20_000);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(0);
    expect((await framed(page))[0]!.framing?.crop_right ?? 0).toBeGreaterThan(20_000);
    await undoesTo(page, before);

    await startCrop(page);
    await pull(page, handle('e'), -48, 0);
    await page.keyboard.type('x');
    await expect(cropLayer(page)).toHaveCount(0);
    await settle(page);
    expect((await framed(page))[0]!.framing?.crop_right ?? 0).toBeGreaterThan(20_000);
    expect(await saveXml(page)).toMatch(/<\/w:drawing>.{0,200}?<w:t[^>]*>x/s);
});

test('Ctrl on a side handle crops both sides alike, the picture moves under the crop, outward pads', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 0);
    await startCrop(page);
    const w = (await page.locator('.image-crop').boundingBox())!.width;
    await pull(page, handle('e'), -w / 4, 0, 'Control');
    /* The middle half is kept; the picture is drawn 24 px to the right. */
    await pull(page, '.image-crop__surface', w / 8, 0);
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await framed(page))[0]!.framing?.crop_left ?? 0).toBeGreaterThan(1);
    const after = (await framed(page))[0]!;
    share(after.framing?.crop_left, 12_500);
    share(after.framing?.crop_right, 37_500);
    expect(after.width_emu / FRAME.w).toBeCloseTo(0.5, 1);
    await undoesTo(page, before);

    /* Outward: an empty margin, `<a:srcRect>` below zero. */
    await startCrop(page);
    await pull(page, handle('e'), w / 4, 0);
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await framed(page))[0]!.framing?.crop_right ?? 0).toBeLessThan(0);
    share((await framed(page))[0]!.framing?.crop_right, -25_000);
    await expectColours(page, 0, [
        [0.06, 0.15, GREEN, 'the corner square'],
        [0.7, 0.5, BLUE, 'the right half'],
        [0.95, 0.5, PAPER, 'the margin'],
    ]);
    expect(drawings(await saveXml(page))[0]).toMatch(/<a:srcRect r="-2\d{4}"\/>/);
    await undoesTo(page, before);
});

test('a cropped picture shows what was cut away and gives it back', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    await select(page, 1);
    await startCrop(page);
    /* `l="25000" r="25000" b="15000"`: the whole flag is twice as wide. */
    const [picture, kept] = await Promise.all(
        ['.image-crop__picture', '.image-crop__window'].map(async (s) =>
            (await page.locator(s).boundingBox())!,
        ),
    );
    expect(picture!.width / kept!.width).toBeCloseTo(2, 1);
    expect(picture!.height / kept!.height).toBeCloseTo(1 / 0.85, 1);
    await pull(page, handle('e'), kept!.width / 2, 0);
    await page.keyboard.press('Enter');
    await expect
        .poll(async () => (await framed(page))[1]!.framing?.crop_right ?? 0)
        .toBeLessThan(600);
    const after = (await framed(page))[1]!;
    share(after.framing?.crop_left, 25_000);
    share(after.framing?.crop_bottom, 15_000);
    expect(after.width_emu / FRAME.w).toBeCloseTo(1.5, 1);
});

test('a turned and a mirrored picture are cropped along their own sides', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    /* On its side: the picture's right-hand edge is at the bottom. */
    await select(page, 2);
    await startCrop(page);
    await pull(page, handle('e'), 0, -48);
    await page.keyboard.press('Enter');
    await expect
        .poll(async () => (await framed(page))[2]!.framing?.crop_right ?? 0)
        .toBeGreaterThan(24_000);
    share((await framed(page))[2]!.framing?.crop_right, 25_000);
    await expectColours(page, 2, [
        [0.07, 0.15, GREEN, 'the corner square'],
        [0.6, 0.5, RED, 'the left half'],
        [0.74, 0.5, BLUE, 'the right half'],
    ]);
    await undoesTo(page, before);

    /* Mirrored and tilted: the handle on the frame's right side takes from
       the picture's LEFT, and the left edge of the frame stays where it is. */
    await select(page, 4);
    const edge = at(before[4]!, 0, 0.5);
    await startCrop(page);
    const along = { x: Math.cos(Math.PI / 6), y: Math.sin(Math.PI / 6) };
    await pull(page, handle('e'), -48 * along.x, -48 * along.y);
    await page.keyboard.press('Enter');
    await expect
        .poll(async () => (await framed(page))[4]!.framing?.crop_left ?? 0)
        .toBeGreaterThan(24_000);
    const after = (await framed(page))[4]!;
    share(after.framing?.crop_left, 25_000);
    share(after.framing?.crop_right, 0);
    await expectColours(page, 4, [
        [0.26, 0.5, BLUE, 'the right half'],
        [0.7, 0.5, RED, 'the left half'],
        [0.95, 0.15, RED, 'the corner square is cut off'],
    ]);
    /* It was right-aligned: Word keeps the alignment of the turned box, so
       only the vertical place can be compared. */
    expect(Math.abs(at(after, 0, 0.5).y - edge.y)).toBeLessThan(2);
});

test('the rotation handle turns the picture, with Shift in steps of 15°', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 0);
    const frame = (await page.locator('.image-handles').boundingBox())!;
    const knob = await middle(page, '.image-rotate');
    expect(knob.y, 'above the frame').toBeLessThan(frame.y);
    expect(Math.abs(knob.x - (frame.x + frame.width / 2))).toBeLessThan(2);

    const centre = { x: frame.x + frame.width / 2, y: frame.y + frame.height / 2 };
    const reach = centre.y - knob.y;
    /** Where the knob stands after `deg`, from where it stands now. */
    const towards = (deg: number, r = reach): { x: number; y: number } => ({
        x: centre.x + r * Math.sin((deg * Math.PI) / 180) - knob.x,
        y: centre.y - r * Math.cos((deg * Math.PI) / 180) - knob.y,
    });

    /* 40° as it is dragged; the angle shows meanwhile. */
    await page.mouse.move(knob.x, knob.y);
    await page.mouse.down();
    const to = towards(40, 200);
    await page.mouse.move(knob.x + to.x, knob.y + to.y, { steps: 6 });
    await expect(page.locator('.image-angle')).toHaveText('40°');
    await expect(layoutOptions(page)).toHaveCount(0);
    expect(state(await framed(page)), 'nothing is written yet').toEqual(state(before));
    await page.mouse.up();
    await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(40);
    await expect(page.locator('.image-angle')).toHaveCount(0);
    /* The size is the frame's own, whatever its box covers. */
    const turned = (await framed(page))[0]!;
    expect([turned.width_emu, turned.height_emu]).toEqual([FRAME.w, FRAME.h]);
    await expectColours(page, 0, [
        [0.07, 0.15, GREEN, 'the corner square'],
        [0.35, 0.5, RED, 'the left half'],
        [0.75, 0.5, BLUE, 'the right half'],
        [0.5, 0.94, YELLOW, 'the band'],
    ]);
    expect(drawings(await saveXml(page))[0]).toContain('<a:xfrm rot="2400000">');
    await undoesTo(page, before);

    /* 40° is nearest to 45°. */
    const snapped = towards(40, 200);
    await pull(page, '.image-rotate', snapped.x, snapped.y, 'Shift');
    await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(45);
    await undoesTo(page, before);
});

test('Rotate and Flip: one after the other, turned pictures mirror as they are seen', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 0);

    for (const deg of [90, 180, 270]) {
        await (await tool(page, 'Rotate right 90°')).click();
        await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(deg);
    }
    await (await tool(page, 'Rotate left 90°')).click();
    await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(180);
    for (const deg of [270, 180, 90]) {
        await page.keyboard.press('Control+z');
        await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(deg);
    }
    await undoesTo(page, before);

    /* Two clicks faster than the engine answers are half a turn. */
    await (await tool(page, 'Rotate')).evaluate((rotate: HTMLButtonElement) => {
        for (let turn = 0; turn < 2; turn++) {
            rotate.click();
            /* The first row: Rotate right 90°. */
            document.querySelector<HTMLButtonElement>('[role="menuitem"]')!.click();
        }
    });
    await expect.poll(async () => (await framed(page))[0]!.rotation_deg).toBe(180);
    await page.keyboard.press('Control+z');
    await undoesTo(page, before);

    await (await tool(page, 'Flip horizontal')).click();
    await expectColours(page, 0, [
        [0.93, 0.15, GREEN, 'the corner square'],
        [0.25, 0.5, BLUE, 'the right half'],
        [0.65, 0.5, RED, 'the left half'],
        [0.5, 0.94, YELLOW, 'the band'],
    ]);
    await undoesTo(page, before);
    await (await tool(page, 'Flip vertical')).click();
    await expectColours(page, 0, [
        [0.07, 0.85, GREEN, 'the corner square'],
        [0.5, 0.06, YELLOW, 'the band'],
    ]);
    await undoesTo(page, before);

    /* On its side the green corner is top right, the band on the left. */
    await select(page, 2);
    await (await tool(page, 'Flip horizontal')).click();
    const r = before[2]!.rect;
    const c = { x: r.x + r.w / 2, y: r.y + r.h / 2 };
    await expect
        .poll(async () =>
            (
                await pixels(page, [
                    { x: c.x - r.h * 0.35, y: c.y - r.w * 0.43 },
                    { x: c.x + r.h * 0.44, y: c.y },
                ])
            ).map((px) => px?.slice(0, 3)),
        )
        .toEqual([GREEN, YELLOW]);
});

test('Reset gives the picture back as it came', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 1);
    await (await tool(page, 'Reset Picture')).click();
    /* 80 x 40 pixels at 96 dpi. */
    await expect
        .poll(async () => {
            const p = (await framed(page))[1]!;
            return [p.width_emu, p.height_emu, p.framing];
        })
        .toEqual([762_000, 381_000, UNFRAMED]);
    await expectColours(page, 1, [
        [0.07, 0.15, GREEN, 'the corner square'],
        [0.5, 0.94, YELLOW, 'the band'],
    ]);
    await undoesTo(page, before);
});

test('"Size and Position" changes the numbers that were edited, in one step', async ({ page }) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    await select(page, 0);
    const dialog = page.getByRole('dialog', { name: 'Size and Position' });

    /* Opened and confirmed: nothing. */
    await (await tool(page, 'Size and Position…')).click();
    await expect(dialog.getByLabel('Width (in)')).toHaveValue('2');
    await expect(dialog.getByLabel('Horizontal (in)')).toHaveCount(0);
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    await expect(undoButton(page)).toBeDisabled();

    await (await tool(page, 'Size and Position…')).click();
    await dialog.getByLabel('Width (in)').fill('3');
    await page.keyboard.press('Tab');
    await expect(dialog.getByLabel('Height (in)'), 'the proportions are kept').toHaveValue('1.5');
    await dialog.getByLabel('Rotation (°)').fill('-90');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect
        .poll(async () => {
            const p = (await framed(page))[0]!;
            return [p.width_emu, p.height_emu, p.rotation_deg];
        })
        .toEqual([2_743_200, 1_371_600, 270]);
    await undoesTo(page, before);

    /* The floating one also has a place. */
    await select(page, 4);
    await (await tool(page, 'Size and Position…')).click();
    await dialog.getByLabel('Horizontal (in)').fill('1.25');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect.poll(async () => (await framed(page))[4]!.rect.x).not.toBe(before[4]!.rect.x);
    const xml = drawings(await saveXml(page))[4]!;
    expect(xml).toContain('<wp:posOffset>1143000</wp:posOffset>');
    expect(xml, 'the vertical place is as it was').toContain('<wp:posOffset>342900</wp:posOffset>');
    await undoesTo(page, before);
});

test('a floating picture is resized from the handle, its opposite corner stays; arrows move it', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openFixture(page);
    const before = await framed(page);
    /* Off the alignment first, so that its place is a plain distance. */
    await select(page, 4);
    const from = at(before[4]!, 0.5, 0.5);
    await drag(page, from, { x: from.x - 150, y: from.y });
    await expect
        .poll(async () => (await framed(page))[4]!.rect.x)
        .toBeCloseTo(before[4]!.rect.x - 150, 0);
    const placed = (await framed(page))[4]!;

    /* The corner it is pulled by follows the pointer, the other one stays. */
    const [corner, opposite] = [at(placed, 0, 0), at(placed, 1, 1)];
    const c = await clientPoint(page, corner.x, corner.y);
    await page.mouse.move(c.x, c.y);
    await page.mouse.down();
    await page.mouse.move(c.x - 30, c.y - 40, { steps: 6 });
    await page.mouse.up();
    await expect
        .poll(async () => (await framed(page))[4]!.width_emu)
        .toBeGreaterThan(FRAME.w * 1.1);
    const larger = (await framed(page))[4]!;
    expect(larger.rotation_deg).toBe(30);
    expect(larger.width_emu / larger.height_emu).toBeCloseTo(2, 2);
    const stays = at(larger, 1, 1);
    expect(Math.hypot(stays.x - opposite.x, stays.y - opposite.y)).toBeLessThan(2);

    /* A step of the grid is 1/8 in, with Ctrl one pixel. Measured from the
       paragraph it belongs to: the text above runs around it too, and takes a
       line more or less as it moves. */
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const offset = (im: Framed): [number, number] => [
        im.rect.x - im.frame_x,
        im.rect.y - im.frame_y,
    ];
    const start = offset(larger);
    const place = async (): Promise<[number, number]> => {
        const [x, y] = offset((await framed(page))[4]!);
        return [Math.round((x - start[0]) / dpr), Math.round((y - start[1]) / dpr)];
    };
    const zoom = larger.rect.w / dpr / (larger.width_emu / 9_525);
    for (const key of ['ArrowRight', 'ArrowRight', 'ArrowDown']) await page.keyboard.press(key);
    await expect.poll(place).toEqual([Math.round(24 * zoom), Math.round(12 * zoom)]);
    await page.keyboard.press('Control+ArrowUp');
    await expect.poll(place).toEqual([Math.round(24 * zoom), Math.round(11 * zoom)]);
    await expect(page.locator('.image-handles')).toBeVisible();

    /* All four are one step, then the resize, then the drag. */
    await page.keyboard.press('Control+z');
    await expect.poll(place).toEqual([0, 0]);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => state([(await framed(page))[4]!])).toEqual(state([placed]));
    await undoesTo(page, before);

    /* Delete removes it, undo brings it back. */
    await select(page, 4);
    await page.keyboard.press('Delete');
    await expect
        .poll(async () => (await dispatch(page, { type: 'GET_IMAGE_RECTS' })).images.length)
        .toBe(4);
    await undoesTo(page, before);
});

test('what was done is in the file, and the file shows the same picture again', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await openFixture(page);
    await select(page, 0);
    await startCrop(page);
    await pull(page, handle('e'), -48, 0);
    await page.keyboard.press('Enter');
    await (await tool(page, 'Rotate right 90°')).click();
    await (await tool(page, 'Flip vertical')).click();
    await expect
        .poll(async () => (await framed(page))[0]!.framing)
        .toMatchObject({ flip_v: true, rotation: 16_200_000 });
    const done = (await framed(page))[0]!;
    /* Upside down as it is seen: the turn goes the other way round. */
    const colours: Array<[number, number, number[], string]> = [
        [0.07, 0.85, GREEN, 'the corner square'],
        [0.35, 0.5, RED, 'the left half'],
        [0.9, 0.5, BLUE, 'what is left of the right half'],
        [0.5, 0.06, YELLOW, 'the band'],
    ];
    await expectColours(page, 0, colours);

    const saved = await saveFile(page);
    const xml = drawings(readZipEntry(saved, 'word/document.xml'));
    const source = drawings(await originalXml());
    /* In Word's terms; the other pictures are untouched. */
    expect(xml[0]).toContain(`<a:srcRect r="${done.framing!.crop_right}"/>`);
    expect(xml[0]).toContain('<a:xfrm rot="16200000" flipV="1">');
    expect(xml[0]).toContain(`<a:ext cx="${done.width_emu}" cy="${FRAME.h}"/>`);
    expect(xml.slice(1)).toEqual(source.slice(1));

    await page.locator('.nge-fm__trigger').click();
    await openDocx(page, 'again.docx', saved);
    await expect
        .poll(async () => (await framed(page))[0]!.framing, { timeout: 15_000 })
        .toEqual(done.framing);
    expect(state(await framed(page))).toEqual(state([done, ...(await framed(page)).slice(1)]));
    await expectColours(page, 0, colours);
});

async function originalXml(): Promise<string> {
    const { readFileSync } = await import('node:fs');
    const { FIXTURE } = await import('./helpers/framed-pictures');
    return readZipEntry(new Uint8Array(readFileSync(FIXTURE)), 'word/document.xml');
}
