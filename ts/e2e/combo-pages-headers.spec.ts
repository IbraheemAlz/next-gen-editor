import { expect, test, type Page } from '@playwright/test';
import {
    book,
    caretAt,
    clickPage,
    keys,
    lines,
    oneStep,
    pageField,
    pages,
    para,
    sameAfterReopening,
    start,
    type,
} from './helpers/combo-pages';
import { openTab, ribbonTool, settle } from './helpers/editor';

/* Headers, footers and page numbers inside something else: a first page of its
 * own, odd and even pages, several sections, a landscape page, undo. Real
 * clicks and keys; what is checked is every page as it is printed and the
 * saved file. */

test.use({ viewport: { width: 1500, height: 1300 } });

/** The first and the last line of every page: what stands in its header and
 *  footer, or the body's lines where it has none. */
const rims = async (page: Page): Promise<string[]> =>
    (await pages(page)).map((p) => {
        const all = p.split('|');
        return `${all[0]} ... ${all.at(-1)}`;
    });

const PAGE_2 = '<w:pageBreakBefore/>';
const band = (page: Page) => page.locator('.story-band');
/** A double-click into the header (or footer) of page `n`, from 0. */
const enter = (page: Page, n: number, area: 'header' | 'footer' = 'header') =>
    clickPage(page, n, 400, area === 'header' ? 60 : 1000, { double: true });

async function tick(page: Page, name: 'Different first page' | 'Different odd & even') {
    await openTab(page, 'Header & Footer');
    await page.locator('label.nge-hf__check', { hasText: name }).click();
    await settle(page);
}

async function pageNumber(page: Page, place: string): Promise<void> {
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: /^Page Numbers/ }).first().click();
    await page.getByRole('menu').getByRole('menuitem', { name: place }).click();
    await settle(page);
}

test('page setup is open in a header, and a closed button says what to close first (#1113)', async ({
    page,
}) => {
    await start(page, book([{ body: para('one'), headers: { default: 'Head' } }]));
    const SETUP = ['Margins', 'Orientation', 'Size', 'Columns', 'Line Numbers', 'Page setup'];
    const OPEN = /^(?!Close)/;
    const says = async (names: string[], words: string | RegExp) => {
        for (const name of names) {
            const button = await ribbonTool(page, 'Layout', name);
            await expect(button, name).toHaveAttribute('title', words);
            await expect(button, name).toBeEnabled({ enabled: words === OPEN });
        }
    };
    await enter(page, 0);
    await expect(band(page)).toHaveCount(1);
    await says(SETUP, OPEN);
    /* In a header a page and a column break end a line (#1302), in a note they
     * are closed; a section begins in the body alone. */
    const breaksSay = async (pageOrColumn: string | RegExp, section: string) => {
        await (await ribbonTool(page, 'Layout', 'Insert break')).click();
        const row = (name: string) => page.getByRole('menuitem', { name });
        for (const [name, words] of [
            ['Page Break', pageOrColumn],
            ['Column Break', pageOrColumn],
            ['Section Break (Next Page)', section],
        ] as const) {
            await expect(row(name), name).toHaveAttribute('title', words);
            await expect(row(name), name).toBeEnabled({ enabled: words === OPEN });
        }
        await expect(row('Text Wrapping Break')).toBeEnabled();
        await page.keyboard.press('Escape');
        await expect(row('Text Wrapping Break')).toHaveCount(0);
    };
    await breaksSay(OPEN, 'Close the header or footer first');
    /* One for the box a group's "…" opened, one for the header. */
    await keys(page, 'Escape', 'Escape');
    await expect(band(page)).toHaveCount(0);
    await says([...SETUP, 'Insert break'], OPEN);
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await says(SETUP, 'Close the note first');
    await breaksSay('Close the note first', 'Close the note first');
});

test('an open footer shows every page its own number, a PDF made meanwhile too (#1106)', async ({
    page,
}) => {
    const foot = `<w:p><w:r><w:t xml:space="preserve">Page </w:t></w:r>${pageField()}</w:p>`;
    await start(
        page,
        book([{ body: para('one') + para('two', PAGE_2), footers: { default: foot } }]),
    );
    await enter(page, 1, 'footer');
    expect(await pages(page)).toEqual(['one|Page 1', 'two|Page 2']);
    await keys(page, 'End');
    await type(page, '.');
    expect(await pages(page)).toEqual(['one|Page 1.', 'two|Page 2.']);
});

