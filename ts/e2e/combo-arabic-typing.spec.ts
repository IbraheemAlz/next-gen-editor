import { expect, test, type Page } from '@playwright/test';
import { ribbonTool, settle } from './helpers/editor';
import {
    blank,
    caret,
    ink,
    keys,
    oneStep,
    place,
    sameAfterReopening,
    spoken,
    type,
    withPictures,
} from './helpers/arabic';
import { pickTableSize } from './helpers/tables';

/* An Arabic document from the first word to the printed page, part 1: typing.
 * The keys are those of an Arabic keyboard, the looks are read off the page's
 * own picture. */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

const press = async (
    page: Page,
    tab: Parameters<typeof ribbonTool>[1],
    name: string,
): Promise<void> => {
    await (await ribbonTool(page, tab, name)).click();
    await settle(page);
};

test('the first Arabic letter sends every empty place to the right', async ({ page }) => {
    await blank(page);
    const goesRight = async (where: string, letter: string): Promise<void> => {
        const empty = (await caret(page))!;
        await type(page, letter);
        const line = page.locator('.a11y-mirror p').filter({ hasText: letter });
        await expect(line, where).toHaveAttribute('dir', 'rtl');
        expect((await caret(page))!.x, `${where}: from the left edge to the right one`).toBeGreaterThan(
            empty.x + 100,
        );
    };
    await pickTableSize(page, 3, 2);
    await goesRight('a cell', 'ج');
    await press(page, 'Insert', 'Edit header');
    await goesRight('the header', 'ر');
    await press(page, 'Header & Footer', 'Edit footer');
    await goesRight('the footer', 'ت');
    await keys(page, 'Escape');
    await keys(page, 'Control+End');
    await goesRight('the page', 'ن');
    await press(page, 'References', 'Insert footnote');
    await goesRight('a footnote', 'ح');
    await keys(page, 'Escape');
    await press(page, 'Insert', 'Insert text box');
    await goesRight('a text box', 'ص');
});

test('#1245: a line that begins with a bracket, a quotation mark or a number goes to the right with its first Arabic letter', async ({
    page,
}) => {
    for (const line of ['(ملاحظة) نص', '«اقتباس» نص', '1. بند', '24/12/2026 تاريخ', '٢٥ ريالا']) {
        await blank(page);
        await type(page, line);
        expect(await spoken(page)).toEqual([`rtl: ${line}`]);
    }
});

/** Lines of a report and their parts as one reads them, from the right. */
const LINES: Array<[line: string, parts: string[]]> = [
    ['اشتريت Microsoft Word أمس.', ['اشتريت', 'Microsoft', 'أمس', '.']],
    ['Microsoft Word برنامج معروف.', ['Word', 'برنامج', 'معروف', '.']],
    ['أستخدم برنامج Microsoft Word.', ['أستخدم', 'برنامج', 'Word', '.']],
    ['السعر 1,250 ريال والوزن 3.5 kg.', ['السعر', '1,250', 'ريال', 'والوزن', '3.5', 'kg', '.']],
    ['-5 % هي النسبة، لا +7 نقاط.', ['5', 'هي', '،', 'لا', '7', 'نقاط', '.']],
    ['في 24/12/2026 الساعة 10:30 صباحا.', ['في', '2026', 'الساعة', '30', 'صباحا', '.']],
    ['اتصل على +966 50 123 4567 الآن؟', ['على', '4567', 'الآن', '؟']],
    ['راسلني على info@example.com اليوم!', ['على', 'info@example.com', 'اليوم', '!']],
    ['قال (نعم) ثم [لا] ثم «Google» معا.', ['(', 'نعم', ')', '[', 'لا', ']', '«', 'Google', '»', 'معا']],
    ['بتاريخ ٢٤/١٢ والنسبة ٥٪؛ والسعر ١٢٥ ريالا', ['بتاريخ', 'والنسبة', '٥', '؛', 'والسعر', '١٢٥', 'ريالا']],
    ['انتهى الفصل (Chapter 3).', ['انتهى', 'الفصل', 'Chapter', '.']],
];

