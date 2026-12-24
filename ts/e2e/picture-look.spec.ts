import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { saveFile } from './helpers/files';
import type { Framed } from './helpers/framed-pictures';
import { clickRect, images, pixels, waitForImages } from './helpers/images';
import { docxPackage, floatingPictureRun, png, REL, sectPr } from './helpers/picture-docx';
import { wrapText } from './helpers/picture-tools';
import { openDocx } from './helpers/tables';

/* Issues #1338 / #869 / #942 — a picture looks as its file says: with its
 * border around it, cut to its shape, with its shadow. Four green pictures of
 * 1 x 1 in, 1.5 in apart, on a page without text; the evidence is the painted
 * page (`probePagePixels`) and the saved package. */

const INCH = 914_400;
const GREEN = [32, 176, 64];
const RED = [255, 0, 0];
const WHITE = [255, 255, 255];

const RECT = '<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>';
/** 6 pt, red. */
const BORDER = '<a:ln w="76200"><a:solidFill><a:srgbClr val="FF0000"/></a:solidFill><a:miter lim="800000"/></a:ln>';
/** Black at 40 %, 6 pt to the right and as much down, without a soft edge. */
const SHADOW =
    '<a:effectLst><a:outerShdw blurRad="0" dist="107763" dir="2700000" algn="tl" rotWithShape="0">' +
    '<a:prstClr val="black"><a:alpha val="40000"/></a:prstClr></a:outerShdw></a:effectLst>';
const LOOKS = [
    RECT,
    `${RECT}${BORDER}`,
    '<a:prstGeom prst="ellipse"><a:avLst/></a:prstGeom>',
    `${RECT}<a:ln><a:noFill/></a:ln>${SHADOW}`,
];

const file = (): Uint8Array =>
    docxPackage({
        body:
            `<w:p>${LOOKS.map((look, i) =>
                floatingPictureRun('rId5', {
                    x: INCH * (1 + 1.5 * i),
                    y: 2 * INCH,
                    cx: INCH,
                    cy: INCH,
                    id: i + 1,
                }).replace(RECT, look),
            ).join('')}</w:p>` + sectPr(1440),
        docRels: [['rId5', `${REL}image`, 'media/image1.png']],
        media: [['word/media/image1.png', png(64, 64, [32, 176, 64])]],
    });

/** Points of picture `i`, in points of the page from its top-left corner. */
const at = (i: number, x: number, y: number): { x: number; y: number } => ({
    x: (96 * (72 + 108 * i + x)) / 72,
    y: (96 * (144 + y)) / 72,
});

/** What the page shows at each place, waited for: the bitmap comes later. */
async function shows(
    page: Page,
    want: Array<[i: number, x: number, y: number, colour: number[], what: string]>,
): Promise<void> {
    const wrong = async (): Promise<string[]> => {
        const got = await pixels(page, want.map(([i, x, y]) => at(i, x, y)));
        const off = (colour: number[], n: number): boolean =>
            colour.some((c, k) => Math.abs((got[n]?.[k] ?? -1) - c) > 12);
        return want.flatMap(([, , , colour, what], n) =>
            off(colour, n) ? [`${what} is not ${colour} but ${got[n]}`] : [],
        );
    };
    await expect.poll(wrong, { timeout: 15_000 }).toEqual([]);
}

test('a picture has its border, its shape and its shadow, and keeps them when its wrap changes', async ({
    page,
}) => {
    await boot(page);
    await openDocx(page, 'looks.docx', file());
    await waitForImages(page, 4);
    const grey = [153, 153, 153];
    const looks: Parameters<typeof shows>[1] = [
        [0, 3, 3, GREEN, 'the corner of a plain picture'],
        [0, -3, 36, WHITE, 'beside a plain picture'],
        [1, 3, 3, GREEN, 'the corner of a bordered picture'],
        [1, -3, 36, RED, 'the border on the left'],
        [1, 75, 75, RED, 'the border at the corner'],
        [1, -9, 36, WHITE, 'beside the border'],
        [2, 36, 36, GREEN, 'the middle of an oval picture'],
        [2, 36, 3, GREEN, 'the top of an oval picture'],
        [2, 3, 3, WHITE, 'the corner of an oval picture'],
        [2, 69, 69, WHITE, 'the other corner'],
        [3, 69, 69, GREEN, 'the corner of a picture with a shadow'],
        [3, 75, 36, grey, 'the shadow on the right'],
        [3, 36, 75, grey, 'the shadow below'],
        [3, 75, 2, WHITE, 'above the shadow'],
        [3, -3, 36, WHITE, 'left of a picture with a shadow'],
    ];
    await shows(page, looks);

    /* The edge of the oval is smooth: on most rows of its upper half there is a
     * pixel between the picture and the page. */
    const rows = Array.from({ length: 12 }, (_, k) => 4 + 2.25 * k);
    const left = rows.flatMap((y) => Array.from({ length: 48 }, (_, k) => at(2, 0.75 * k, y)));
    const between = (await pixels(page, left)).filter((p) => p![0]! > 60 && p![0]! < 230);
    expect(between.length).toBeGreaterThan(rows.length / 2);

    /* Another wrap is another wrap and nothing else. */
    const before = readZipEntry(await saveFile(page), 'word/document.xml');
    await clickRect(page, (await images(page))[1]!.rect);
    await wrapText(page, 'Square');
    const wraps = async () => ((await images(page)) as Framed[]).map((i) => i.wrap);
    await expect.poll(async () => (await wraps()).filter((w) => w === 'square').length).toBe(1);
    await settle(page);
    await shows(page, looks);
    const after = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(after).toContain('<wp:wrapSquare');
    expect(after.replace(/<wp:wrapSquare[^>]*\/>/, '<wp:wrapNone/>')).toBe(before);
});
