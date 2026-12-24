import { test, expect, type Page } from '@playwright/test';
import {
    arabic,
    everyWay,
    FOOTNOTE,
    HEADER,
    inBody,
    inCell,
    keys,
    TEXT_BOX,
    type Act,
    type Place,
} from './helpers/combo';
import { boot } from './helpers/editor';

/* Every test opens its document several times and saves it after each step. */
test.describe.configure({ timeout: 300_000 });

/* The edits everybody makes, one after the other, in every place a text can
 * stand: typing, bold, Enter, a numbered list, its levels, a heading, Replace
 * All, a line break, deleting a word, underline, centring, joining two lines.
 *
 * Each of them is covered in the body by a spec of its own. Here they meet: in
 * a cell, a header, a footnote, a text box and a right-to-left paragraph the
 * same keys give the same lines, each is one step back and one forward, review
 * mode records them so that Reject All leaves the place as it was and Accept
 * All what the keys make without it, and the saved file says the same again
 * (`helpers/combo.ts`). */

interface Words {
    lines: [string, string, string];
    find: string;
    replace: string;
    /** The arrows that go back and on in the text. */
    back: 'ArrowLeft' | 'ArrowRight';
    on: 'ArrowLeft' | 'ArrowRight';
    /** What the edits leave, in every place alike. */
    after: string[];
}

const ENGLISH: Words = {
    lines: ['first line', 'second line', 'third one here'],
    find: 'line',
    replace: 'row',
    back: 'ArrowLeft',
    on: 'ArrowRight',
    after: [
        'P(pStyle=Heading1 jc=center rPr(u=single)): <u=single>"first row"<>"second row"',
        'P(pStyle=ListParagraph numPr(ilvl=1 numId=3)): "third {line break}"<b bCs>"here"',
    ],
};
const ARABIC: Words = {
    lines: ['السطر الأول', 'السطر الثاني', 'آخر كلام هنا'],
    find: 'السطر',
    replace: 'النص',
    back: 'ArrowRight',
    on: 'ArrowLeft',
    after: [
        'P(pStyle=Heading1 bidi jc=center rPr(u=single rtl)): <u=single rtl>"النص الأول"<rtl>"النص الثاني"',
        'P(pStyle=ListParagraph numPr(ilvl=1 numId=3) bidi rPr(rtl)): <rtl>"آخر {line break}"<b bCs rtl>"هنا"',
    ],
};
const MIXED: Words = {
    lines: ['تقرير Word الأول', 'نسخة Word رقم 12', 'آخر part هنا'],
    find: 'Word',
    replace: 'Report',
    back: 'ArrowRight',
    on: 'ArrowLeft',
    after: [
        'P(pStyle=Heading1 bidi jc=center rPr(u=single rtl)): <u=single rtl>"تقرير "<u=single>"Report"<u=single rtl>" الأول"' +
            '<rtl>"نسخة "<>"Report"<rtl>" رقم 12"',
        'P(pStyle=ListParagraph numPr(ilvl=1 numId=3) bidi rPr(rtl)): <rtl>"آخر {line break}"<b bCs rtl>"هنا"',
    ],
};

async function replaceAll(page: Page, { find, replace }: Words): Promise<void> {
    const pane = page.locator('.nge-navigation');
    await page.keyboard.press('Control+h');
    await pane.getByRole('textbox', { name: 'Search in document' }).fill(find);
    await pane.getByRole('textbox', { name: 'Replace with' }).fill(replace);
    const all = pane.getByRole('button', { name: 'Replace All', exact: true });
    await expect(all).toBeEnabled();
    await all.click();
    await expect(pane.locator('.nge-navigation__done')).toContainText('in 2 places');
    await page.keyboard.press('Escape');
    await page.locator('textarea[data-nge-hidden-input]').focus();
}

const edits = (words: Words): Act[] => [
    { what: 'typing', do: keys(`"${words.lines[0]}`) },
    { what: 'Enter', do: keys('Enter') },
    { what: 'typing in the second line', do: keys(`"${words.lines[1]}`) },
    { what: 'a second Enter', do: keys('Enter') },
    { what: 'typing in the third line', do: keys(`"${words.lines[2]}`) },
    { what: 'bold', do: keys(`Control+Shift+${words.back}`, 'Control+b') },
    { what: 'numbering two lines', do: keys('Shift+ArrowUp', 'Control+/') },
    { what: 'Tab in front of the second item', do: keys(words.on, 'Home', 'Tab') },
    { what: 'a heading', do: keys('ArrowUp', 'ArrowUp', 'Home', 'Control+Alt+1') },
    { what: 'Replace All', do: (page) => replaceAll(page, words) },
    {
        what: 'a line break in front of the last word',
        do: keys('ArrowDown', 'ArrowDown', 'End', `Control+${words.back}`, 'Shift+Enter'),
    },
    { what: 'deleting the word in front of it', do: keys(words.back, 'Control+Backspace') },
    { what: 'underline', do: keys('ArrowUp', 'ArrowUp', 'Home', 'Shift+End', 'Control+u') },
    { what: 'centring', do: keys('Control+e') },
    { what: 'Backspace in front of an item: its number', do: keys('ArrowDown', 'Home', 'Backspace') },
    { what: 'a second one: its indent', do: keys('Backspace') },
    { what: 'a third one: one line with the heading', do: keys('Backspace') },
];

/** Where a new line is in a style of the place (#1069), a numbered one stays in
 *  it: only a line in Normal becomes a List Paragraph. */
const inStyle = (style: string, words: Words): Words => ({
    ...words,
    after: words.after.map((line) => line.replace('pStyle=ListParagraph', `pStyle=${style}`)),
});

const everywhere: Array<[Place, Words]> = [
    [inBody('the body'), ENGLISH],
    [inCell('a table cell'), ENGLISH],
    [HEADER, inStyle('Header', ENGLISH)],
    [FOOTNOTE, inStyle('FootnoteText', ENGLISH)],
    [TEXT_BOX, ENGLISH],
    [inBody('an Arabic paragraph', arabic('')), ARABIC],
    [inCell('an Arabic paragraph in a cell', arabic('')), ARABIC],
    [inBody('an Arabic paragraph with English words', arabic('')), MIXED],
];

for (const [place, words] of everywhere) {
    test(`the everyday edits in ${place.name}`, async ({ page }) => {
        await boot(page);
        const after = await everyWay(page, place.enter, edits(words));
        expect(place.lines(after)).toEqual(words.after);
    });
}
