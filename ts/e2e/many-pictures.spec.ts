import { expect, test, type Page } from '@playwright/test';
import { choose } from './helpers/combo-pages';
import { boot, documentText, scrollViewportTo, viewportScroll } from './helpers/editor';
import { openFile } from './helpers/files';
import { dispatch, images } from './helpers/images';
import {
    bootWatched,
    flatPng,
    photoColour,
    photoReport,
    PHOTO,
    picturesPainted,
    type Decoder,
} from './helpers/many-photos';
import { DOCX_MIME } from './helpers/tables';

/* Issue #1179 — a report full of photos. It used to be decoded whole inside the
 * command that opened it, 48 MB for each photo: no key was answered for seconds,
 * and fifty of them took more memory than a tab gets. Only the pages with a
 * canvas have their pictures decoded now, as large as they are drawn, one by one
 * between the commands. */

test.use({ viewport: { width: 1280, height: 900 } });
test.setTimeout(120_000);

const COUNT = 50;

const report = { name: 'report.docx', mimeType: DOCX_MIME, buffer: photoReport(COUNT) };

/** The photo numbered `n` is on its page in its own colour. */
async function expectShown(page: Page, n: number): Promise<void> {
    const photo = (await images(page)).find((img) => img.media_key.endsWith(`photo${n}.png`))!;
    const x = photo.rect.x + photo.rect.w / 2;
    const y = photo.rect.y + photo.rect.h / 2;
    const viewport = { x: 0, y: 0, w: 0, h: 0 };
    const tops: number[] = (await dispatch(page, { type: 'REQUEST_PAINT', viewport })).page_tops;
    const index = tops.findLastIndex((top) => top <= y);
    const [pixel] = await page.evaluate(
        ([i, points]) => (window as any).__engineClient.probePagePixels(i, points),
        [index, [{ x, y: y - tops[index]! }]] as const,
    );
    expect(pixel, `photo ${n} on page ${index + 1}`).toEqual([...photoColour(n), 255]);
}

const photosOf = async (decoder: Decoder) =>
    (await decoder.sizes()).filter(({ width, height }) => width < 2 * height);

test('what is typed into a report of fifty photos is there before the first of them is decoded', async ({
    page,
}) => {
    const decoder = await bootWatched(page);
    await decoder.hold();
    await openFile(page, report);
    await page.keyboard.type('My ');
    expect((await documentText(page)).startsWith('My Report')).toBe(true);
    expect(await decoder.sizes()).toEqual([]);

    await decoder.letGo();
    await picturesPainted(page);
    await expectShown(page, 1);
    await expectShown(page, 2);
});

test('only the pages in view have their photos decoded, as large as they are drawn', async ({
    page,
}) => {
    const decoder = await bootWatched(page);
    await openFile(page, report);
    await picturesPainted(page);

    const first = await photosOf(decoder);
    expect(first.length).toBeGreaterThanOrEqual(2);
    expect(first.length).toBeLessThan(12);
    const shown = (await images(page))[0]!.rect;
    for (const { width, height } of first) {
        expect([width, height]).toEqual([Math.ceil(shown.w), Math.ceil(shown.h)]);
    }
    /* The logo of the header is on every page, and one bitmap. */
    expect((await decoder.sizes()).length - first.length).toBe(1);

    /* The end of the report, which is laid out as it is scrolled to: its pages
       come with their photos. */
    await expect(async () => {
        const { scrollHeight, clientHeight } = await viewportScroll(page);
        await scrollViewportTo(page, scrollHeight - clientHeight);
        await picturesPainted(page);
        await expectShown(page, COUNT);
    }).toPass();
    expect((await photosOf(decoder)).length).toBeLessThan(COUNT);
});

test('photos copied in the file manager are pasted together, and one undo takes them', async ({
    page,
}) => {
    await bootWatched(page);
    const photos = [1, 2, 3].map((n) => [...flatPng(400, 300, photoColour(n))]);
    await page.evaluate((files) => {
        const clipboardData = new DataTransfer();
        for (const [i, bytes] of files.entries()) {
            const type = 'image/png';
            clipboardData.items.add(new File([new Uint8Array(bytes)], `IMG_${i}.png`, { type }));
        }
        const input = document.querySelector('textarea[data-nge-hidden-input]') as HTMLElement;
        input.focus();
        input.dispatchEvent(
            new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
        );
    }, photos);
    await expect.poll(async () => (await images(page)).length).toBe(3);
    await page.keyboard.press('ControlOrMeta+z');
    await expect.poll(async () => (await images(page)).length).toBe(0);
});

test('zoomed in, a photo is decoded again as large as it is drawn now', async ({ page }) => {
    const decoder = await bootWatched(page);
    await openFile(page, report);
    await picturesPainted(page);
    const before = (await photosOf(decoder)).length;
    const small = (await photosOf(decoder))[0]!;

    await choose(page, 'View', 'Zoom', '200%');
    await picturesPainted(page);
    const sharper = (await photosOf(decoder)).slice(before);
    expect(sharper.length).toBeGreaterThan(0);
    for (const { width } of sharper) {
        expect(width).toBeGreaterThan(1.9 * small.width);
        expect(width).toBeLessThan(PHOTO.width);
    }
    await expectShown(page, 1);
});

/* The wait for the photos once went round on promises alone: with a page canvas
 * registered just before it, the worker heard nothing any more, no key and no
 * save. After a crash the pages come exactly so. */
test('a page that appears while somebody waits for the photos does not lock the engine', async ({
    page,
}) => {
    await boot(page);
    const answers = await page.evaluate(async () => {
        const { __engineClient: client, __dispatch: dispatch } = window as any;
        const late = new Promise((r) => setTimeout(() => r('no answer'), 15_000));
        const heard: unknown[] = [];
        for (const idx of [1, 2, 3]) {
            const canvas = document.createElement('canvas').transferControlToOffscreen();
            void client.registerPageCanvas(idx, canvas);
            void client.picturesPainted();
            const pong = dispatch({ type: 'PING' }).then((e: { type: string }) => e.type);
            heard.push(await Promise.race([pong, late]));
        }
        return heard;
    });
    expect(answers).toEqual(['PONG', 'PONG', 'PONG']);
});
