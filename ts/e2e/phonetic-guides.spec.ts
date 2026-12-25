import { expect, test, type Page } from '@playwright/test';
import {
    ink,
    keys,
    open,
    picture,
    place,
    sameAfterReopening,
    spoken,
    times,
    type,
    withPictures,
} from './helpers/arabic';
import { copyKeys, count, editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { crash } from './helpers/event-log';
import { decideAll, setTracking } from './helpers/review';
import { client } from './helpers/tables';

/* Issue #1189 - the small text over a word that says how it is read (Word's
 * "Phonetic Guide", <w:ruby>): it is on the page, goes along with its word, is
 * copied and read aloud. The word stays text for every key. */

const STYLES = stylesXml(
    '<w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:cs="Arial"/>' +
        '<w:sz w:val="48"/><w:szCs w:val="48"/></w:rPr></w:rPrDefault></w:docDefaults>',
);

const run = (text: string, rtl = false): string =>
    `<w:r>${rtl ? '<w:rPr><w:rtl/></w:rPr>' : ''}<w:t xml:space="preserve">${text}</w:t></w:r>`;

/** `word` with `small` over it, as Word writes it. */
const guided = (word: string, small: string, align = 'center', rtl = false): string =>
    `<w:r><w:ruby><w:rubyPr><w:rubyAlign w:val="${align}"/><w:hps w:val="24"/>` +
    '<w:hpsRaise w:val="46"/><w:hpsBaseText w:val="48"/><w:lid w:val="en-US"/></w:rubyPr>' +
    `<w:rt><w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t>${small}</w:t></w:r></w:rt>` +
    `<w:rubyBase>${run(word, rtl)}</w:rubyBase></w:ruby></w:r>`;

const ARABIC = 'هذا كتاب جديد';
const LATIN = 'see WORD here';
const BODY =
    `<w:p>${run('see ')}${guided('WORD', 'xyz')}${run(' here')}</w:p>` +
    `<w:p><w:pPr><w:bidi/></w:pPr>${run('هذا ', true)}${guided('كتاب', 'book', 'center', true)}${run(' جديد', true)}</w:p>` +
    `<w:p>${run('plain')}</w:p>`;

/** How wide the two small texts are in Arial of 12 pt, in pixels. */
const [XYZ, BOOK] = [24, 36];

const file = (body = BODY): Uint8Array => storedDocx(documentXml(body), STYLES);

async function start(page: Page, body = BODY): Promise<void> {
    await withPictures(page);
    await boot(page);
    await open(page, file(body));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('plain');
}

/** The small text painted over `word` of paragraph `block`: how wide it is and
 *  where its middle is, and that of the word. */
async function above(page: Page, block: number, text: string, word: string) {
    const on = await place(page, block, text, word);
    await keys(page, 'Control+End');
    /* The line is as high as the small text reaches: its letters (12 pt, 16
       pixels) are the first thing in it, the capitals begin 22 below its top. */
    const letters = await ink(page, { ...on, bottom: on.top + 19 });
    const [left, right] = [letters[0]?.left ?? 0, letters.at(-1)?.right ?? 0];
    return { width: right - left, middle: (left + right) / 2, word: (on.left + on.right) / 2 };
}

test('the small text stands over its word, over an Arabic one too', async ({ page }) => {
    await start(page);
    for (const [block, text, word, width] of [
        [0, LATIN, 'WORD', XYZ],
        [1, ARABIC, 'كتاب', BOOK],
    ] as const) {
        const small = await above(page, block, text, word);
        expect(Math.abs(small.width - width), `${word}: ${small.width}`).toBeLessThan(3);
        expect(Math.abs(small.middle - small.word), word).toBeLessThan(2);
    }
    expect((await above(page, 0, LATIN, 'here')).width, 'nothing over the word beside it').toBe(0);
    await sameAfterReopening(page);
    expect(await savedXml(page)).toContain(BODY);
});

test('every key takes the word for text, and the small text goes with it', async ({ page }) => {
    await start(page);
    const looked = await picture(page);
    /* A real click behind the last letter of the word. */
    const on = await place(page, 0, LATIN, 'WORD');
    const at = await client(page, on.right - 1, on.bottom - 8);
    await page.mouse.click(at.x, at.y);
    await settle(page);
    await type(page, 's');
    await expect.poll(() => documentText(page)).toContain('see WORDs here');
    const beside = await above(page, 0, 'see WORDs here', 'WORD');
    expect(Math.abs(beside.width - XYZ)).toBeLessThan(3);
    expect(Math.abs(beside.middle - beside.word), 'what follows is beside it').toBeLessThan(2);
    await keys(page, 'Control+z');
    expect((await picture(page))!.equals(looked!), 'undone, the page is what it was').toBe(true);

    /* A letter in the word makes the word longer. */
    await keys(page, 'Control+Home');
    await times(page, 'ArrowRight', 6);
    await type(page, 'M');
    const longer = await above(page, 0, 'see WOMRD here', 'WOMRD');
    expect(Math.abs(longer.middle - longer.word), 'over the longer word').toBeLessThan(2);
    await keys(page, 'Control+z');
    expect((await picture(page))!.equals(looked!), 'undone, the page is what it was').toBe(true);

    /* Letter by letter over it and through it. */
    await keys(page, 'Control+Home');
    await times(page, 'ArrowRight', 8);
    await times(page, 'Backspace', 3);
    await expect.poll(() => documentText(page)).toContain('see W here');
    expect(Math.abs((await above(page, 0, 'see W here', 'W')).width - XYZ)).toBeLessThan(3);
    await keys(page, 'Control+Home');
    await times(page, 'ArrowRight', 5);
    await keys(page, 'Backspace');
    await expect.poll(() => documentText(page)).toContain('see  here');
    expect(await savedXml(page)).not.toContain('xyz');
    await times(page, 'Control+z', 4);
    expect(await savedXml(page)).toContain(BODY);
});

test('a recorded change strikes the small text out with its word', async ({ page }) => {
    await start(page);
    await setTracking(page, true);
    const on = await place(page, 1, ARABIC, 'كتاب');
    const at = await client(page, (on.left + on.right) / 2, on.bottom - 10);
    await page.mouse.dblclick(at.x, at.y);
    await settle(page);
    await keys(page, 'Delete');
    const struck = await savedXml(page);
    expect(struck).toContain('<w:delText xml:space="preserve">كتاب</w:delText>');
    expect(struck).toContain('>book<');
    const still = await above(page, 1, ARABIC, 'كتاب');
    expect(still.width, 'still over it').toBeGreaterThan(BOOK - 3);
    await decideAll(page, 'Reject');
    expect(await savedXml(page)).toContain(BODY);
    await setTracking(page, false);
});

test('a copy takes it along, as text only the word', async ({ page, context }) => {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await start(page);
    await keys(page, 'Control+Home', 'Control+Shift+ArrowDown');
    const clip = await copyKeys(page, '<ruby');
    expect(clip['text/plain']!.trim()).toBe(LATIN);
    expect(clip['text/html']).toMatch(/<ruby [^>]*>.*WORD.*<rt [^>]*>xyz<\/rt><\/ruby>/s);

    const words = page.locator('.a11y-mirror ruby');
    await keys(page, 'Control+End');
    await pasteKeys(page);
    await expect(words).toHaveCount(3);
    const opener = guided('WORD', 'xyz').split('<w:rubyBase>')[0]!;
    expect(count(await savedXml(page), opener)).toBe(2);
    await keys(page, 'Control+z');
    await expect(words).toHaveCount(2);
    expect(await savedXml(page)).toContain(BODY);
});

test('a page of another program brings its small texts', async ({ context }) => {
    const page = await editorPage(context);
    await putOnClipboard(page, '<p><ruby>كتاب<rt>kitāb</rt></ruby></p>', 'كتاب');
    await pasteKeys(page);
    await expect(page.locator('.a11y-mirror ruby rt')).toHaveText('kitāb');
    const xml = await savedXml(page);
    expect(count(xml, '<w:ruby>')).toBe(1);
    expect(xml).toMatch(/<w:rt><w:r>.*kitāb<\/w:t><\/w:r><\/w:rt>/);
});

test('a screen reader hears the word, then what stands over it', async ({ page }) => {
    await start(page);
    const words = page.locator('.a11y-mirror ruby');
    await expect(words).toHaveCount(2);
    await expect(words.nth(0)).toHaveText('WORDxyz');
    await expect(words.nth(0).locator('> rt')).toHaveText('xyz');
    await expect(words.nth(1)).toHaveText('كتابbook');
    expect((await spoken(page))[1]).toBe('rtl: هذا كتابbook جديد');
    /* A word in two looks is one word with one guide. */
    await place(page, 0, LATIN, 'WO');
    await keys(page, 'Control+b');
    await expect(words.nth(0).locator('> span')).toHaveText(['WO', 'RD']);
    await expect(page.locator('.a11y-mirror rt')).toHaveCount(2);
});

test('after a crash the page is the same', async ({ page }) => {
    await start(page);
    await keys(page, 'Control+Home');
    await type(page, 'Q');
    await keys(page, 'Control+End');
    const before = await picture(page);
    await crash(page);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Qsee WORD');
    await keys(page, 'Control+End');
    expect((await picture(page))!.equals(before!)).toBe(true);
    expect(await savedXml(page)).toContain(guided('WORD', 'xyz'));
});