test('Different first page in an open header is one undo step (#1118)', async ({ page }) => {
    await start(
        page,
        book([{ body: para('one') + para('two', PAGE_2), headers: { default: 'Head' } }]),
    );
    await enter(page, 0);
    await oneStep(page, () => tick(page, 'Different first page'), 'a first page of its own');
    expect((await caretAt(page))!.page).toBe(0);
});

test('a first page of its own: its header and number come and go with the box', async ({ page }) => {
    await start(page, book([{ body: lines('body', 60), headers: { default: 'Head' } }]));
    await pageNumber(page, 'Footer, center');
    expect(await rims(page)).toEqual(['Head ... 1', 'Head ... 2']);

    await enter(page, 0);
    await tick(page, 'Different first page');
    await type(page, 'First');
    expect(await rims(page)).toEqual(['First ... body 51', 'Head ... 2']);

    await oneStep(page, () => tick(page, 'Different first page'), 'the box unticked');
    expect(await rims(page)).toEqual(['Head ... 1', 'Head ... 2']);
    /* What was typed for the first page was only put away. */
    await tick(page, 'Different first page');
    expect(await rims(page)).toEqual(['First ... body 51', 'Head ... 2']);

    /* A number put in from page 1 goes to page 1 alone. */
    await keys(page, 'Escape', 'Control+Home');
    await oneStep(page, () => pageNumber(page, 'Footer, center'), 'its number');
    expect(await rims(page)).toEqual(['First ... 1', 'Head ... 2']);
    await sameAfterReopening(page);
});

test('odd and even pages: page 2 gets a header and a number of its own', async ({ page }) => {
    await start(page, book([{ body: lines('body', 110), headers: { default: 'Head' } }]));
    await pageNumber(page, 'Footer, right');
    await enter(page, 1);
    await tick(page, 'Different odd & even');
    expect((await caretAt(page))!.page, 'the caret stays on page 2').toBe(1);
    await type(page, 'Even');
    expect(await rims(page)).toEqual(['Head ... 1', 'Even ... body 102', 'Head ... 3']);
    await keys(page, 'Escape');
    await oneStep(page, () => pageNumber(page, 'Footer, left'), 'the number of the even pages');
    expect(await rims(page)).toEqual(['Head ... 1', 'Even ... 2', 'Head ... 3']);
    await sameAfterReopening(page);
});

test('a header cut loose from the section before and linked to it again', async ({ page }) => {
    await start(
        page,
        book([
            { body: para('one'), headers: { default: 'Head' } },
            { landscape: true, body: para('two') },
            { body: para('three') },
        ]),
    );
    await enter(page, 1);
    const link = async () => {
        await (await ribbonTool(page, 'Header & Footer', 'Link to previous section')).click();
        await settle(page);
    };
    await oneStep(page, link, 'cut loose');
    await keys(page, 'End');
    await type(page, ' two');
    /* Section 3 goes on with the section before it. */
    expect(await pages(page)).toEqual(['Head|one', 'Head two|two', 'Head two|three']);
    await oneStep(page, link, 'linked again');
    expect(await pages(page)).toEqual(['Head|one', 'Head|two', 'Head|three']);
    await keys(page, 'Control+z');
    await keys(page, 'Escape');
    expect(await pages(page)).toEqual(['Head|one', 'Head two|two', 'Head two|three']);
    await sameAfterReopening(page);
});

test('undo goes back over the body, a header and the body again', async ({ page }) => {
    await start(
        page,
        book([
            { body: para('one'), headers: { default: 'H1' } },
            { landscape: true, body: para('two'), headers: { default: 'H2' } },
        ]),
    );
    await keys(page, 'End');
    await type(page, ' body');
    await enter(page, 1);
    await keys(page, 'End');
    await type(page, ' head');
    await keys(page, 'Escape', 'Control+End');
    await type(page, ' tail');
    const steps = [
        ['H1|one', 'H2|two'],
        ['H1|one body', 'H2|two'],
        ['H1|one body', 'H2 head|two'],
        ['H1|one body', 'H2 head|two tail'],
    ];
    expect(await pages(page)).toEqual(steps[3]);
    for (const n of [2, 1, 0]) {
        await keys(page, 'Control+z');
        expect(await pages(page), `${n} steps left`).toEqual(steps[n]);
    }
    for (const n of [1, 2, 3]) {
        await keys(page, 'Control+y');
        expect(await pages(page), `step ${n} again`).toEqual(steps[n]);
    }
    /* The next letter goes where the last step was made. */
    await type(page, '!');
    expect(await pages(page)).toEqual(['H1|one body', 'H2 head|two tail!']);
});
