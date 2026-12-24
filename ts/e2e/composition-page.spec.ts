/* Issues #132 and #633 - while a word is composed (an input method, the emoji
 * panel, dictation, a phone's keyboard) the page is the page with that word in
 * it: what stands in the paragraph stays, what the word takes the place of is
 * gone, and the caret is behind the word.
 *
 * Composed through Chrome's own input method (`Input.imeSetComposition`), so the
 * text input gets the events a user's gets. Headless Chrome composites no canvas:
 * what is painted is read in the worker (`probePageInk`, `probePagePixels`). */
import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { openFile } from './helpers/files';
import { docxPackage, pictureRun, png, REL, sectPr } from './helpers/picture-docx';

const p = (inner: string): string => `<w:p>${inner}</w:p>`;
const t = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;

const FILE = {
    name: 'composing.docx',
    mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    buffer: Buffer.from(
        docxPackage({
            body:
                p(`${t('Some text ')}${pictureRun('rId5')}${t(' beside a picture')}`) +
                p(t('The second paragraph')) +
                p(t('The third paragraph')) +
                p(t('The last one')) +
                sectPr(1440),
            docRels: [['rId5', `${REL}image`, 'media/image1.png']],
            media: [['word/media/image1.png', png(64, 32, [32, 176, 64])]],
        }),
    ),
};

/** The system's input method. */
async function inputMethod(page: Page) {
    const cdp = await page.context().newCDPSession(page);
    const composing = async (text: string): Promise<void> => {
        const end = text.length;
        await cdp.send('Input.imeSetComposition', { text, selectionStart: end, selectionEnd: end });
        await settle(page);
    };
    return {
        composing,
        commit: async (text: string): Promise<void> => {
            await cdp.send('Input.insertText', { text });
            await settle(page);
        },
        giveUp: () => composing(''),
    };
}

/** How many pixels of the first page are painted. */
async function ink(page: Page): Promise<number> {
    const all = await page.evaluate(() => (window as any).__engineClient.probePageInk());
    return all[0] as number;
}

/** A part of the page row by row: how dark each point is on white paper (0 to
 *  765). Not how many are painted: a run on bare paper leaves the ground of its
 *  soft edges to the page, one that touches a picture is mixed with it. */
async function dark(page: Page, part: [number, number, number, number]): Promise<number[][]> {
    return page.evaluate(async ([left, top, width, height]) => {
        const points = Array.from({ length: width * height }, (_, i) => ({
            x: left + (i % width),
            y: top + Math.floor(i / width),
        }));
        const pixels: Array<[number, number, number, number]> = await (
            window as any
        ).__engineClient.probePagePixels(0, points);
        const dark = pixels.map(([r, g, b, a]) => Math.round(((765 - r - g - b) * a) / 255));
        return Array.from({ length: height }, (_, y) => dark.slice(y * width, (y + 1) * width));
    }, part);
}

const firstLine = (page: Page): Promise<number[][]> => dark(page, [90, 128, 260, 22]);

/** All that is on the first line, its picture too. */
async function onFirstLine(page: Page): Promise<number> {
    return (await dark(page, [90, 90, 600, 64])).flat().reduce((sum, v) => sum + v, 0);
}

/** In how many points each row differs, rows without a difference left out. */
function differences(one: number[][], other: number[][]): number[] {
    const points = one.map((row, y) => row.filter((v, x) => Math.abs(v - other[y]![x]!) > 24).length);
    return points.filter((n) => n > 0);
}

async function leftOf(page: Page, selector: string): Promise<number> {
    const box = await page.locator(selector).first().boundingBox();
    if (!box) throw new Error(`${selector} is not on the page`);
    return box.x;
}
const caret = (page: Page) => leftOf(page, '.caret');
const textInput = (page: Page) => leftOf(page, 'textarea[data-nge-hidden-input]');

