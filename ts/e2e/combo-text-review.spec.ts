import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import {
    arabic,
    everyWay,
    heading,
    item,
    keys,
    openBody,
    para,
    reopens,
    said,
    table,
    thereAndBack,
    type Act,
} from './helpers/combo';
import { boot, ribbonTool, settle } from './helpers/editor';
import { decideAll, setTracking, showMarkup, step } from './helpers/review';

/* Every test opens its document several times and saves it after each step. */
test.describe.configure({ timeout: 300_000 });

/* Review mode over everything at once: a selection that runs from a heading
 * through a list, a right-to-left line and a table, changes in the body, the
 * header, a note and a cell one after the other, changes of every kind decided
 * one by one, and the same keys on the page that shows no marks. */

const REPORT =
    heading('Annual report') +
    para('The first year was good.') +
    item('Buy') +
    item('Sell') +
    arabic('النتائج جيدة جدا') +
    table(para('in the cell')) +
    para('The last line ends here.');

const openReport = (page: Page): Promise<void> => openBody(page, REPORT);

/** From inside the heading to inside the last line. */
const across = [
    ...['Control+Home', 'Control+ArrowRight', 'Control+Shift+End'],
    ...['Control+Shift+ArrowLeft', 'Control+Shift+ArrowLeft'],
];

const OVER_EVERYTHING: Array<{ what: string; keys: string[]; after: string[] }> = [
    {
        what: 'made bold',
        keys: ['Control+b'],
        after: [
            'P(pStyle=Heading1 rPr(b bCs)): "Annual "<b bCs>"report"',
            'P(rPr(b bCs)): <b bCs>"The first year was good."',
            'P(pStyle=ListParagraph numPr(ilvl=0 numId=2) rPr(b bCs)): <b bCs>"Buy"',
            'P(pStyle=ListParagraph numPr(ilvl=0 numId=2) rPr(b bCs)): <b bCs>"Sell"',
            'P(bidi rPr(b bCs rtl)): <b bCs rtl>"النتائج جيدة جدا"',
            'ROW',
            '  CELL',
            '    P(rPr(b bCs)): <b bCs>"in the cell"',
            '  CELL',
            '    P(rPr(b bCs)): <b bCs>"beside"',
            'P: <b bCs>"The last line ends "<>"here."',
        ],
    },
    { what: 'deleted', keys: ['Backspace'], after: ['P(pStyle=Heading1): "Annual here."'] },
    { what: 'typed over', keys: ['"plan '], after: ['P(pStyle=Heading1): "Annual plan here."'] },
];

for (const { what, keys: act, after } of OVER_EVERYTHING) {
    test(`heading, list, right-to-left line and table ${what} together`, async ({ page }) => {
        await boot(page);
        const got = await everyWay(page, openReport, [{ what, do: keys(...across, ...act) }]);
        expect(got.document).toEqual(after);
    });
}

/** One edit of every kind, each in another line of {@link REPORT}. */
const OF_EVERY_KIND: Act[] = [
    { what: 'a word typed', do: keys('Control+Home', 'Control+ArrowRight', '"sales ') },
    { what: 'a word deleted', do: keys('ArrowDown', 'Home', 'Control+Delete') },
    {
        what: 'a word in italics',
        do: keys('Control+ArrowRight', 'Control+Shift+ArrowRight', 'Control+i'),
    },
    { what: 'an item one level down', do: keys('ArrowDown', 'Home', 'Tab') },
    { what: 'the next one without its number', do: keys('ArrowDown', 'Home', 'Backspace') },
    { what: 'the right-to-left line centred', do: keys('ArrowDown', 'Control+e') },
    { what: 'a line cut in two in a cell', do: keys('ArrowDown', 'End', 'Control+ArrowLeft', 'Enter') },
    { what: 'the last line a heading', do: keys('Control+End', 'Control+Alt+1') },
];

/** The clock's next second. Formatting of lines beside each other is ONE change
 *  when it was made at one time, and the time of a change is told in seconds. */
const nextSecond = (page: Page): Promise<unknown> =>
    page.waitForFunction((now) => Date.now() / 1000 >= now + 1, Math.floor(Date.now() / 1000));

