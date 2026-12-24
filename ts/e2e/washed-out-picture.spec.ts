import { test, expect } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { pixels } from './helpers/images';
import { docxPackage, floatingPictureRun, png, REL, sectPr } from './helpers/picture-docx';
import { openDocx } from './helpers/tables';

/* Issue #1033 — Word's washout (a picture watermark) as measured in Word: each
 * colour becomes 0.3 x value + 205, and what the picture covers it covers: the
 * colour of the page shows only through its clear parts. */

const INCH = 914_400;
type Rgb = [number, number, number];

const PICTURES: Array<{ file: Rgb; alpha?: number; seen: (paper: Rgb) => Rgb }> = [
    { file: [0, 0, 0], seen: () => [205, 205, 205] },
    { file: [0xc0, 0, 0], seen: () => [255, 205, 205] },
    { file: [0x1f, 0x77, 0xb4], seen: () => [0xd6, 0xf0, 255] },
    { file: [255, 255, 255], seen: () => [255, 255, 255] },
    { file: [0, 0, 0], alpha: 0, seen: (paper) => paper },
    { file: [0, 0, 0], alpha: 128, seen: ([r, g, b]) => [(r + 205) / 2, (g + 205) / 2, (b + 205) / 2] },
];

/** Word's own picture watermark, 2 x 1 inches in the middle of the margins. */
const WATERMARK =
    '<w:r><w:pict xmlns:v="urn:schemas-microsoft-com:vml" xmlns:o="urn:schemas-microsoft-com:office:office">' +
    '<v:shape id="WordPictureWatermark1" type="#_x0000_t75" style="position:absolute;margin-left:0;margin-top:0;' +
    'width:144pt;height:72pt;z-index:-251658752;mso-position-horizontal:center;' +
    'mso-position-horizontal-relative:margin;mso-position-vertical:center;mso-position-vertical-relative:margin">' +
    '<v:imagedata r:id="rId1" gain="19661f" blacklevel="22938f"/></v:shape></w:pict></w:r>';

test('a washed-out picture has the colours of Word, whatever the colour of the page', async ({ page }) => {
    await boot(page);
    const pale = (run: string) =>
        run.replace(/<a:blip (r:embed="[^"]+")\/>/, '<a:blip $1><a:lum bright="70000" contrast="-70000"/></a:blip>');
    const floats = PICTURES.map((_, i) =>
        pale(
            floatingPictureRun(`rId${i + 20}`, {
                x: INCH * (0.5 + i),
                y: INCH,
                cx: 0.75 * INCH,
                cy: 0.75 * INCH,
                id: i + 1,
            }),
        ),
    );
    await openDocx(
        page,
        'washout.docx',
        docxPackage({
            body: `<w:p>${floats.join('')}</w:p>${sectPr(1440, '<w:headerReference w:type="default" r:id="rId9"/>')}`,
            docRels: [
                ['rId9', `${REL}header`, 'header1.xml'],
                ...PICTURES.map((_, i): [string, string, string] => [
                    `rId${i + 20}`,
                    `${REL}image`,
                    `media/float${i}.png`,
                ]),
            ],
            header: { xml: `<w:p>${WATERMARK}</w:p>`, rels: [['rId1', `${REL}image`, 'media/mark.png']] },
            media: [
                ['word/media/mark.png', png(20, 10, [0xc0, 0, 0])],
                ...PICTURES.map((p, i): [string, Uint8Array] => [
                    `word/media/float${i}.png`,
                    png(16, 16, p.file, p.alpha),
                ]),
            ],
        }),
    );
    await settle(page);

    const middles = PICTURES.map((_, i) => ({ x: 96 * (0.875 + i), y: 96 * 1.375 }));
    /* A4, one inch of margins on every side. */
    middles.push({ x: 794 / 2, y: 1123 / 2 });
    const wrong = async (paper: Rgb) => {
        const got = await pixels(page, middles);
        const want = [...PICTURES.map((p) => p.seen(paper)), [255, 205, 205]];
        return want
            .map((w, i) => ({ want: w, got: got[i]?.slice(0, 3) }))
            .filter(({ want, got }) => !got || want.some((v, c) => Math.abs(v - got[c]!) > 2));
    };
    await expect.poll(() => wrong([255, 255, 255]), { timeout: 15_000 }).toEqual([]);

    await openTab(page, 'Layout');
    await page.getByRole('button', { name: 'Page color', exact: true }).click();
    const palette = page.getByRole('menu', { name: 'Page color' });
    const light = palette.getByRole('menuitemradio', { name: 'Orange, Accent 2, Lighter 80%' });
    const shown = await light.evaluate((e) => getComputedStyle(e).backgroundColor);
    const paper = (shown.match(/\d+/g) ?? []).slice(0, 3).map(Number) as Rgb;
    expect(paper).not.toEqual([255, 255, 255]);
    await light.click();
    await expect.poll(() => wrong(paper), { timeout: 15_000 }).toEqual([]);
});
