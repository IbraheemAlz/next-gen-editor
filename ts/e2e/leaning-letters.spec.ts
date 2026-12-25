import { expect, test, type Page } from '@playwright/test';
import { boot, ribbonTool, settle, sizeDocument } from './helpers/editor';
import {
    blank,
    keys,
    open,
    picture,
    place,
    sameAfterReopening,
    type,
    withPictures,
} from './helpers/arabic';
import { storedDocx } from './helpers/docx';

/* Issue #900 — no letter loses ink to what stands beside it or behind it: the
 * alef inside the box of its lam, a vowel sign over the next letter, an italic
 * f over an upright one, on white paper, on a colour, where a colour begins in
 * the middle of a word.
 *
 * The measure is the green part of the page's picture. Black ink and red ink
 * take the same from it, yellow behind the letters takes nothing: a line with
 * colours in it is there what the same line is without them, pixel by pixel. */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

interface Greens {
    wide: number;
    of: Uint8Array;
}

/** The green part of `box` of page 1's picture, of all of it without one. */
async function greens(
    page: Page,
    box?: { left: number; right: number; top: number; bottom: number },
): Promise<Greens> {
    const png = (await picture(page))!.toString('base64');
    const [wide, base64] = await page.evaluate(
        async ([png, box]) => {
            const blob = await (await fetch(`data:image/png;base64,${png}`)).blob();
            const image = await createImageBitmap(blob);
            const pen = new OffscreenCanvas(image.width, image.height).getContext('2d')!;
            pen.drawImage(image, 0, 0);
            const from = [box?.left ?? 0, box?.top ?? 0].map((v) => Math.max(0, Math.floor(v)));
            const [x, y] = [from[0]!, from[1]!];
            const w = Math.min(image.width, Math.ceil(box?.right ?? Infinity)) - x;
            const h = Math.min(image.height, Math.ceil(box?.bottom ?? Infinity)) - y;
            const { data } = pen.getImageData(x, y, w, h);
            let out = '';
            for (let i = 1; i < data.length; i += 4) out += String.fromCharCode(data[i]!);
            return [w, btoa(out)] as const;
        },
        [png, box] as const,
    );
    return { wide, of: new Uint8Array(Buffer.from(base64, 'base64')) };
}

/** What `now` has less ink of than `whole`, in pixels full of it, and how much
 *  ink that has. */
function lost(now: Greens, whole: Greens): { most: number; ink: number } {
    expect([now.wide, now.of.length]).toEqual([whole.wide, whole.of.length]);
    let [most, ink] = [0, 0];
    whole.of.forEach((green, i) => {
        most = Math.max(most, Math.abs(now.of[i]! - green));
        ink += (255 - green) / 255;
    });
    return { most, ink };
}

/** The lines of ink from the top of the page down, each as wide as its ink. */
function lines({ wide, of }: Greens): Greens[] {
    const inked = (i: number): boolean => of[i]! < 250;
    const row = (y: number): number[] => Array.from({ length: wide }, (_, x) => y * wide + x);
    const found: Greens[] = [];
    let band: number[] = [];
    for (let y = 0; y <= of.length / wide; y++) {
        if (y < of.length / wide && row(y).some(inked)) {
            band.push(y);
            continue;
        }
        if (band.length === 0) continue;
        const columns = Array.from({ length: wide }, (_, x) => x).filter((x) =>
            band.some((y) => inked(y * wide + x)),
        );
        const [from, to] = [columns[0]!, columns.at(-1)! + 1];
        const cut = band.flatMap((y) => [...of.subarray(y * wide + from, y * wide + to)]);
        found.push({ wide: to - from, of: new Uint8Array(cut) });
        band = [];
    }
    return found;
}

const press = async (page: Page, name: string, choice: () => Promise<void>): Promise<void> => {
    await (await ribbonTool(page, 'Home', name)).click();
    await choice();
    await settle(page);
};
const LOOKS: Record<string, (page: Page) => Promise<void>> = {
    'a marker': (page) =>
        press(page, 'Highlight colour', () =>
            page.getByRole('gridcell', { name: '#ffff00' }).click(),
        ),
    'red letters': (page) =>
        press(page, 'Text colour', () =>
            page.getByRole('radio', { name: 'Red', exact: true }).click(),
        ),
};

const TEXTS: Array<[text: string, parts: string[]]> = [
    ['السلام لا الأول بخط يجوز', ['لا', 'أ', 'خ', 'جو']],
    /* A shadda with a kasra, with two dammas, a word with all its signs. */
    ['مُحَمَّدٌ رَبِّ اللَّهُ كِتَابًا شَدٌّ', ['مَّ', 'بِّ', 'لَّ', 'دٌّ']],
    ['AVATAR To (fjord) Way', ['V', 'o', 'j', 'W']],
];
for (const size of [12, 26]) {
    test(`a colour that begins or ends in a word takes no ink from it, ${size} pt`, async ({ page }) => {
        await blank(page);
        await type(page, TEXTS.map(([text]) => text).join('\n'));
        await sizeDocument(page, size);
        for (const [i, [text, parts]] of TEXTS.entries()) {
            const line = await place(page, i, text, text);
            const box = { ...line, left: line.left - 9, right: line.right + 9 };
            const whole = await greens(page, box);
            for (const [j, part] of parts.entries()) {
                await place(page, i, text, part);
                const name = Object.keys(LOOKS)[j % 2]!;
                await LOOKS[name]!(page);
                const { most, ink } = lost(await greens(page, box), whole);
                expect(ink, `«${text}» has ink`).toBeGreaterThan(100);
                /* A level or two is how a colour is rounded. */
                expect(most, `${name} on «${part}» of «${text}»`).toBeLessThan(6);
            }
        }
        await sameAfterReopening(page);
    });
}

