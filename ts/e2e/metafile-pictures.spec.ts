import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { pixels, waitForImages } from './helpers/images';
import { emf, filled, pixel, wmfEllipse, written } from './helpers/metafiles';
import { docxPackage, pictureRun, png, REL, sectPr } from './helpers/picture-docx';
import { openDocx } from './helpers/tables';
import { readZipEntry } from './zip-append';

/* Issue #1082 — a Windows metafile is a list of drawing calls, which no
 * browser plays: the logo of many a letterhead was an empty box. It shows what
 * it draws; the bitmaps in it come through the browser like any picture. */

type Rgb = [number, number, number];
const RED: Rgb = [208, 32, 32];
const BLUE: Rgb = [32, 64, 208];
const GREEN: Rgb = [16, 160, 64];
const PAPER: Rgb = [255, 255, 255];

type Place = [x: number, y: number];
type Rect = { x: number; y: number; w: number; h: number };

/** The colours at places inside a picture, 0 to 1 each way. */
const seen = async (page: Page, { x, y, w, h }: Rect, places: Place[]) =>
    (await pixels(page, places.map(([fx, fy]) => ({ x: x + w * fx, y: y + h * fy })))).map((px) =>
        px?.slice(0, 3),
    );

test('an EMF and a WMF show what they draw, and the file keeps them', async ({ page }) => {
    test.setTimeout(60_000);
    const drawing = emf(200, 100, [
        ...filled(RED, [0, 0, 100, 100]),
        ...written('Total', BLUE, 105, 4, 18),
        pixel(GREEN, [110, 60, 80, 30]),
    ]);
    const ellipse = wmfEllipse(200, 100, BLUE);
    const media: Array<[string, Uint8Array]> = [
        ['word/media/image1.emf', drawing],
        ['word/media/image2.wmf', ellipse],
        /* Issue #1242 — an ending that says nothing. */
        ['word/media/image3.tmp', png(8, 4, GREEN)],
    ];
    await boot(page);
    await openDocx(
        page,
        'letter.docx',
        docxPackage({
            body: `${['rId5', 'rId6', 'rId7'].map((id) => `<w:p>${pictureRun(id)}</w:p>`).join('')}${sectPr(1440)}`,
            docRels: [
                ['rId5', `${REL}image`, 'media/image1.emf'],
                ['rId6', `${REL}image`, 'media/image2.wmf'],
                ['rId7', `${REL}image`, 'media/image3.tmp'],
            ],
            media,
        }),
    );
    const images = await waitForImages(page, 3);
    const [first, second, third] = images.map((im) => im.rect) as [Rect, Rect, Rect];
    await expect
        .poll(() => seen(page, first, [[0.2, 0.5], [0.75, 0.75], [0.53, 0.95]]))
        .toEqual([RED, GREEN, PAPER]);
    expect(await seen(page, second, [[0.5, 0.5], [0.9, 0.5], [0.03, 0.05]])).toEqual([BLUE, BLUE, PAPER]);
    await expect.poll(() => seen(page, third, [[0.5, 0.5]])).toEqual([GREEN]);

    /* The word is written where the file says, in its colour. */
    const right = Array.from({ length: 800 }, (_, i): Place => [
        0.51 + (i % 40) * 0.012,
        0.02 + Math.floor(i / 40) * 0.025,
    ]);
    const ink = (await seen(page, first, right)).filter((px) => px !== undefined && (px[0] ?? 255) < 120);
    expect(ink.length).toBeGreaterThan(40);

    await settle(page);
    const saved = new Uint8Array(await saveFile(page));
    for (const [name, file] of media) {
        expect(readZipEntry(saved, name), `${name} as it came`).toEqual(file);
    }
});