test('names, numbers, dates and brackets stand where one reads them, also after reopening', async ({
    page,
}) => {
    await blank(page);
    await type(page, LINES.map(([line]) => line).join('\n'));
    expect(await spoken(page)).toEqual(LINES.map(([line]) => `rtl: ${line}`));
    const inOrder = async (when: string): Promise<void> => {
        for (const [i, [line, parts]] of LINES.entries()) {
            const boxes = [];
            let from = 0;
            for (const part of parts) {
                boxes.push({ part, ...(await place(page, i, line, part, from)) });
                from = line.indexOf(part, from) + part.length;
            }
            const shown = [...boxes].sort((a, b) => b.left - a.left).map((b) => b.part);
            expect(shown, `${when}: «${line}» from the right`).toEqual(parts);
        }
    };
    await inOrder('typed');
    await sameAfterReopening(page);
    await inOrder('reopened');
});

test('the sign that ends a line is drawn, left of the last letter (#508)', async ({ page }) => {
    await blank(page);
    const lines = ['وصلت إلى مكة.', 'هل وصلت إلى مكة؟', 'برنامج Word.', 'العدد 25؟', 'مكة، جدة؛', 'انتهى...'];
    await type(page, lines.join('\n'));
    for (const [i, line] of lines.entries()) {
        const sign = line.at(-1)!;
        const end = await place(page, i, line, sign, line.length - 1);
        const word = await place(page, i, line, line.slice(0, 3));
        expect(end.right, `«${sign}» of «${line}» stands left of its words`).toBeLessThan(word.left);
        expect((await ink(page, end)).length, `«${sign}» of «${line}» is drawn`).toBeGreaterThan(0);
    }
});

/* Issue #1314: a picture of the page had the words behind an equation thinner. */
test('the words on both sides of an equation are equally black', async ({ page }) => {
    await blank(page);
    const words = ['اب', 'ab'];
    for (const word of words) {
        await type(page, `${word} `);
        await keys(page, 'Alt+Equal');
        await page.keyboard.type('x+y');
        await keys(page, 'Escape');
        await type(page, ` ${word}\n`);
    }
    for (const [n, word] of words.entries()) {
        const text = `${word} \uFFFC ${word}`;
        const black = async (from: number): Promise<number> => {
            const shapes = await ink(page, await place(page, n, text, word, from));
            return shapes.reduce((sum, shape) => sum + shape.black, 0);
        };
        const first = await black(0);
        expect(first, word).toBeGreaterThan(20);
        expect(await black(word.length + 1), word).toBe(first);
    }
});

test('an English paragraph between two Arabic ones: joined at either end, and taken back', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'الأول\nEnglish text\nالثالث');
    await keys(page, 'ArrowUp');
    await press(page, 'Home', 'Left to right');
    const three = ['rtl: الأول', 'ltr: English text', 'rtl: الثالث'];
    expect(await spoken(page)).toEqual(three);

    await keys(page, 'Control+End', 'Home');
    await oneStep(page, () => keys(page, 'Backspace'));
    expect(await spoken(page), 'the Arabic line goes to the end of the English one').toEqual([
        'rtl: الأول',
        'ltr: English textالثالث',
    ]);
    await type(page, 'x');
    expect((await spoken(page))[1], 'the caret is at the seam').toBe('ltr: English textxالثالث');
    await keys(page, 'Control+z', 'Control+z');
    expect(await spoken(page)).toEqual(three);

    await keys(page, 'Control+Home', 'End');
    await oneStep(page, () => keys(page, 'Delete'));
    expect(await spoken(page), 'the English line comes behind the Arabic one').toEqual([
        'rtl: الأولEnglish text',
        'rtl: الثالث',
    ]);
});