/** Something in `lines` is still waiting for a decision. */
const waiting = (lines: Record<string, string[]>): boolean =>
    /\[(?:ins|del) |\b(?:ins|del|\w+Change)\b/.test(Object.values(lines).flat().join('\n'));

for (const what of ['Accept', 'Reject'] as const) {
    test(`changes of every kind decided one by one: ${what} all`, async ({ page }) => {
        await boot(page);
        await openReport(page);
        const before = await said(page);
        await setTracking(page, true);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        for (const { do: act } of OF_EVERY_KIND) {
            await act(page);
            await settle(page);
            await nextSecond(page);
        }
        const tracked = await said(page);
        expect(waiting(tracked)).toBe(true);

        await decideAll(page, what);
        const all = await said(page);
        if (what === 'Reject') expect(all).toEqual(before);
        else {
            expect(all.document).toEqual([
                'P(pStyle=Heading1): "Annual sales report"',
                'P: "first "<i iCs>"year "<>"was good."',
                'P(pStyle=ListParagraph numPr(ilvl=1 numId=2)): "Buy"',
                'P(pStyle=ListParagraph ind=left:720): "Sell"',
                'P(bidi jc=center rPr(rtl)): <rtl>"النتائج جيدة جدا"',
                'ROW',
                '  CELL',
                '    P: "in the "',
                '    P: "cell"',
                '  CELL',
                '    P: "beside"',
                'P(pStyle=Heading1): "The last line ends here."',
            ]);
        }
        await page.keyboard.press('Control+z');
        expect(await said(page), 'the decision is one step').toEqual(tracked);

        /* From the first change on, each with its button. */
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+Home');
        let decisions = 0;
        for (; waiting(await said(page)); decisions++) {
            expect(decisions, 'every press gets on').toBeLessThan(20);
            await step(page, `${what} and move to next`);
        }
        expect(await said(page)).toEqual(all);
        /* The first press goes to the first change, each other one decides one. */
        expect(decisions).toBe(1 + OF_EVERY_KIND.length);
    });
}

test('changes in the body, the header, a note and a cell are undone in the order they were made', async ({
    page,
}) => {
    await boot(page);
    await openReport(page);
    const card = await pageCard(page, 0);
    const doubleClick = async (y: number, bands: number): Promise<void> => {
        await page.mouse.dblclick((card.left + card.right) / 2, card.top + y);
        await expect(page.locator('.story-band')).toHaveCount(bands);
    };
    const intoHeader = (): Promise<void> => doubleClick(40, 1);
    const intoBody = (): Promise<void> => doubleClick(300, 0);
    /* The first look into it gives the page its header, still an empty one. */
    await intoHeader();
    await intoBody();
    const before = await said(page);
    await setTracking(page, true);
    await page.locator('textarea[data-nge-hidden-input]').focus();

    await thereAndBack(page, [
        { what: 'a word in the heading', do: keys('Control+Home', 'End', '" 2026') },
        {
            what: 'the header',
            do: async () => {
                await intoHeader();
                await page.keyboard.type('Draft');
            },
        },
        {
            what: 'a note in the body',
            do: async () => {
                await intoBody();
                await keys('Control+Home', 'ArrowDown', 'End')(page);
                await (await ribbonTool(page, 'References', 'Insert footnote')).click();
                await settle(page);
            },
        },
        { what: 'its text', do: keys('"see page 2') },
        {
            what: 'a word in a cell',
            do: async () => {
                await intoBody();
                await keys('Control+End', 'ArrowUp', 'Home', '"now ')(page);
            },
        },
    ]);
    await reopens(page);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
    await page.keyboard.press('Control+z');
    await decideAll(page, 'Accept');
    expect(await said(page)).toEqual({
        document: [
            'P(pStyle=Heading1): "Annual report 2026"',
            'P: "The first year was good."<rStyle=FootnoteReference>"{footnote 1}"',
            ...before.document!.slice(2, 7),
            '    P: "now in the cell"',
            ...before.document!.slice(8),
        ],
        footnotes: [
            'P(pStyle=FootnoteText): <rStyle=FootnoteReference>"{number}"<>" see page 2"',
        ],
        header1: ['P(pStyle=Header): "Draft"'],
    });
});

test('No Markup: the keys do what they do in the accepted document', async ({ page }) => {
    await boot(page);
    const edits = async (): Promise<void> => {
        await setTracking(page, true);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        for (const { do: act } of OF_EVERY_KIND) await act(page);
    };
    /* Over the places where something was typed, deleted, split and joined. */
    const more = keys(
        ...['Control+Home', 'Control+ArrowRight', 'Control+Delete', '"net ', 'End', '"!'],
        ...['ArrowDown', 'Home', '"In short: ', 'Control+Shift+ArrowRight', 'Control+u'],
        ...['ArrowDown', 'End', 'Enter', '"Hold', 'ArrowDown', 'End', 'Shift+Home', '"Wait'],
        ...['ArrowDown', 'Home', 'Shift+ArrowLeft', 'Control+b'],
        ...['ArrowDown', 'End', 'Backspace', 'ArrowDown', 'Home', 'Delete'],
    );
    await openReport(page);
    await edits();
    await decideAll(page, 'Accept');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await more(page);
    await decideAll(page, 'Accept');
    const accepted = await said(page);

    await openReport(page);
    const before = await said(page);
    await edits();
    await showMarkup(page, 'No Markup');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await more(page);
    await decideAll(page, 'Accept');
    expect(await said(page)).toEqual(accepted);
    await page.keyboard.press('Control+z');
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});
