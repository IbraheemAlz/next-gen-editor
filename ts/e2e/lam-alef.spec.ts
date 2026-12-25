import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import { at, blank, caret, ink, keys, open, place, spoken, type, withPictures } from './helpers/arabic';
import { docxPackage, sectPr } from './helpers/picture-docx';
import { pickTableSize } from './helpers/tables';

/* Issue #1471 - لا is one sign of two letters, and the caret stops between
 * them, as in Word and in Google Docs: with the arrow keys, with a click into
 * the middle of the sign and with Shift. */

const FONTS = ['Arial', 'Times New Roman', 'Calibri', 'Cairo', 'Amiri', 'Traditional Arabic'];
const LINE = 'الذين لا يبخلون';
const FORMS = 'لا لأ لإ لآ لَا';

const paragraph = (font: string, text: string): string =>
    '<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr>' +
    `<w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:cs="${font}"/>` +
    `<w:sz w:val="48"/><w:szCs w:val="48"/><w:rtl/></w:rPr><w:t>${text}</w:t></w:r></w:p>`;

/** The first paragraph's text as it is stored. */
const text = async (page: Page, n = 0): Promise<string> =>
    (await spoken(page))[n]!.replace(/^rtl: /, '');

test('the caret stops in the middle of the sign, in every font', async ({ page }) => {
    test.setTimeout(120_000);
    await withPictures(page);
    await blank(page);
    const body = FONTS.map((font) => paragraph(font, LINE)).join('') + sectPr(1440);
    await open(page, docxPackage({ body }));

    for (const [n, font] of FONTS.entries()) {
        const sign = await place(page, n, LINE, 'لا');
        const width = sign.right - sign.left;
        const y = (sign.top + sign.bottom) / 2;
        const card = (await page.locator('.editor-page').first().boundingBox())!;
        const click = async (part: number): Promise<void> => {
            await page.mouse.click(card.x + sign.left + width * part, card.y + y);
            await settle(page);
        };

        /* The arrow key: into the middle, then behind the sign. */
        await click(0.97);
        expect(await at(page, LINE), font).toBe('الذين |لا يبخلون');
        await keys(page, 'ArrowLeft');
        expect(await at(page, LINE), font).toBe('الذين ل|ا يبخلون');
        const { x, y: top, h } = (await caret(page))!;
        const part = (x - sign.left) / width;
        expect(part, `${font}: how far from the left side of the sign`).toBeGreaterThan(0.3);
        expect(part, `${font}: how far from the left side of the sign`).toBeLessThan(0.7);
        /* There it stands in the ink of the letters. */
        const shapes = await ink(page, { ...sign, top, bottom: top + h });
        expect(shapes[0]!.left, font).toBeLessThan(x);
        expect(shapes.at(-1)!.right, font).toBeGreaterThan(x);
        await keys(page, 'ArrowLeft');
        expect(await at(page, LINE), font).toBe('الذين لا| يبخلون');

        /* A click into the middle, and a letter there. */
        await click(0.45);
        expect(await at(page, LINE), font).toBe('الذين ل|ا يبخلون');
        await type(page, 'ن');
        expect(await text(page, n), font).toBe('الذين لنا يبخلون');
        await keys(page, 'Control+z');
        expect(await text(page, n), font).toBe(LINE);

        /* Shift marks one letter: half of the sign. */
        await click(0.97);
        await keys(page, 'Shift+ArrowLeft');
        expect(await at(page, LINE), font).toBe('الذين [ل]ا يبخلون');
        const marked = page.locator('.selection-rect');
        await expect(marked).toHaveCount(1);
        const { width: half } = (await marked.boundingBox())!;
        expect(half / width, font).toBeGreaterThan(0.3);
        expect(half / width, font).toBeLessThan(0.7);
    }
});

test('Backspace takes the lam, Delete the alef', async ({ page }) => {
    await blank(page);
    await type(page, 'سلام');
    const middle = async (): Promise<void> => {
        await keys(page, 'Home', 'ArrowLeft', 'ArrowLeft');
        expect(await at(page, 'سلام')).toBe('سل|ام');
    };
    await middle();
    await keys(page, 'Backspace');
    expect(await text(page)).toBe('سام');
    await keys(page, 'Control+z');
    await middle();
    await keys(page, 'Delete');
    expect(await text(page)).toBe('سلم');
    await keys(page, 'Control+z');
    expect(await text(page)).toBe('سلام');
});

const press = async (page: Page, tab: Parameters<typeof ribbonTool>[1], name: string): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

const PLACES: Record<string, (page: Page) => Promise<void>> = {
    'the page': async () => {},
    'a cell': (page) => pickTableSize(page, 3, 2),
    'the header': (page) => press(page, 'Insert', 'Edit header'),
    'a text box': (page) => press(page, 'Insert', 'Insert text box'),
};

for (const [where, go] of Object.entries(PLACES)) {
    test(`the arrows meet every letter of the five forms in ${where}`, async ({ page }) => {
        await blank(page);
        await go(page);
        await type(page, FORMS);
        /* A letter with its marks is one place. */
        const cuts = [...FORMS.matchAll(/\p{L}\p{M}*|\s/gu)].map((m) => m.index);
        const stops = [...cuts, FORMS.length].map((i) => `${FORMS.slice(0, i)}|${FORMS.slice(i)}`);
        const met = async (key: string): Promise<string[]> => {
            const seen = [await at(page, FORMS)];
            while (seen.length < stops.length) {
                await keys(page, key);
                seen.push(await at(page, FORMS));
            }
            return seen;
        };
        await keys(page, 'Home');
        expect(await met('ArrowLeft')).toEqual(stops);
        expect(await met('ArrowRight')).toEqual([...stops].reverse());
    });
}
