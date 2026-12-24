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

const file = (body = BODY): Uint8Array => storedDocx(documentXml(body), STYLES);

async function start(page: Page, body = BODY): Promise<void> {
    await withPictures(page);
    await boot(page);
    await open(page, file(body));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('plain');
}

/** What is painted right above `word` of paragraph `block`: the shapes of the
 *  small letters, from left to right, and the word's own place. */
async function above(page: Page, block: number, text: string, word: string) {
    const on = await place(page, block, text, word);
    await keys(page, 'Control+End');
    /* The small letters are as high as half the word, a point under its height
       above its line. */
    const high = on.bottom - on.top;
    const box = { ...on, top: on.bottom - high * 1.45, bottom: on.bottom - high * 0.93 };
    return { on, letters: await ink(page, box) };
}

test('the small text stands over its word, over an Arabic one too', async ({ page }) => {
    await start(page);
    for (const [block, text, word, letters] of [
        [0, LATIN, 'WORD', 3],
        [1, ARABIC, 'كتاب', 4],
    ] as const) {
        const { on, letters: small } = await above(page, block, text, word);
        expect(small.length, `${word}: ${JSON.stringify(small)}`).toBe(letters);
        const middle = (small[0]!.left + small.at(-1)!.right) / 2;
        expect(Math.abs(middle - (on.left + on.right) / 2), word).toBeLessThan(2);
    }
    const beside = await above(page, 0, LATIN, 'here');
    expect(beside.letters, 'nothing over the word beside it').toEqual([]);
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
    expect((await above(page, 0, 'see WORDs here', 'WORDs')).letters.length).toBe(3);
    await keys(page, 'Control+z');
    expect((await picture(page))!.equals(looked!), 'undone, the page is what it was').toBe(true);

    /* Letter by letter over it and through it. */
    await keys(page, 'Control+Home');
    await times(page, 'ArrowRight', 8);
    await times(page, 'Backspace', 3);
    await expect.poll(() => documentText(page)).toContain('see W here');
    expect((await above(page, 0, 'see W here', 'W')).letters.length).toBeGreaterThan(0);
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
    expect((await above(page, 1, ARABIC, 'كتاب')).letters.length, 'still over it').toBeGreaterThan(0);
    await decideAll(page, 'Reject');
    expect(await savedXml(page)).toContain(BODY);
    await setTracking(page, false);
});

test('a copy takes it to another document, as text only the word', async ({ context }) => {
    const from = await editorPage(context);
    await open(from, file());
    await expect.poll(() => documentText(from), { timeout: 15_000 }).toContain('plain');
    await keys(from, 'Control+Home', 'Control+Shift+ArrowDown');
    const clip = await copyKeys(from, '<ruby');
    expect(clip['text/plain']!.trim()).toBe(LATIN);
    expect(clip['text/html']).toMatch(/<ruby [^>]*>.*WORD.*<rt [^>]*>xyz<\/rt><\/ruby>/s);

    const to = await editorPage(context, 'one');
    await pasteKeys(to);
    expect(await documentText(to)).toContain(LATIN);
    const opener = guided('WORD', 'xyz').split('<w:rubyBase>')[0]!;
    expect(await savedXml(to)).toContain(opener);
    await expect(to.locator('.a11y-mirror ruby')).toHaveCount(1);
    await keys(to, 'Control+z');
    await expect(to.locator('.a11y-mirror ruby')).toHaveCount(0);

    /* A page of another program. */
    await putOnClipboard(to, '<p><ruby>كتاب<rt>kitāb</rt></ruby></p>', 'كتاب');
    await pasteKeys(to);
    await expect(to.locator('.a11y-mirror ruby rt')).toHaveText('kitāb');
    const xml = await savedXml(to);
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
