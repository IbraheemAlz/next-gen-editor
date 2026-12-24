import { expect, test, type Page } from '@playwright/test';
import {
    book,
    caretAt,
    choose,
    documentXmlOf,
    grid,
    heading,
    keys,
    lines,
    look,
    note,
    oneStep,
    pages,
    para,
    picture,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo-pages';
import { ribbonTool, settle, viewAtRest, viewportScroll } from './helpers/editor';
import { outline } from './helpers/outline';
import { applyPageSetup, openPageSetup } from './helpers/page-setup';
import { decideAll, setTracking } from './helpers/review';

/* Paper, breaks and sections inside something else: a long document, review
 * mode, right-to-left lists, pages of different sizes, everything selected.
 * Real clicks and keys. */

test.use({ viewport: { width: 1500, height: 1300 } });

const SECTION_BREAK = 'Section Break (Next Page)';
/** Is the whole caret in the window? */
const caretSeen = async (page: Page): Promise<boolean> => {
    await settle(page);
    return page.evaluate(() => {
        const caret = document.querySelector('.editor-page .caret')?.getBoundingClientRect();
        const view = document.querySelector('.editor-viewport')!.getBoundingClientRect();
        return caret !== undefined && caret.top >= view.top && caret.bottom <= view.bottom;
    });
};
/** Paper and margins of every section: `15840x12240 720/720/720/720`. */
const papers = (xml: string): string[] =>
    [...xml.matchAll(/<w:pgSz w:w="(\d+)" w:h="(\d+)"[^>]*>(<w:pgMar [^>]*>)/g)].map(
        ([, w, h, margins]) =>
            `${w}x${h} ${['top', 'right', 'bottom', 'left']
                .map((side) => new RegExp(`w:${side}="(-?\\d+)"`).exec(margins!)![1])
                .join('/')}`,
    );
const PORTRAIT = '12240x15840 1440/1440/1440/1440';

test('the line one works on stays in the window when the paper changes, page 15 of 20 (#1112)', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await start(page, book([{ body: lines('line', 1000) }]));
    await page.getByRole('button', { name: /Go to page$/ }).click();
    await page.getByRole('dialog', { name: 'Go to page' }).getByRole('textbox').fill('15');
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await caretAt(page))?.page).toBe(14);
    for (let i = 0; i < 20; i++) await page.keyboard.press('ArrowDown');
    const seenAfter = (what: string) =>
        expect
            .poll(() => caretSeen(page), { message: `${what}: the caret is in the window` })
            .toBe(true);
    const change = async (button: string, item: string | RegExp) => {
        await choose(page, 'Layout', button, item);
        await seenAfter(button);
    };
    await change('Orientation', 'Landscape');
    await change('Margins', /^Narrow/);
    await change('Size', /^A5/);
    await change('Columns', /^Two/);
    /* As wide as the window: the zoom follows the new paper. */
    await choose(page, 'View', 'Zoom', /Page Width/i);
    await change('Orientation', 'Portrait');
    await change('Orientation', 'Landscape');
    /* The dialog, which changes several of them at once. */
    const dialog = await openPageSetup(page);
    await dialog.getByRole('radio', { name: 'Portrait' }).click();
    await dialog.getByLabel('Top', { exact: true }).fill('3');
    await applyPageSetup(page);
    await seenAfter('Page Setup');
    /* Somebody who looks at another page stays there. */
    const card = (await page.locator('.editor-viewport').boundingBox())!;
    await page.mouse.move(card.x + 700, card.y + 500);
    await page.mouse.wheel(0, -6000);
    await settle(page);
    const { scrollTop } = await viewportScroll(page);
    await choose(page, 'Layout', 'Columns', /^One/);
    await settle(page);
    expect((await viewportScroll(page)).scrollTop).toBe(scrollTop);
});

