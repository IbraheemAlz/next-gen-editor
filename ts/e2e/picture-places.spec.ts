import { test, expect } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { protectionSettingsXml, readZipEntry } from './helpers/docx';
import { saveFile } from './helpers/files';
import { REL, docxPackage, floatingPictureRun, sectPr } from './helpers/picture-docx';
import { PLACES, open, picture, pictureOf, pictureRel, selectIn } from './helpers/picture-places';
import {
    UNFRAMED,
    handle,
    layoutOptions,
    pull,
    share,
    startCrop,
    tool,
    undoButton,
} from './helpers/picture-tools';

/* Issue #853 — the picture's tools work wherever a picture stands: in a table
 * cell, a header, a footnote being edited, a text box; and in a protected
 * document they are off. Real clicks and drags on the page, the engine's
 * picture rects, the saved part. */

/* Tall enough for a whole page: the footnote stands at its foot. */
test.use({ viewport: { width: 1280, height: 1600 } });

for (const place of PLACES) {
    test(`crop and turn a picture in ${place.name}, undo, save and reopen`, async ({ page }) => {
        test.setTimeout(60_000);
        await boot(page);
        await open(page, place.docx());
        await place.enter(page);
        const before = await selectIn(page, place);
        const now = async () => {
            const p = await pictureOf(page, place);
            return { rect: p.rect, framing: p.framing, size: [p.width_emu, p.height_emu] };
        };
        const original = await now();
        expect(original.framing).toEqual(UNFRAMED);

        /* The right quarter off. */
        await startCrop(page);
        const width = (await page.locator('.image-crop').boundingBox())!.width;
        await pull(page, handle('e'), -width / 4, 0);
        await page.keyboard.press('Enter');
        await expect
            .poll(async () => (await now()).framing?.crop_right ?? 0)
            .toBeGreaterThan(20_000);
        const cropped = await now();
        share(cropped.framing?.crop_right, 25_000);
        expect(cropped.size[0]! / before.width_emu).toBeCloseTo(0.75, 1);
        expect(cropped.size[1]).toBe(before.height_emu);

        await (await tool(page, 'Rotate right 90°')).click();
        await expect.poll(async () => (await now()).framing?.rotation).toBe(90 * 60_000);
        const turned = await now();

        /* Each was one step, and undo gives back exactly what was there. */
        await page.keyboard.press('Control+z');
        await expect.poll(now).toEqual(cropped);
        await page.keyboard.press('Control+z');
        await expect.poll(now).toEqual(original);
        await expect(undoButton(page)).toBeDisabled();
        await page.keyboard.press('Control+y');
        await page.keyboard.press('Control+y');
        await expect.poll(now).toEqual(turned);

        const saved = await saveFile(page);
        const xml = readZipEntry(saved, place.part);
        expect(xml).toMatch(/<a:srcRect r="2[45]\d{3}"\/>/);
        expect(xml).toMatch(/<a:xfrm rot="5400000">/);
        await open(page, saved);
        await place.enter(page);
        await expect.poll(now).toEqual(turned);
    });
}

test('a protected document: the tools say why they are off, and nothing moves', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await open(
        page,
        docxPackage({
            body:
                `<w:p>${floatingPictureRun('rId5', { x: 914_400, y: 914_400, cx: 1_828_800, cy: 914_400, id: 3 })}` +
                `<w:r><w:t>Read only</w:t></w:r></w:p>${sectPr(1440)}`,
            docRels: [pictureRel, ['rId9', `${REL}settings`, 'settings.xml']],
            settings: protectionSettingsXml('readOnly'),
            media: [picture],
        }),
    );
    await expect(page.locator('.nge-protection')).toBeVisible();
    const before = await selectIn(page, PLACES[0]!);
    for (const name of [
        'Crop',
        'Rotate',
        'Wrap Text',
        'Size and Position…',
        'Reset Picture',
        'Alt Text',
    ]) {
        const button = await tool(page, name);
        await expect(button).toBeDisabled();
        await expect(button).toHaveAttribute('title', /protected|read-only|read only/i);
    }
    await expect(page.locator('.image-handles')).toBeVisible();
    await expect(layoutOptions(page)).toHaveCount(0);
    /* Neither the handles, nor the picture itself, nor the arrow keys. */
    await expect(page.locator('.image-handles')).toHaveAttribute('data-locked', 'true');
    if ((await page.locator('.image-rotate').count()) > 0) {
        await pull(page, '.image-rotate', 60, 60);
    }
    await pull(page, '.image-handles', 80, 40);
    await page.keyboard.press('ArrowRight');
    await settle(page);
    const after = await pictureOf(page, {});
    expect(after.rect).toEqual(before.rect);
    expect(after.framing).toEqual(before.framing);
    await expect(undoButton(page)).toBeDisabled();
});
