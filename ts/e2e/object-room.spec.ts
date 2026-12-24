import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { RED, pixels, waitForImages, type Img } from './helpers/images';
import { REL, docxPackage, pictureRun, png, sectPr } from './helpers/picture-docx';
import { block, caretRectsAt, openDocx, type Rect } from './helpers/tables';

/* Issues #945 / #1276 — a line of text gives an object the room its file asks
 * for (`<wp:effectExtent>`): a border of 12 pt that the file says stays clear
 * of the words beside it and of the lines above and below. Word works no room
 * out of a border or a turn: where the file leaves none, the border lies over
 * the words. (Word for the web, 24 December 2026.) */

test.use({ viewport: { width: 1280, height: 1000 } });

const PT = 12_700;
const [WIDTH, HEIGHT, BORDER] = [80, 40, 12];
const PURPLE = '#c000c0';
const PAPER = '#ffffff';

/** The picture, 80 x 40 pt with a border of 12 pt outside it; the file asks for
 *  `past` points on each side, and says how far it is turned. */
const bordered = (past: number, degrees = 0): string => {
    const edge = past * PT;
    return pictureRun('rId5', WIDTH * PT, HEIGHT * PT)
        .replace(
            '<wp:docPr',
            `<wp:effectExtent l="${edge}" t="${edge}" r="${edge}" b="${edge}"/><wp:docPr`,
        )
        .replace('<a:xfrm>', degrees === 0 ? '<a:xfrm>' : `<a:xfrm rot="${degrees * 60_000}">`)
        .replace(
            '</pic:spPr>',
            `<a:ln w="${BORDER * PT}"><a:solidFill><a:srgbClr val="C000C0"/></a:solidFill>` +
                '<a:miter lim="800000"/></a:ln></pic:spPr>',
        );
};

const words = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const line = (object: string): string =>
    '<w:p><w:pPr><w:spacing w:before="0" w:after="0" w:line="240" w:lineRule="auto"/></w:pPr>' +
    `${words('aaa ')}${object}${words(' bbb')}</w:p>`;

const FILE = docxPackage({
    body:
        line(bordered(BORDER)) +
        line(bordered(0)) +
        line(bordered(0, 90)) +
        line('') +
        sectPr(1440),
    docRels: [['rId5', `${REL}image`, 'media/image1.png']],
    media: [['word/media/image1.png', png(64, 32, [208, 32, 32])]],
});

/** The carets in front of the picture of paragraph `i` and behind it. */
async function around(page: Page, i: number): Promise<[Rect, Rect]> {
    const [before, behind] = await caretRectsAt(page, [
        { steps: block(i), offset: 4 },
        { steps: block(i), offset: 7 },
    ]);
    return [before!, behind!];
}

async function colours(
    page: Page,
    want: Array<[x: number, y: number, hex: string, what: string]>,
): Promise<void> {
    await expect
        .poll(
            async () => {
                const seen = await pixels(
                    page,
                    want.map(([x, y]) => ({ x, y })),
                );
                return want.map(([, , hex, what], i) => {
                    const [r, g, b] = [1, 3, 5].map((k) => parseInt(hex.slice(k, k + 2), 16));
                    const p = seen[i];
                    const same =
                        !!p && [r! - p[0], g! - p[1], b! - p[2]].every((d) => Math.abs(d) <= 12);
                    return same ? what : `${what}: ${String(p)}`;
                });
            },
            { timeout: 15_000 },
        )
        .toEqual(want.map(([, , , what]) => what));
}

test('a line keeps clear what the file asks for around a picture, and no more', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'room.docx', FILE);
    const listed = await waitForImages(page, 3);
    await settle(page);
    const pictures = [...listed].sort((a, b) => a.path.steps[0]!.idx - b.path.steps[0]!.idx);
    const [clear, over, onItsSide] = pictures as [Img, Img, Img];
    const pt = clear.rect.w / WIDTH;
    const near = (a: number, b: number, what: string): void =>
        expect(Math.abs(a - b), `${what}: ${a} is ${b}`).toBeLessThan(0.75);

    /* Beside it: the border's width on each side, or nothing. */
    const [before, behind] = await around(page, 0);
    near(behind.x - before.x, (WIDTH + 2 * BORDER) * pt, 'the room asked for');
    near(clear.rect.x - before.x, BORDER * pt, 'the picture behind its border');
    const [bare, bareEnd] = await around(page, 1);
    near(bareEnd.x - bare.x, WIDTH * pt, 'no room asked for');
    near(over.rect.x, bare.x, 'the picture at the pen');

    /* On its side it is as wide as it was high. */
    const [side, sideEnd] = await around(page, 2);
    near(sideEnd.x - side.x, HEIGHT * pt, 'a quarter turn');
    near(onItsSide.rect.x + onItsSide.rect.w / 2, (side.x + sideEnd.x) / 2, 'its middle');

    /* Above and below: a line ends where its carets end, and the text of the
       page begins 1 in from its top. */
    const last = (await caretRectsAt(page, [{ steps: block(3) }]))[0]!;
    const [end0, end1, end2] = [before, bare, side].map((r) => r.y + r.h) as [number, number, number];
    near(clear.rect.y, (72 + BORDER) * pt, 'the border begins with the text of the page');
    near(over.rect.y, end0, 'the next line begins below the room');
    near(end0 - 72 * pt - (end1 - end0), 2 * BORDER * pt, 'so much higher is the line');
    near(end2 - end1 - (end1 - end0), (WIDTH - HEIGHT) * pt, 'a quarter turn stands up');
    near(last.y, end2, 'and the text goes on below it');

    /* What a reader sees at half the picture's height: the border in its room,
       or over the place of the word in front. */
    const level = (img: Img): number => img.rect.y + img.rect.h / 2;
    await colours(page, [
        [before.x - 2 * pt, level(clear), PAPER, 'clear of the word'],
        [before.x + 6 * pt, level(clear), PURPLE, 'its border'],
        [before.x + 20 * pt, level(clear), RED, 'the picture'],
        [behind.x - 6 * pt, level(clear), PURPLE, 'its border on the right'],
        [behind.x + 2 * pt, level(clear), PAPER, 'clear of the word behind'],
        [bare.x - 6 * pt, level(over), PURPLE, 'the border over the word'],
        [bare.x + 6 * pt, level(over), RED, 'the picture at the pen'],
        [bareEnd.x + 6 * pt, level(over), PURPLE, 'the border over the word behind'],
    ]);
});