/* ---- a colour behind the text --------------------------------------------- */

const NAMES =
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' +
    'xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" ' +
    'xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" ' +
    'xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"';
const YELLOW = '<w:shd w:val="clear" w:color="auto" w:fill="FFFF00"/>';

/** A line of its own: on white paper, on a shaded paragraph, with a marker
 *  over all of it, in a white and in a yellow cell, in a white and in a yellow
 *  text box. Each begins, and ends, on a whole pixel, or its letters stand a
 *  little otherwise beside each other. */
function grounds(line: (rpr: string) => string, rtl: boolean): string {
    const ppr = (own = ''): string =>
        `<w:pPr>${own}<w:spacing w:before="0" w:after="120"/>${rtl ? '<w:bidi/>' : ''}</w:pPr>`;
    const p = (own = '', rpr = ''): string => `<w:p>${ppr(own)}${line(rpr)}</w:p>`;
    const cell = (fill: string): string =>
        `<w:tr><w:tc><w:tcPr><w:tcW w:w="5010" w:type="dxa"/>${fill}</w:tcPr>${p()}</w:tc></w:tr>`;
    const table =
        '<w:tbl><w:tblPr><w:tblW w:w="5010" w:type="dxa"/></w:tblPr><w:tblGrid>' +
        `<w:gridCol w:w="5010"/></w:tblGrid>${cell('')}${cell(YELLOW)}</w:tbl>`;
    const size = 'cx="3200400" cy="628650"';
    const inside = 'lIns="95250" tIns="47625" rIns="95250" bIns="47625"';
    const box = (id: number, fill: string): string =>
        `<w:p><w:pPr><w:spacing w:before="0" w:after="0"/></w:pPr><w:r><w:drawing><wp:inline><wp:extent ${size}/>` +
        `<wp:docPr id="${id}" name="Box ${id}"/><a:graphic><a:graphicData ` +
        'uri="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"><wps:wsp>' +
        `<wps:cNvSpPr txBox="1"/><wps:spPr><a:xfrm><a:off x="0" y="0"/><a:ext ${size}/></a:xfrm>` +
        `<a:prstGeom prst="rect"><a:avLst/></a:prstGeom>${fill}<a:ln><a:noFill/></a:ln></wps:spPr>` +
        `<wps:txbx><w:txbxContent>${p()}</w:txbxContent></wps:txbx><wps:bodyPr ${inside}/></wps:wsp>` +
        '</a:graphicData></a:graphic></wp:inline></w:drawing></w:r></w:p>';
    const yellow = '<a:solidFill><a:srgbClr val="FFFF00"/></a:solidFill>';
    const lines = [p(), p(YELLOW), p('', '<w:highlight w:val="yellow"/>')];
    const paper =
        '<w:sectPr><w:pgSz w:w="11910" w:h="16845"/><w:pgMar w:top="1440" w:right="1440" ' +
        'w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';
    return `${lines.join('')}${table}${box(1, '<a:noFill/>')}${box(2, yellow)}<w:p/>${paper}`;
}

const run = (text: string, rpr: string): string =>
    `<w:r><w:rPr>${rpr}</w:rPr><w:t xml:space="preserve">${text}</w:t></w:r>`;
const FACE = '<w:rFonts w:ascii="Times New Roman" w:hAnsi="Times New Roman" w:cs="Times New Roman"/>';

test('letters are whole on every ground, italic ones beside upright ones too', async ({ page }) => {
    const latin = (own: string): string => {
        const look = (i: string): string => `${FACE}${i}<w:sz w:val="52"/>${own}`;
        const [italic, upright] = [look('<w:i/>'), look('')];
        return (
            run('of', italic) + run('l f', upright) + run('f', italic) + run(') jaf', upright) +
            run('W', italic) + run('j', upright)
        );
    };
    const arabic = (own: string): string => {
        const look = (i: string): string => `${FACE}${i}<w:szCs w:val="52"/>${own}<w:rtl/>`;
        const [italic, upright, bold] = [look('<w:iCs/>'), look(''), look('<w:bCs/>')];
        return (
            run('السلام لا ', upright) + run('الأو', italic) + run('ل رَبِّ', upright) +
            run('اللَّهُ', bold) + run(' بخط', upright)
        );
    };
    await boot(page);
    for (const [name, line, rtl] of [
        ['Latin', latin, false],
        ['Arabic', arabic, true],
    ] as const) {
        const body = grounds(line, rtl);
        await open(
            page,
            storedDocx(
                '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
                    `<w:document ${NAMES}><w:body>${body}</w:body></w:document>`,
            ),
        );
        const [plain, ...others] = lines(await greens(page));
        expect(others, `${name}: seven lines`).toHaveLength(6);
        const where = ['shaded', 'marked', 'white cell', 'yellow cell', 'box', 'yellow box'];
        for (const [i, other] of others.entries()) {
            const { most, ink } = lost(other, plain!);
            expect(ink).toBeGreaterThan(300);
            expect(most, `${name}, ${where[i]}`).toBeLessThan(6);
        }
    }
    /* A selected cell is shown over the letters: they stay as they are. */
    const before = await greens(page);
    await keys(page, 'Control+a');
    expect(lost(await greens(page), before).most).toBe(0);
});
