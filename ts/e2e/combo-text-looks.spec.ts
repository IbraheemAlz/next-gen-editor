import { test, expect, type Page } from '@playwright/test';
import {
    arabic,
    everyWay,
    FOOTNOTE,
    heading,
    HEADER,
    inBody,
    inCell,
    item,
    openBody,
    para,
    said,
} from './helpers/combo';
import { boot, burst, ribbonTool, settle, type BurstStep } from './helpers/editor';
import { block, caretRectAt, drag } from './helpers/tables';

/* Every test opens its document several times and saves it after each step. */
test.describe.configure({ timeout: 300_000 });

/* Formatting that crosses other features: the ribbon over a selection drawn
 * with the mouse through a heading, a list and a right-to-left line, and a list
 * with its levels, its bold words and a heading typed faster than the engine
 * answers. */

/** Presses a button of Home. */
const press = (name: string) => async (page: Page): Promise<void> => {
    await (await ribbonTool(page, 'Home', name)).click();
    await settle(page);
};

test('the ribbon formats a selection drawn from a right-to-left line up into the heading', async ({ page }) => {
    await boot(page);
    const open = (p: Page): Promise<void> =>
        openBody(
            p,
            heading('Annual report') + para('Some text.') + item('Buy bread') + arabic('النتائج جيدة') + para('End'),
        );
    const drawn = async (): Promise<void> => {
        const from = await caretRectAt(page, block(3), 'النتائج'.length * 2);
        const to = await caretRectAt(page, block(0), 'Annual '.length);
        await drag(page, { x: from.x, y: from.y + from.h / 2 }, { x: to.x, y: to.y + to.h / 2 });
    };
    const after = await everyWay(page, open, [
        {
            what: 'bold',
            do: async () => {
                await drawn();
                await press('Bold')(page);
            },
        },
        {
            what: 'the size',
            do: async () => {
                const size = page.getByLabel('Font size (pt)');
                await size.fill('20');
                await size.press('Enter');
                await settle(page);
            },
        },
        { what: 'centring', do: press('Align center') },
        { what: 'a numbered list', do: press('Numbered list') },
        { what: 'one step in', do: press('Increase indent') },
        { what: 'strikethrough', do: press('Strikethrough') },
        { what: 'and no formatting', do: press('Clear all formatting') },
    ]);
    /* The last line is only partly selected: its letters lose their look, the
       line keeps its own. */
    expect(after.document).toEqual([
        'P: "Annual report"',
        'P: "Some text."',
        'P: "Buy bread"',
        'P(pStyle=ListParagraph numPr(ilvl=1 numId=3) bidi jc=center rPr(rtl)): <rtl>"النتائج جيدة"',
        'P: "End"',
    ]);
});

/** A heading, a list of two levels with a bold word, a line taken back. */
const TYPED: BurstStep[] = [
    'Plan of the ',
    'B',
    'year',
    'B',
    { key: '1', code: 'Digit1', ctrl: true, alt: true },
    'ENTER',
    'buy ',
    { key: '/', code: 'Slash', ctrl: true },
    'bread',
    { key: 'ArrowLeft', code: 'ArrowLeft', ctrl: true, shift: true },
    'B',
    { key: 'End', code: 'End' },
    'ENTER',
    { key: 'Tab', code: 'Tab' },
    'white',
    'ENTER',
    'brown',
    'ENTER',
    { key: 'Tab', code: 'Tab', shift: true },
    'sell',
    'ENTER',
    'ENTER',
    'done',
    { key: 'e', code: 'KeyE', ctrl: true },
    { key: 'z', code: 'KeyZ', ctrl: true },
    { key: 'Home', code: 'Home' },
    'all ',
];

test('typed in one go or waiting after every key: the same list, levels and bold words', async ({ page }) => {
    await boot(page);
    const places = [
        inBody('the body'),
        inCell('a cell'),
        HEADER,
        FOOTNOTE,
    ];
    for (const place of places) {
        await place.enter(page);
        for (const step of TYPED) {
            await burst(page, [step]);
            await settle(page);
        }
        const slow = place.lines(await said(page));
        await place.enter(page);
        await burst(page, TYPED);
        const fast = place.lines(await said(page));
        expect(fast, place.name).toEqual(slow);
        expect(slow, place.name).toEqual([
            'P(pStyle=Heading1): "Plan of the "<b bCs>"year"',
            'P(pStyle=ListParagraph numPr(ilvl=0 numId=3)): "buy "<b bCs>"bread"',
            'P(pStyle=ListParagraph numPr(ilvl=1 numId=3) rPr(b bCs)): <b bCs>"white"',
            'P(pStyle=ListParagraph numPr(ilvl=1 numId=3) rPr(b bCs)): <b bCs>"brown"',
            'P(pStyle=ListParagraph numPr(ilvl=0 numId=3) rPr(b bCs)): <b bCs>"sell"',
            'P(rPr(b bCs)): <b bCs>"all done"',
        ]);
    }
});
