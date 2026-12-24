import { test, expect, type Page } from '@playwright/test';
import { firePaste } from './helpers/clipboard';
import {
    arabic,
    everyWay,
    field,
    FOOTNOTE,
    formField,
    heading,
    HEADER,
    item,
    keys,
    openBody,
    para,
    reopens,
    run,
    said,
    savedPackage,
    TEXT_BOX,
} from './helpers/combo';
import { readZipEntry } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { shownMarkers } from './helpers/lists';
import { decideAll, setTracking } from './helpers/review';

/* Several of them open their document more than once and save it in between. */
test.describe.configure({ timeout: 120_000 });

/* Combinations that are known to go wrong, each in the fewest steps that show
 * it, with what should come out. Whoever mends one turns its `test.fixme` into
 * a `test`. */

/** A word and its formatting, as a browser or Word copies them. */
const RICH = { 'text/html': '<p>a <b>bold</b> word </p>', 'text/plain': 'a bold word ' };

/** Paragraphs with a look of their own: a paste into them must not take it. */
const WITH_A_LOOK = [heading('Title'), item('Buy bread'), arabic('عنوان التقرير')];

const review = async (page: Page): Promise<void> => {
    await setTracking(page, true);
    await page.locator('textarea[data-nge-hidden-input]').focus();
};

/** What stands in front of the text of a line: `P(pStyle=Heading1)`. */
const look = (line = ''): string => line.slice(0, line.indexOf(':'));

test.fixme('a word pasted at the start of a heading, an item or a right-to-left line leaves its look (#1114)', async ({
    page,
}) => {
    await boot(page);
    for (const line of WITH_A_LOOK) {
        await openBody(page, line + para('text'));
        const before = await said(page);
        await firePaste(page, RICH);
        const after = await said(page);
        expect(after).not.toEqual(before);
        expect(look(after.document![0])).toBe(look(before.document![0]));
    }
});

test.fixme('an item cut from one list and pasted into another one counts on there (#1244)', async ({
    page,
}) => {
    await boot(page);
    await openBody(page, ['A', 'a one', 'a two', 'B', 'b one', 'b two'].map((t) => para(t)).join(''));
    /* Two lists, both made here. */
    await keys('ArrowDown', 'Shift+ArrowDown', 'Shift+End', 'Control+/')(page);
    await keys('ArrowDown', 'ArrowDown', 'Home', 'Shift+ArrowDown', 'Shift+End', 'Control+/')(page);
    await keys('Control+Home', 'ArrowDown', 'Shift+ArrowDown', 'Control+x')(page);
    await expect.poll(() => documentText(page)).toBe('A\na two\nB\nb one\nb two');
    await keys('ArrowDown', 'ArrowDown', 'ArrowDown', 'Home', 'Control+v')(page);
    await expect.poll(() => documentText(page)).toBe('A\na two\nB\nb one\na one\nb two');
    await settle(page);
    expect((await shownMarkers(page)).map(({ marker, text }) => `${marker ?? ''}${text}`)).toEqual([
        'A',
        '1.a two',
        'B',
        '1.b one',
        '2.a one',
        '3.b two',
    ]);
});

test.fixme('Tab in front of an item of a list with one level leaves its number (#1250)', async ({
    page,
}) => {
    await boot(page);
    /* Word's lists of the styles List Bullet and List Number have one level. */
    await openBody(page, item('one') + item('two'), (xml) =>
        xml.replace(/<w:lvl w:ilvl="[1-8]">.*?<\/w:lvl>/gs, ''),
    );
    const markers = async (): Promise<Array<string | null>> => {
        await settle(page);
        return (await shownMarkers(page)).map((line) => line.marker);
    };
    expect(await markers()).toEqual(['1.', '2.']);
    await keys('ArrowDown', 'Home', 'Tab')(page);
    expect((await markers())[1]).toBeTruthy();
});

test('Reject All after a paste gives a heading, an item or a right-to-left line its look back (#1107)', async ({
    page,
}) => {
    await boot(page);
    for (const line of WITH_A_LOOK) {
        await openBody(page, line + para('text'));
        const before = await said(page);
        await review(page);
        await page.keyboard.press('Shift+End');
        await firePaste(page, RICH);
        expect(await said(page)).not.toEqual(before);
        await decideAll(page, 'Reject');
        expect(await said(page)).toEqual(before);
    }
});

test.fixme('text typed over the whole document: Accept All leaves what it is without review mode (#1110)', async ({
    page,
}) => {
    await boot(page);
    const after = await everyWay(
        page,
        (p) => openBody(p, heading('Title') + para('text')),
        [{ what: 'typing over it', do: keys('Control+a', '"plan') }],
    );
    expect(after.document).toEqual(['P: "plan"']);
});

