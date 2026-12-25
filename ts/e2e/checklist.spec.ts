import { expect, test, type Locator, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { count, savedXml } from './helpers/clipboard';
import { crash } from './helpers/event-log';
import { documentXml, storedDocx } from './helpers/docx';
import { newDocument, saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { block, caretRectsAt, openDocx, type Rect } from './helpers/tables';

/* Issue #1226 - a file with a checklist of Word for the web: a bulleted list
 * whose sign is an empty box, a ticked item struck through. It shows its ticks,
 * says them, and goes on as in Word. What a tick is: `crates/engine`. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** What a screen reader is told in front of every item. */
const boxes = (page: Page): Locator => page.locator('.a11y-mirror .a11y-marker');
const [DONE, OPEN] = ['checked ', 'not checked '];
const STRUCK = /<w:strike\/>|<w:strike w:val="(?:1|true)"\/>/;

/* The parts of a file Word for the web wrote for two items, the first ticked. */
const LEVELS = Array.from(
    { length: 9 },
    (_, i) =>
        `<w:lvl w:ilvl="${i}"><w:start w:val="1"/><w:numFmt w:val="bullet"/>` +
        `<w:lvlText w:val="\uF0A8"/><w:lvlJc w:val="left"/>` +
        `<w:pPr><w:ind w:left="${720 * (i + 1)}" w:hanging="360"/></w:pPr>` +
        `<w:rPr><w:rFonts w:ascii="Wingdings" w:hAnsi="Wingdings" w:hint="default"/></w:rPr></w:lvl>`,
).join('');
const W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
const NUMBERING =
    `<w:numbering ${W}><w:abstractNum w:abstractNumId="0">` +
    `<w:multiLevelType w:val="hybridMultilevel"/>${LEVELS}</w:abstractNum>` +
    `<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>`;
const item = (text: string, done: boolean): string => {
    const look = done ? '<w:rPr><w:strike w:val="1"/></w:rPr>' : '';
    const bidi = /[\u0600-\u06FF]/.test(text) ? '<w:bidi/>' : '';
    return (
        `<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>${bidi}${look}</w:pPr>` +
        `<w:r>${look}<w:t>${text}</w:t></w:r></w:p>`
    );
};

async function openWords(page: Page, first = 'First', second = 'Second'): Promise<void> {
    const body = item(first, true) + item(second, false);
    const docx = storedDocx(documentXml(body), undefined, undefined, { numbering: NUMBERING });
    await openDocx(page, 'checklist.docx', docx);
    await expect(boxes(page)).toHaveText([DONE, OPEN]);
}

for (const [language, first, second] of [
    ['English', 'First', 'Second'],
    ['Arabic', 'شراء الخبز', 'كتابة الرسالة'],
] as const) {
    test(`a file shows its ticks, and an item typed behind one has none: ${language}`, async ({
        page,
    }) => {
        test.setTimeout(120_000);
        await boot(page);
        await openWords(page, first, second);
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+Home');
        await page.keyboard.press('End');
        await page.keyboard.press('Enter');
        await expect(boxes(page)).toHaveText([DONE, OPEN, OPEN]);
        await page.keyboard.type('new');
        await expect(boxes(page)).toHaveText([DONE, OPEN, OPEN]);
        /* The run and the mark of the first item. */
        expect(count(await savedXml(page), STRUCK)).toBe(2);
        await crash(page);
        await expect(boxes(page)).toHaveText([DONE, OPEN, OPEN]);
        const saved = await saveFile(page);
        await newDocument(page);
        await openDocx(page, 'again.docx', saved);
        await expect(boxes(page)).toHaveText([DONE, OPEN, OPEN]);
    });
}

/** The darkest of the letters between two carets. */
async function ink(page: Page, from: Rect, to: Rect): Promise<number> {
    const points: Array<{ x: number; y: number }> = [];
    for (let y = Math.floor(from.y); y < from.y + from.h; y++) {
        for (let x = Math.ceil(from.x); x < to.x; x++) points.push({ x, y });
    }
    const colours = await pixels(page, points);
    /* The edge of a letter is a thin film of its colour over the white page. */
    const seen = colours.map((c) => (c === null ? 255 : 255 - ((255 - c[0]) * c[3]) / 255));
    return Math.round(Math.min(...seen));
}

test('a ticked item stands back on the screen', async ({ page }) => {
    await boot(page);
    await openWords(page);
    const place = (i: number, offset: number) => ({ steps: block(i), offset });
    const places = [place(0, 0), place(0, 5), place(1, 0), place(1, 6)];
    const [a, b, c, d] = (await caretRectsAt(page, places)) as [Rect, Rect, Rect, Rect];
    await expect.poll(() => ink(page, c, d)).toBeLessThan(30);
    /* Black at seven tenths of its strength. */
    await expect.poll(() => ink(page, a, b)).toBe(77);
});