test('the ruler stands over the page one works on: a tab clicked in it is where one clicked (#1140)', async ({
    page,
}) => {
    await start(
        page,
        book([
            { body: para('one') },
            { landscape: true, body: para('wide') },
            { landscape: true, margin: 720, body: para('عريض') },
        ]),
    );
    const left = async (selector: string) => {
        await viewAtRest(page);
        return (await page.locator(selector).boundingBox())!.x;
    };
    /* `way`: the text runs to the right (1) or to the left (-1), where the bar
     * of the caret ends at its place (#1233). */
    const place = async (way: 1 | -1) => {
        await viewAtRest(page);
        const bar = (await page.locator('.editor-page .caret').boundingBox())!;
        return way === 1 ? bar.x : bar.x + bar.width;
    };
    const clickedTab = async (what: string, way: 1 | -1) => {
        await keys(page, 'Home');
        const from = await place(way);
        const ruler = (await page.locator('.nge-ruler__strip').boundingBox())!;
        await page.mouse.click(from + way * 150, ruler.y + ruler.height / 2);
        await keys(page, 'Tab');
        const went = way * ((await place(way)) - from);
        expect(Math.abs(went - 150), `${what}: the tab went ${went} px`).toBeLessThan(2);
    };
    await clickedTab('portrait', 1);
    await keys(page, 'ArrowDown');
    await clickedTab('landscape', 1);
    await keys(page, 'ArrowDown');
    await clickedTab('landscape, right to left', -1);
    /* The paper changes under the ruler. */
    await keys(page, 'Control+z', 'Control+z');
    await choose(page, 'Layout', 'Orientation', 'Portrait');
    await clickedTab('turned upright', -1);
    await keys(page, 'Control+z', 'Control+z', 'Control+z');
    /* The page is wider than the window, and an Arabic line starts at its
       far side: the zoom keeps it in the window (#1149). */
    await choose(page, 'View', 'Zoom', '200%');
    const window = (await page.locator('.editor-viewport').boundingBox())!;
    expect(await left('.editor-page .caret')).toBeLessThan(window.x + window.width);
    await clickedTab('200 %', -1);
});

test('a section break taken back with Backspace: the page keeps the paper behind it', async ({
    page,
}) => {
    await start(
        page,
        book([
            { body: para('one'), headers: { default: 'H1' } },
            { landscape: true, body: para('two'), headers: { default: 'H2' } },
        ]),
    );
    await keys(page, 'ArrowDown', 'Home');
    await oneStep(page, () => keys(page, 'Backspace'), 'the break');
    /* The paragraph mark that goes was section 1's, and its paper with it. */
    expect(outline(await documentXmlOf(page))).toEqual(['onetwo']);
    expect(await pages(page)).toEqual(['H2|onetwo']);
    expect(papers(await documentXmlOf(page))).toEqual(['15840x12240 1440/1440/1440/1440']);
    await sameAfterReopening(page);
});

test('margins, a turned page and a page break in review mode, all rejected', async ({ page }) => {
    await start(page, book([{ body: para('one') + para('two') }]));
    const before = await look(page);
    await setTracking(page, true);
    await choose(page, 'Layout', 'Margins', /^Narrow/);
    await choose(page, 'Layout', 'Orientation', 'Landscape');
    await keys(page, 'End');
    await oneStep(page, () => keys(page, 'Control+Enter'), 'the page break');
    expect(await pages(page)).toEqual(['one', 'two']);
    const xml = await documentXmlOf(page);
    expect(papers(xml)).toEqual(['15840x12240 720/720/720/720', PORTRAIT]);
    expect(xml.match(/<w:sectPrChange /g)).toHaveLength(1);
    await sameAfterReopening(page);
    await decideAll(page, 'Reject');
    expect(await pages(page)).toEqual(before.pages);
    expect(papers(await documentXmlOf(page))).toEqual([PORTRAIT]);
});

test('everything selected and deleted: one paragraph on the last paper, and undo gives all of it back', async ({
    page,
}) => {
    await start(
        page,
        book(
            [
                {
                    body:
                        para('First') +
                        grid([['cell', 'b']]) +
                        `<w:p><w:r><w:t>noted</w:t></w:r>${note(1)}</w:p>`,
                    headers: { default: 'H1' },
                },
                {
                    landscape: true,
                    body: para('two') + `<w:p>${picture()}</w:p>`,
                    headers: { default: 'H2' },
                },
            ],
            { footnotes: ['the note'], picture: [32, 176, 64] },
        ),
    );
    expect(await pages(page)).toEqual(['H1|First|cell|b|noted1|1 the note', 'H2|two']);
    await keys(page, 'Control+a');
    const after = await oneStep(page, () => keys(page, 'Delete'), 'everything');
    expect(after.pages).toEqual(['H2']);
    expect(papers(after.parts['word/document.xml']!)).toHaveLength(1);
    await type(page, 'New');
    expect(await pages(page)).toEqual(['H2|New']);
    await sameAfterReopening(page);
});

test('Update sets the numbers of a table of contents to the new margin (#1111)', async ({
    page,
}) => {
    await start(
        page,
        book([{ landscape: true, body: para('') + heading('Alpha') + heading('Beta') }]),
    );
    const tabs = async () =>
        [...(await documentXmlOf(page)).matchAll(/<w:tab w:val="right"[^>]*w:pos="(\d+)"/g)].map(
            (m) => Number(m[1]),
        );
    await (await ribbonTool(page, 'References', /Table of Contents/)).click();
    await expect.poll(tabs).toEqual([12_960, 12_960]);
    await choose(page, 'Layout', 'Orientation', 'Portrait');
    await oneStep(page, async () => {
        await (await ribbonTool(page, 'References', /Update/)).click();
        await settle(page);
    });
    expect(await tabs()).toEqual([9360, 9360]);
});
