import { expect, test, type Page } from '@playwright/test';
import {
    book,
    clickPage,
    heading,
    keys,
    lines,
    oneStep,
    pages,
    para,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo-pages';
import { ribbonTool, settle } from './helpers/editor';

/* Issue #1317 - the chapter's title at the top of every page. Real clicks and
 * keys; what is checked is every page as it is printed and the saved file. */

test.use({ viewport: { width: 1500, height: 1300 } });

/** A field as Word stores it: with one text for all pages. */
const field = (code: string, stored: string): string =>
    `<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> ${code} </w:instrText></w:r>` +
    `<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>${stored}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>`;

const PAGE = '<w:pageBreakBefore/>';
const chapter = (text: string): string => para(text, `<w:pStyle w:val="Heading1"/>${PAGE}`);

/** Four pages: the chapter One, a page without a title, the chapters Two and
 *  Three on one page, the rest of Three. */
const BODY =
    heading('One') +
    para('a') +
    para('b', PAGE) +
    chapter('Two') +
    para('c') +
    heading('Three') +
    para('d', PAGE);

const tops = async (page: Page): Promise<string[]> =>
    (await pages(page)).map((p) => p.split('|')[0]!);

/** The header's line of every page as the screen shows it, in dark and light
 *  dots. `tops` reads a print, which is laid out by itself: on the screen every
 *  page could name the same chapter and the print be right (issue #1337). */
async function painted(page: Page): Promise<string[]> {
    const out: string[] = [];
    for (const card of await page.locator('.editor-page').all()) {
        await card.scrollIntoViewIfNeeded();
        await settle(page);
        out.push(
            await card.evaluate(async (el) => {
                const points = Array.from({ length: 100 * 20 }, (_, i) => ({
                    x: 96 + (i % 100),
                    y: 48 + Math.floor(i / 100),
                }));
                const n = Number((el as HTMLElement).dataset.pageIndex);
                const dots: Array<number[] | null> = await (
                    window as any
                ).__engineClient.probePagePixels(n, points);
                return dots.map((px) => (px && px[3]! > 0 && px[0]! < 128 ? '#' : ' ')).join('');
            }),
        );
    }
    return out;
}

/** Of every page the first one whose header looks the same. */
const alike = async (page: Page): Promise<number[]> => {
    const heads = await painted(page);
    return heads.map((head) => heads.indexOf(head));
};

async function insertTitle(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Insert', 'Field')).click();
    await page.getByRole('menuitem', { name: /^Chapter Title/ }).click();
    await settle(page);
}

test('every page of a book from Word names its own chapter', async ({ page }) => {
    const first = field('STYLEREF "heading 1"', 'One');
    const last = field('STYLEREF 1 \\l', 'One');
    const head = `<w:p>${first}<w:r><w:t xml:space="preserve"> - </w:t></w:r>${last}</w:p>`;
    await start(page, book([{ body: BODY, headers: { default: head } }]));
    expect(await pages(page)).toEqual([
        'One - One|One|a',
        'One - One|b',
        'Two - Three|Two|c|Three',
        'Three - Three|d',
    ]);

    /* The title is typed on: every page that names it does so at once. */
    await keys(page, 'Control+Home', 'End');
    await oneStep(page, () => type(page, '!'), 'a longer title');
    expect(await tops(page)).toEqual([
        'One! - One!',
        'One! - One!',
        'Two - Three',
        'Three - Three',
    ]);

    /* A page more in front: the titles go with their pages. */
    await keys(page, 'End', 'Enter', 'Control+Enter');
    expect(await tops(page)).toEqual([
        'One! - One!',
        'One! - One!',
        'One! - One!',
        'Two - Three',
        'Three - Three',
    ]);
    await sameAfterReopening(page);
});

test('Insert > Field > Chapter Title in a header, no file from Word needed', async ({ page }) => {
    await start(page, book([{ body: BODY }]));
    await clickPage(page, 1, 400, 60, { double: true });
    await expect(page.locator('.story-band')).toHaveCount(1);
    await oneStep(page, () => insertTitle(page), 'the field');
    /* While the header is still open. */
    expect(await tops(page)).toEqual(['One', 'One', 'Two', 'Three']);
    await expect.poll(() => alike(page), 'on the screen').toEqual([0, 0, 2, 3]);
    await type(page, ' /');
    await keys(page, 'Escape');
    expect(await tops(page)).toEqual(['One /', 'One /', 'Two /', 'Three /']);
    await expect.poll(() => alike(page), 'two letters more').toEqual([0, 0, 2, 3]);

    const before = await painted(page);
    await sameAfterReopening(page);
    await expect.poll(() => painted(page), 'as a file that is opened').toEqual(before);
    /* In the text it says the title it is under. */
    await keys(page, 'Control+End');
    await type(page, ' in ');
    await insertTitle(page);
    expect((await pages(page))[3]).toBe('Three /|d in Three');
});

test('a chapter that runs over many pages, and one that comes later', async ({ page }) => {
    const body = lines('front', 60) + chapter('Late') + lines('text', 60);
    const head = `<w:p>${field('STYLEREF 1', 'x')}</w:p>`;
    await start(page, book([{ body, headers: { default: head } }]));
    /* In front of the first title the next one counts, as in Word. */
    const all = await tops(page);
    expect(all.length).toBeGreaterThan(3);
    expect(new Set(all)).toEqual(new Set(['Late']));
});
