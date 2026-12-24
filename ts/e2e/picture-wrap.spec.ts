import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { clickRect, images, insertPng, waitForImages, GREEN, expectPainted } from './helpers/images';
import { saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { PLACES, open, pictureOf, selectIn } from './helpers/picture-places';
import {
    layoutOptions,
    tool,
    undoButton,
    wrapNow,
    wrapRow,
    wrapText,
} from './helpers/picture-tools';

/* Issue #137 — Word's Wrap Text from both sides, on the ribbon's Picture tab
 * and behind "Layout options" beside the picture: a picture leaves the line of
 * text and stays where it stands, and goes back into the line. Real clicks,
 * the engine's picture rects, the painted pixels, the saved package. */

test.use({ viewport: { width: 1280, height: 1600 } });

const close = (a: Framed['rect'], b: Framed['rect']): void => {
    for (const side of ['x', 'y', 'w', 'h'] as const) {
        expect(Math.abs(a[side] - b[side]), side).toBeLessThan(1);
    }
};

const first = async (page: Page): Promise<Framed> => (await images(page))[0] as Framed;

test('a picture just inserted is made floating where it stands, and goes back into the line', async ({
    page,
}) => {
    await boot(page);
    await page.keyboard.type('some words before ');
    await insertPng(page, GREEN);
    await page.keyboard.type(' and quite a few words behind it, so that the text has a line to run');
    await settle(page);
    const [inserted] = await waitForImages(page, 1);
    await clickRect(page, inserted!.rect);
    const before = await first(page);
    expect(before.floating).toBe(false);

    /* The tools are on the tab, not on the text above the picture. */
    await openTab(page, 'Picture');
    for (const name of ['Reset Picture', 'Alt Text', 'Wrap Text', 'Rotate', 'Crop']) {
        await expect(await tool(page, name)).toBeEnabled();
    }
    await expect(page.locator('[data-nge-pending-issue]')).toHaveCount(0);
    const options = (await layoutOptions(page).boundingBox())!;
    const frame = (await page.locator('.image-handles').boundingBox())!;
    expect(options.x, 'outside its right edge').toBeGreaterThanOrEqual(frame.x + frame.width);
    expect(Math.abs(options.y - frame.y), 'at its top').toBeLessThan(2);

    await (await tool(page, 'Wrap Text')).click();
    await expect(wrapNow(page)).toHaveText('In line with text');
    await wrapRow(page, 'Square').click();
    await expect.poll(async () => (await first(page)).wrap).toBe('square');
    const floating = await first(page);
    close(floating.rect, before.rect);
    await expectPainted(page, floating.rect, GREEN);
    await expect(page.locator('.image-handles'), 'it stays selected').toBeVisible();

    /* From the other side, beside the picture; Escape changes nothing. */
    await layoutOptions(page).click();
    await expect(wrapNow(page)).toHaveText('Square');
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    await layoutOptions(page).click();
    await wrapRow(page, 'In line with text').click();
    await expect.poll(async () => (await first(page)).floating).toBe(false);
    close((await first(page)).rect, before.rect);

    /* Each was one step, and the keyboard is the document's again. */
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await first(page)).wrap).toBe('square');
    close((await first(page)).rect, floating.rect);
    await page.keyboard.press('Control+z');
    await expect.poll(async () => (await first(page)).floating).toBe(false);
    await page.keyboard.press('Control+y');
    await expect.poll(async () => (await first(page)).wrap).toBe('square');

    const saved = await saveFile(page);
    const xml = readZipEntry(saved, 'word/document.xml');
    expect(xml).toContain('<wp:positionH relativeFrom="column"><wp:posOffset>');
    expect(xml).toContain('<wp:wrapSquare wrapText="bothSides"/>');
    await open(page, saved);
    await expect.poll(async () => (await images(page)).length).toBe(1);
    close((await first(page)).rect, floating.rect);
});

test('a picture that floats is dragged at once', async ({ page }) => {
    await boot(page);
    await page.keyboard.type('words ');
    await insertPng(page, GREEN);
    const [inserted] = await waitForImages(page, 1);
    await clickRect(page, inserted!.rect);
    await wrapText(page, 'In front of text');
    const from = await first(page);
    const box = (await page.locator('.image-handles').boundingBox())!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    await page.mouse.move(box.x + 20, box.y + 20);
    await page.mouse.down();
    await page.mouse.move(box.x + 120, box.y + 80, { steps: 5 });
    await page.mouse.up();
    await expect
        .poll(async () => Math.round(((await first(page)).rect.x - from.rect.x) / dpr))
        .toBe(100);
    expect(Math.round(((await first(page)).rect.y - from.rect.y) / dpr)).toBe(60);
});

for (const place of PLACES) {
    const stays = place.name === 'a footnote';
    test(`Wrap Text for a picture in ${place.name}`, async ({ page }) => {
        await boot(page);
        await open(page, place.docx());
        await place.enter(page);
        const now = () => pictureOf(page, place);
        const before = await selectIn(page, place);

        if (stays) {
            /* As in Word: a note has no page of its own to float on. */
            await expect(layoutOptions(page)).toHaveCount(0);
            await (await tool(page, 'Wrap Text')).click();
            await expect(wrapNow(page)).toHaveText('In line with text');
            await expect(wrapRow(page, 'Square')).toBeDisabled();
            await expect(wrapRow(page, 'Square')).toHaveAttribute('title', /footnote/);
            return;
        }
        const mode = before.wrap === undefined ? 'inline' : before.wrap;
        await wrapText(page, 'Behind text');
        await expect.poll(async () => (await now()).wrap).toBe('behind_text');
        close((await now()).rect, before.rect);
        if (mode === 'inline') {
            await wrapText(page, 'In line with text');
            await expect.poll(async () => (await now()).floating).toBe(false);
            close((await now()).rect, before.rect);
            await page.keyboard.press('Control+z');
            await expect.poll(async () => (await now()).wrap).toBe('behind_text');
        }
        await page.keyboard.press('Control+z');
        await expect.poll(async () => (await now()).wrap ?? 'inline').toBe(mode);
        await expect(undoButton(page)).toBeDisabled();
        await page.keyboard.press('Control+y');
        await expect.poll(async () => (await now()).wrap).toBe('behind_text');

        const saved = await saveFile(page);
        expect(readZipEntry(saved, place.part)).toContain('behindDoc="1"');
        await open(page, saved);
        await place.enter(page);
        await expect.poll(async () => (await now()).wrap).toBe('behind_text');
        close((await now()).rect, before.rect);
    });
}