/** The caret in front of `text` in the first paragraph, every face the file
 *  asks for being there: one that comes later draws other letters. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await openFile(page, FILE);
    await page.evaluate(() => (window as any).__fontRegistry.settled());
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 'Some '.length; i++) await page.keyboard.press('ArrowRight');
    await settle(page);
}

test('a picture beside the word stays, and the commit moves nothing', async ({ page }) => {
    await start(page);
    const ime = await inputMethod(page);
    const before = await ink(page);
    const line = await onFirstLine(page);
    const at = await caret(page);

    await ime.composing('wo');
    await ime.composing('words');
    /* 765 is one black point: five letters are more than sixty of them. */
    const came = (await onFirstLine(page)) - line;
    expect(came, 'the word came to what was there').toBeGreaterThan(60 * 765);
    const composing = await firstLine(page);
    const behind = await caret(page);
    expect(behind, 'the caret goes along behind the word').toBeGreaterThan(at + 15);
    expect(Math.abs((await textInput(page)) - at), 'the input method’s place').toBeLessThan(2);
    const mirror = page.locator('.a11y-mirror');
    await expect(mirror, 'no text of the document yet').not.toContainText('words');

    await ime.commit('words');
    await expect(mirror).toContainText('Some wordstext');
    const after = await ink(page);
    expect((await onFirstLine(page)) - line).toBeGreaterThan(60 * 765);
    const goes = differences(composing, await firstLine(page));
    expect(goes.length, 'the line under the word goes, nothing else').toBeGreaterThan(0);
    expect(goes.length).toBeLessThan(3);
    expect(Math.min(...goes), 'under all of the word').toBeGreaterThan(30);
    expect(Math.abs((await caret(page)) - behind)).toBeLessThan(1);

    /* What is given up leaves the page and the caret as they were. */
    await ime.composing('more');
    expect(await caret(page)).toBeGreaterThan(behind + 10);
    await ime.giveUp();
    expect(Math.abs((await caret(page)) - behind)).toBeLessThan(1);
    expect(await ink(page)).toBe(after);

    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await ink(page), 'one step back').toBe(before);
});

test('a selection over several paragraphs is off the page as soon as one composes', async ({
    page,
}) => {
    await start(page);
    const ime = await inputMethod(page);
    const before = await ink(page);
    const text = await documentText(page);
    /* From behind "Some " to behind "The t" of the third paragraph. */
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 'Some '.length; i++) await page.keyboard.press('ArrowRight');
    const from = await settle(page).then(() => caret(page));
    await page.keyboard.down('Shift');
    for (let i = 0; i < 2; i++) await page.keyboard.press('Control+ArrowDown');
    for (let i = 0; i < 'The t'.length; i++) await page.keyboard.press('ArrowRight');
    await page.keyboard.up('Shift');
    await settle(page);
    const highlight = page.locator('.selection-rect');
    await expect(highlight).not.toHaveCount(0);

    await ime.composing('x');
    await expect(highlight).toHaveCount(0);
    expect(await ink(page), 'the picture and two paragraphs are gone').toBeLessThan(before * 0.6);
    const behind = await caret(page);
    expect(behind).toBeGreaterThan(from + 2);
    expect(behind).toBeLessThan(from + 20);
    await expect(page.locator('.a11y-mirror')).toContainText('The second paragraph');

    await ime.giveUp();
    await expect(highlight).not.toHaveCount(0);
    expect(await ink(page), 'all of it is back').toBe(before);

    await ime.composing('x');
    const composing = await ink(page);
    await ime.commit('x');
    expect(composing - (await ink(page)), 'only the line under it goes').toBeLessThan(60);
    expect(Math.abs((await caret(page)) - behind)).toBeLessThan(1);
    await page.keyboard.type('y');
    expect(await documentText(page)).toBe('Some xyhird paragraph\nThe last one');
    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    expect(await documentText(page), 'the letter, then the word').toBe(text);
});
