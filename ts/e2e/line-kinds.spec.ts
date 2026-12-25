import { expect, test, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { ink, keys, open, place, type, withPictures } from './helpers/arabic';

/* Issue #1288 — what makes a line higher, and what must not. The numbers are
 * those of Word's own PDFs (`tools/layout-compare`, `raised` and `kinds`). */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const look = (font: string, points: number): string =>
    `<w:rPr><w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:cs="${font}"/>` +
    `<w:sz w:val="${points * 2}"/><w:szCs w:val="${points * 2}"/></w:rPr>`;

/** An empty paragraph in `font` to type into, and one below it. */
async function emptyLine(page: Page, font: string, points: number, paragraph = ''): Promise<void> {
    const mark = look(font, points);
    const body =
        `<w:p><w:pPr>${paragraph}${mark}</w:pPr></w:p>` +
        `<w:p><w:pPr>${paragraph}</w:pPr><w:r><w:t>below</w:t></w:r></w:p>`;
    await boot(page);
    await open(page, storedDocx(documentXml(body)));
    await keys(page, 'Control+Home');
}

/** Where the line below begins. */
const below = async (page: Page): Promise<number> => (await place(page, 1, 'below', 'below')).top;

for (const [direction, paragraph] of [
    ['left to right', ''],
    ['right to left', '<w:bidi/>'],
] as const) {
    test(`letters raised and lowered with the keys stand as in Word and move no line, ${direction}`, async ({
        page,
    }) => {
        await emptyLine(page, 'Arial', 48, paragraph);
        await type(page, 'H');
        const next = await below(page);
        await keys(page, 'Control+Home', 'End');
        await keys(page, 'Control+Shift+Equal');
        await type(page, 'H');
        await keys(page, 'Control+Shift+Equal');
        await type(page, 'H');
        await keys(page, 'Control+Equal');
        await type(page, 'H');
        await keys(page, 'Control+Equal');
        expect(await below(page), 'the line below stays where it is').toBe(next);

        const letters = await ink(page, await place(page, 0, 'HHHH', 'HHHH'));
        expect(letters).toHaveLength(4);
        const [plain, raised, , lowered] = letters.map((l) => ({ ...l, high: l.bottom - l.top }));
        /* 48 pt are 64 px: Word sets them in 31 pt, 16.5 pt up and 3.5 pt down. */
        expect(raised!.high / plain!.high).toBeCloseTo(31 / 48, 1);
        expect(lowered!.high).toBe(raised!.high);
        expect(plain!.bottom - raised!.bottom).toBeGreaterThanOrEqual(21);
        expect(plain!.bottom - raised!.bottom).toBeLessThanOrEqual(24);
        expect(lowered!.bottom - plain!.bottom).toBeGreaterThanOrEqual(4);
        expect(lowered!.bottom - plain!.bottom).toBeLessThanOrEqual(6);
    });
}

test('an Arabic line is as high with its first letter as with a sentence, in any font', async ({ page }) => {
    for (const font of ['Traditional Arabic', 'Sakkal Majalla', 'Simplified Arabic', 'Arial', 'A Font Nobody Has']) {
        await emptyLine(page, font, 20, '<w:bidi/>');
        await type(page, 'س');
        const next = await below(page);
        await keys(page, 'Control+Home', 'End');
        /* Of a font nobody has Word takes the digits from Cambria, whose lines are a little higher. */
        const digits = font === 'A Font Nobody Has' ? [] : [' 25/12'];
        for (const more of ['لام', ' عليكم', '، ', 'مُحَمَّد', ...digits]) {
            await type(page, more);
            const now = await below(page);
            await keys(page, 'Control+Home', 'End');
            expect(now, `${font}: the line below after «${more}»`).toBe(next);
        }
    }
});
