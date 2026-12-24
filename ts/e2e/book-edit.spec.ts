import { expect, test, type Page } from '@playwright/test';
import { count } from './helpers/clipboard';
import { readZipEntry } from './helpers/docx';
import { settle } from './helpers/editor';
import { saveFile } from './helpers/files';
import { replyTo } from './helpers/replies';
import {
    difference,
    goBehind,
    headings,
    LONG,
    openBook,
    paragraphs,
} from './helpers/book-page';

/* Writing in a book of 300 pages: what is done in one place happens there, what
 * is counted behind it follows, and nothing else is lost or moved. */

const body = async (page: Page): Promise<string> =>
    readZipEntry(await saveFile(page), 'word/document.xml');

/** The chapters in their order, with their numbers. */
const chapters = async (page: Page) =>
    (await headings(page)).filter((h) => h.level === 1 && h.number !== '');

test('a word typed in the text, in a list, in a long table and in a header stands there alone', async ({
    page,
}) => {
    const { facts, source, bytes } = await openBook(page);
    const places = [facts.places[0]!, facts.places[7]!, facts.places[11]!, facts.inLongList];
    /* The table of 400 rows last: its rows are the longest way back. */
    places.push(facts.inLongTable);
    for (const [n, place] of places.entries()) {
        await goBehind(page, place);
        await page.keyboard.type(` typed${n}`);
        await settle(page);
        const caret = await page.locator('.caret').first().boundingBox();
        const view = (await page.locator('.editor-viewport').boundingBox())!;
        expect(caret, `the caret is on the page behind ${place}`).not.toBeNull();
        expect(caret!.y).toBeGreaterThanOrEqual(view.y);
        expect(caret!.y + caret!.height).toBeLessThanOrEqual(view.y + view.height);
    }
    await page.evaluate(async () => {
        const d = (window as any).__dispatch;
        await d({ type: 'ENTER_HEADER_FOOTER', page: 199, area: 'Header' });
        (document.querySelector('textarea[data-nge-hidden-input]') as HTMLElement).focus();
    });
    await page.keyboard.type('typed above ');
    await settle(page);

    const saved = await saveFile(page);
    const expected = paragraphs(source).map((line) => {
        const n = places.findIndex((place) => line.includes(place));
        return n < 0 ? line : line.replace(places[n]!, `${places[n]!} typed${n}`);
    });
    const after = paragraphs(readZipEntry(saved, 'word/document.xml'));
    expect(difference(after, expected)).toBeUndefined();
    /* One of the two headers, the notes as they were. */
    const headers = ['header1', 'header2'].map((h) => readZipEntry(saved, `word/${h}.xml`));
    expect(headers.map((xml) => count(xml, 'typed above')).sort()).toEqual([0, 1]);
    expect(
        readZipEntry(saved, 'word/footnotes.xml') === readZipEntry(bytes, 'word/footnotes.xml'),
    ).toBe(true);
});

test('a new chapter in the middle moves the numbers behind it, and Undo moves them back', async ({
    page,
}) => {
    const { facts } = await openBook(page);
    const before = await headings(page);
    await goBehind(page, facts.places[1]!);
    await page.keyboard.press('Control+Alt+Digit1');
    await settle(page);

    const after = await headings(page);
    const at = after.findIndex((h, i) => h.text !== before[i]?.text);
    expect(after[at]?.text).toContain(facts.places[1]!);
    expect(after[at]?.number).toBe('3');
    /* Behind it each chapter is one further, the others are what they were. */
    const next = before.slice(at).map(({ number, text }) => {
        const [chapter, ...rest] = number.split('.');
        return `${chapter === '2' ? '3' : chapter === '' ? '' : Number(chapter) + 1}${rest.map((r) => `.${r}`).join('')} ${text}`;
    });
    const seen = after.slice(at + 1).map((h) => `${h.number} ${h.text}`);
    const third = before.slice(at).findIndex((h) => h.number.startsWith('3'));
    expect(seen.slice(third)).toEqual(next.slice(third));
    expect(after.slice(0, at)).toEqual(before.slice(0, at));

    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await headings(page)).toEqual(before);
});

test('a chapter cut and pasted two chapters further is there whole', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const { source } = await openBook(page);
    const before = await chapters(page);
    /** From the heading of one chapter to the heading of another. */
    const select = (from: number, to: number) =>
        page.evaluate(
            async ([from, to]) => {
                const d = (window as any).__dispatch;
                const { headings } = await d({ type: 'GET_DOCUMENT_OUTLINE' });
                const ones = headings.filter((h: any) => h.level === 1 && h.number);
                const [start, end] = [from, to].map((n) => ({ path: ones[n!].path, offset: 0 }));
                await d({ type: 'SET_SELECTION', range: { start, end }, caret: end });
                (document.querySelector('textarea[data-nge-hidden-input]') as HTMLElement).focus();
            },
            [from, to],
        );
    await select(2, 3);
    /* The clipboard first, then the engine deletes what is on it. */
    await replyTo(page, ['DELETE_AT_CARET'], () => page.keyboard.press('Control+x'));
    expect((await chapters(page)).map((h) => h.text)).toEqual(
        before.filter((_, i) => i !== 2).map((h) => h.text),
    );
    await select(4, 4);
    await replyTo(page, ['PASTE_HTML'], () => page.keyboard.press('Control+v'));

    const order = [0, 1, 3, 4, 2, 5, 6, 7, 8, 9, 10, 11];
    const now = await chapters(page);
    expect(now.map((h) => h.text)).toEqual(order.map((i) => before[i]!.text));
    expect(now.map((h) => h.number)).toEqual(before.map((h) => h.number));
    /* The same paragraphs, pictures, tables and notes, in another order. */
    const xml = await body(page);
    expect(difference(paragraphs(xml).sort(), paragraphs(source).sort())).toBeUndefined();
    for (const what of ['<w:drawing>', '<w:tbl>', '<w:footnoteReference ', '<w:hyperlink ']) {
        expect(count(xml, what), what).toBe(count(source, what));
    }

    await page.keyboard.press('Control+z');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(difference(paragraphs(await body(page)), paragraphs(source))).toBeUndefined();
});

test('Replace All reaches each of 2,000 places, and Undo brings every one back', async ({ page }) => {
    const { facts, source } = await openBook(page);
    await page.keyboard.press('Control+f');
    const box = page.getByRole('textbox', { name: 'Search in document' });
    await expect(box).toBeFocused();
    await page.keyboard.type(facts.word);
    const pane = page.getByRole('complementary', { name: 'Navigation' });
    await expect(pane).toContainText('of 2,000', LONG);

    await page.keyboard.press('Control+h');
    await page.getByRole('textbox', { name: 'Replace with' }).fill('seaport');
    await pane.getByRole('button', { name: /Replace all/i }).click();
    await expect(pane).toContainText('in 2,000 places', LONG);
    const any = new RegExp(facts.word, 'gi');
    const expected = paragraphs(source).map((line) => line.replace(any, 'seaport'));
    expect(difference(paragraphs(await body(page)), expected)).toBeUndefined();

    await page.keyboard.press('Escape');
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(difference(paragraphs(await body(page)), paragraphs(source))).toBeUndefined();
});
