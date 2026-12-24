import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { clickRect, pixels, waitForImages } from './helpers/images';
import { docxPackage, pictureRun, REL, sectPr } from './helpers/picture-docx';
import { tool } from './helpers/picture-tools';
import { openDocx } from './helpers/tables';
import { readZipEntry } from './zip-append';

/* Issue #1082 — a picture in a format no browser reads is not an empty grey
 * box: a TIFF is turned into pixels, any other kind shows a light frame with
 * its name in it. It is a picture like every other, and the file keeps it. */

const RED = [208, 32, 32];
const BLUE = [32, 64, 208];

/** `w` x `h`, the left half red, the right half blue, 8 bits a channel. */
function tiff(w: number, h: number): Uint8Array {
    const TAGS = 9;
    const at = 8 + 2 + TAGS * 12 + 4;
    const out = new Uint8Array(at + 6 + w * h * 3);
    const view = new DataView(out.buffer);
    out.set([0x49, 0x49, 42, 0, 8, 0, 0, 0, TAGS, 0]);
    const long = 4;
    const short = 3;
    const tags: Array<[tag: number, type: number, count: number, value: number]> = [
        [256, long, 1, w],
        [257, long, 1, h],
        [258, short, 3, at],
        [259, short, 1, 1],
        [262, short, 1, 2],
        [273, long, 1, at + 6],
        [277, short, 1, 3],
        [278, long, 1, h],
        [279, long, 1, w * h * 3],
    ];
    tags.forEach(([tag, type, count, value], i) => {
        const row = 10 + i * 12;
        view.setUint16(row, tag, true);
        view.setUint16(row + 2, type, true);
        view.setUint32(row + 4, count, true);
        view.setUint32(row + 8, value, true);
    });
    [8, 8, 8].forEach((bits, i) => view.setUint16(at + i * 2, bits, true));
    for (let i = 0; i < w * h; i++) out.set(i % w < w / 2 ? RED : BLUE, at + 6 + i * 3);
    return out;
}

/** A Macintosh picture: nobody shows one. */
const pict = new Uint8Array(700).fill(7, 512);

const at = (img: Framed, fx: number, fy: number) => ({
    x: img.rect.x + img.rect.w * fx,
    y: img.rect.y + img.rect.h * fy,
});
const seen = async (page: Page, img: Framed, places: Array<[number, number]>) =>
    (await pixels(page, places.map(([x, y]) => at(img, x, y)))).map((px) => px?.slice(0, 3));

test('a TIFF shows its colours, another kind its name, and both stay what they are', async ({
    page,
}) => {
    test.setTimeout(60_000);
    const photo = tiff(64, 32);
    await boot(page);
    await openDocx(
        page,
        'scan.docx',
        docxPackage({
            body: `<w:p>${pictureRun('rId5')}</w:p><w:p>${pictureRun('rId6')}</w:p>${sectPr(1440)}`,
            docRels: [
                ['rId5', `${REL}image`, 'media/image1.tiff'],
                ['rId6', `${REL}image`, 'media/image2.pict'],
            ],
            media: [
                ['word/media/image1.tiff', photo],
                ['word/media/image2.pict', pict],
            ],
        }),
    );
    const [scan, named] = (await waitForImages(page, 2)) as [Framed, Framed];
    await expect
        .poll(() => seen(page, scan, [[0.2, 0.5], [0.8, 0.5]]))
        .toEqual([RED, BLUE]);
    const FRAME = [247, 247, 247];
    expect(await seen(page, named, [[0.04, 0.1], [0.96, 0.9]])).toEqual([FRAME, FRAME]);

    /* The words stand in the middle: some ink there. */
    const middle = Array.from({ length: 300 }, (_, i): [number, number] => [
        0.2 + (i % 30) * 0.02,
        0.25 + Math.floor(i / 30) * 0.05,
    ]);
    const words = await seen(page, named, middle);
    expect(words.filter((px) => px !== undefined && (px[0] ?? 0) < 160).length).toBeGreaterThan(5);

    /* Turned like any picture; the frame turns with it. */
    await clickRect(page, named.rect);
    await (await tool(page, 'Rotate right 90°')).click();
    await expect
        .poll(async () => ((await waitForImages(page, 2))[1] as Framed | undefined)?.framing?.rotation)
        .toBe(5_400_000);
    await settle(page);
    const saved = new Uint8Array(await saveFile(page));
    expect(readZipEntry(saved, 'word/media/image1.tiff'), 'as it came').toEqual(photo);
    expect(readZipEntry(saved, 'word/media/image2.pict'), 'as it came').toEqual(pict);
});