test('an empty line is not bold after Reject All (#1158)', async ({ page }) => {
    await boot(page);
    await openBody(page, para('') + para('text'));
    const before = await said(page);
    await review(page);
    await keys('Control+b', '"one', 'Enter', '"two')(page);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

test('nor when only the last word in front of the Enter was bold (#1158)', async ({ page }) => {
    await boot(page);
    await openBody(page, para('') + para('text'));
    const before = await said(page);
    await review(page);
    await keys('"one ', 'Control+b', '"two', 'Enter', '"three')(page);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

test('a changed indent and line spacing, saved and rejected, leave nothing of the style on the lines (#1204)', async ({
    page,
}) => {
    await boot(page);
    await openBody(page, item('one') + item('two', 1) + para('text'));
    const before = await said(page);
    await review(page);
    await keys('ArrowDown', 'Home', 'Backspace', 'ArrowDown', 'Control+2')(page);
    await reopens(page);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

test.fixme('Ctrl+Enter in front of a heading, then Backspace, rejected: it is a heading again (#1219)', async ({
    page,
}) => {
    await boot(page);
    await openBody(page, para('Intro') + heading('Annual report'));
    const before = await said(page);
    await review(page);
    await keys('ArrowDown', 'Home', 'Control+Enter', 'Backspace')(page);
    expect(await said(page)).not.toEqual(before);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

test('italic switched off again is no formatting, so a style can still make the words italic (#1199)', async ({
    page,
}) => {
    await boot(page);
    await openBody(page, para(''));
    await keys('"one ', 'Control+i', '"two', 'Control+i', '" three')(page);
    expect((await said(page)).document).toEqual(['P: "one "<i iCs>"two"<>" three"']);
});

test.fixme('Tab over several selected paragraphs indents them (#1109)', async ({ page }) => {
    await boot(page);
    await openBody(page, para('one') + para('two') + para('three'));
    await keys('Shift+ArrowDown', 'Shift+End', 'Tab')(page);
    expect((await said(page)).document).toEqual([
        'P(ind=start:720): "one"',
        'P(ind=start:720): "two"',
        'P: "three"',
    ]);
});

test.fixme('a word pasted into a form field stays in it (#1120)', async ({ page }) => {
    await boot(page);
    await openBody(page, para(run('Name: ') + formField('Click here') + run(' (required)')));
    await keys('Control+ArrowRight', 'Control+ArrowRight', 'ArrowRight')(page);
    await firePaste(page, { 'text/html': 'Mary', 'text/plain': 'Mary' });
    expect((await said(page)).document).toEqual(['P: "Name: "[sdt "Mary"]" (required)"']);
});

test.fixme('Reject All gives a form field its prompt back (#1121)', async ({ page }) => {
    await boot(page);
    await openBody(page, para(run('Name: ') + formField('Click here') + run(' (required)')));
    const before = await said(page);
    await review(page);
    await keys('Control+ArrowRight', 'Control+ArrowRight', 'ArrowRight', '"Mary')(page);
    expect(await said(page)).not.toEqual(before);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

/** A line with today's date, the caret in the middle of the month. */
async function openDate(page: Page): Promise<Record<string, string[]>> {
    await openBody(page, para(run('Today is ') + field('DATE \\@ "d MMMM yyyy"', '1 May 2026') + run('.')));
    const before = await said(page);
    await review(page);
    await keys('End', 'Control+ArrowLeft', 'Control+ArrowLeft', 'ArrowLeft', 'ArrowLeft')(page);
    return before;
}

test.fixme('a letter typed into a date in review mode, saved and rejected: the date is there (#1131)', async ({
    page,
}) => {
    await boot(page);
    const before = await openDate(page);
    await page.keyboard.type('x');
    await reopens(page);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

test.fixme('Enter inside a date, rejected: it is a date again (#1133)', async ({ page }) => {
    await boot(page);
    const before = await openDate(page);
    await page.keyboard.press('Enter');
    expect(await said(page)).not.toEqual(before);
    await decideAll(page, 'Reject');
    expect(await said(page)).toEqual(before);
});

test.fixme('the first number of an inserted date corrected by hand is not doubled by the save (#1132)', async ({
    page,
}) => {
    await boot(page);
    await openBody(page, para(run('Riyadh, ') + field('DATE \\@ "dd/MM/yyyy"', '01/05/2026')));
    await keys('End', 'Control+ArrowLeft')(page);
    await keys('Home', 'Control+ArrowRight', 'Control+ArrowRight', 'ArrowRight', 'ArrowRight')(page);
    await keys('Backspace', 'Backspace', '"23')(page);
    await reopens(page);
    expect(await documentText(page)).toMatch(/^Riyadh, \d\d\/\d\d\/\d{4}$/);
});

test.fixme('a selection made backwards in the header goes on after Ctrl+B, as in the body (#1138)', async ({
    page,
}) => {
    await boot(page);
    await HEADER.enter(page);
    await keys('"one two three', 'Control+Shift+ArrowLeft', 'Control+b', 'Shift+Home', '"x')(page);
    expect((await said(page)).header1).toEqual(['P: "x"']);
});

test.fixme('plain text pasted in the header takes the bold just picked, as in the body (#1139)', async ({
    page,
}) => {
    await boot(page);
    await HEADER.enter(page);
    await keys('"one ', 'Control+b')(page);
    await firePaste(page, { 'text/plain': 'two' });
    expect((await said(page)).header1).toEqual(['P: "one "<b bCs>"two"']);
});

test.fixme('a note and the text behind it undone and redone: one writes on in the text (#1259)', async ({
    page,
}) => {
    await boot(page);
    await FOOTNOTE.enter(page);
    await keys('"A note', 'Escape', 'Control+End', '" and on')(page);
    const six = (key: string): string[] => Array<string>(6).fill(key);
    await keys(...six('Control+z'), ...six('Control+y'), '"!')(page);
    expect((await said(page)).document!.at(-1)).toBe('P: "After and on!"');
});

test.fixme('a text box is not saved as a "Picture" (#1108)', async ({ page }) => {
    await boot(page);
    await TEXT_BOX.enter(page);
    await page.keyboard.type('inside');
    const xml = readZipEntry(await savedPackage(page), 'word/document.xml');
    expect(xml).toContain('txbxContent');
    expect(xml).not.toContain('name="Picture');
});
