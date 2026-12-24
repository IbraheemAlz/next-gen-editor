import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { clickRect, waitForImages } from './helpers/images';
import { savedXml } from './helpers/outline';
import { STORED, TURNED_ROUND, UPRIGHT, expectSeen, photo } from './helpers/photos';
import { UNFRAMED, cropLayer, startCrop, tool, undoButton } from './helpers/picture-tools';
import { openDocx } from './helpers/tables';

/* Issue #1097 — a phone's photo stands the way the phone was held, however it
 * comes in, and stays so in the saved file; the page shows what Word and a PDF
 * show, never a turn of the browser's own. Pixels are read back from the
 * worker. */

const PX = 9525;
const QUARTER = 5_400_000;

test.use({ viewport: { width: 1280, height: 1000 } });

async function choose(page: Page, bytes: number[]): Promise<void> {
    await openTab(page, 'Insert');
    const chooser = page.waitForEvent('filechooser');
    await page.getByRole('button', { name: 'Insert image' }).click();
    await (
        await chooser
    ).setFiles([{ name: 'IMG_0001.JPG', mimeType: 'image/jpeg', buffer: Buffer.from(bytes) }]);
}

/** Lets go of the photo over the text. */
const drop = (page: Page, bytes: number[]): Promise<void> =>
    page.evaluate((bytes) => {
        const dataTransfer = new DataTransfer();
        dataTransfer.items.add(new File([new Uint8Array(bytes)], 'a.jpg', { type: 'image/jpeg' }));
        const at = document.querySelector('.caret')!.getBoundingClientRect();
        const init = {
            bubbles: true,
            cancelable: true,
            clientX: at.x + 1,
            clientY: at.y + at.height / 2,
            dataTransfer,
        };
        const under = document.elementFromPoint(init.clientX, init.clientY)!;
        under.dispatchEvent(new DragEvent('dragover', init));
        under.dispatchEvent(new DragEvent('drop', init));
    }, bytes);

/** Ctrl+V with the photo as a file, or in the markup of a web page. */
async function paste(page: Page, bytes: number[], markup: boolean): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.evaluate(
        ({ bytes, markup }) => {
            const clipboardData = new DataTransfer();
            if (markup) {
                const src = `data:image/jpeg;base64,${btoa(String.fromCharCode(...bytes))}`;
                clipboardData.setData('text/html', `<p><img src="${src}" width="50"></p>`);
            } else {
                clipboardData.items.add(
                    new File([new Uint8Array(bytes)], 'image', { type: 'image/jpeg' }),
                );
            }
            document
                .querySelector('textarea[data-nge-hidden-input]')!
                .dispatchEvent(
                    new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
                );
        },
        { bytes, markup },
    );
}

/** The one picture there is. */
const only = async (page: Page): Promise<Framed> => (await waitForImages(page, 1))[0] as Framed;

test('a photo comes in upright from the picker, a drop and the clipboard', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    const held = await photo(page, 6);
    const ways: Array<[string, () => Promise<void>, number]> = [
        ['the picker', () => choose(page, held), 100],
        ['a drop', () => drop(page, held), 100],
        ['a pasted file', () => paste(page, held, false), 100],
        ['a pasted web page, 50 px wide', () => paste(page, held, true), 50],
    ];
    for (const [way, put, seen] of ways) {
        await put();
        const img = await only(page);
        /* 160 x 100 as stored, seen `seen` px wide. */
        expect([img.width_emu, img.height_emu], way).toEqual([seen * 1.6 * PX, seen * PX]);
        expect(img.framing, way).toMatchObject({ rotation: QUARTER });
        await expectSeen(page, img, UPRIGHT, true);
        await undoButton(page).click();
        await waitForImages(page, 0);
    }
    await choose(page, await photo(page, 3));
    await expectSeen(page, await only(page), TURNED_ROUND, false);
});

test('the turn is in the file: saved and opened again, and taken out by hand', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await choose(page, await photo(page, 6));
    await only(page);
    expect(await savedXml(page)).toContain('<a:xfrm rot="5400000">');
    const saved = new Uint8Array(await saveFile(page));
    await openDocx(page, 'photo.docx', saved);
    await expectSeen(page, await only(page), UPRIGHT, true);

    /* Without a turn in the file the photo is what the camera stored: that is
     * what Word shows for it, and our PDF. */
    await clickRect(page, (await only(page)).rect);
    await (await tool(page, 'Rotate left 90°')).click();
    await expect.poll(async () => (await only(page)).framing).toEqual(UNFRAMED);
    await expectSeen(page, await only(page), STORED, false);
    const flat = new Uint8Array(await saveFile(page));
    await openDocx(page, 'flat.docx', flat);
    await expectSeen(page, await only(page), STORED, false);

    /* "Reset Picture" is the way the phone was held. */
    await clickRect(page, (await only(page)).rect);
    await (await tool(page, 'Reset Picture')).click();
    await expect.poll(async () => (await only(page)).framing).toMatchObject({ rotation: QUARTER });
    await expectSeen(page, await only(page), UPRIGHT, true);
});

test('the crop mode shows the photo as the page does', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await choose(page, await photo(page, 6));
    const img = await only(page);
    await settle(page);
    await startCrop(page);
    /* The stored picture, which the layer turns with the frame. */
    const size = await page
        .locator('.image-crop__picture img')
        .evaluate((el: HTMLImageElement) => [el.naturalWidth, el.naturalHeight]);
    expect(size).toEqual([160, 100]);
    await page.keyboard.press('Escape');
    await expect(cropLayer(page)).toHaveCount(0);
    expect((await only(page)).framing).toEqual(img.framing);
});
