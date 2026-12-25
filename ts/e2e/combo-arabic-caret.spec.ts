import { expect, test, type Page } from '@playwright/test';
import { settle } from './helpers/editor';
import {
    at,
    blank,
    caret,
    ink,
    keys,
    oneStep,
    place,
    spoken,
    type,
    walk,
    withPictures,
} from './helpers/arabic';

/* An Arabic document from the first word to the printed page, part 2: the
 * caret and the selection where Arabic, numbers and Latin names meet. */

test.beforeEach(({ page }) => {
    test.setTimeout(180_000);
    return withPictures(page);
});

/** One line on the empty page, the caret at `from`. */
async function line(page: Page, text: string, from: 'Home' | 'End' = 'End'): Promise<void> {
    await blank(page);
    await type(page, text);
    await keys(page, from);
}

const MIXED = ['سعر 25 ريال', 'هذا Word جيد', 'رقم ٢٥ هنا', 'نص (Word) نص'];

test('#1227: the arrow keys go letter by letter through a number and a Latin word, there and back', async ({
    page,
}) => {
    for (const text of MIXED) {
        const every = [...text, ''].map((_, i) => `${text.slice(0, i)}|${text.slice(i)}`);
        await line(page, text, 'Home');
        const there = await walk(page, text, 'ArrowLeft');
        expect(there.at(-1), `Left ends behind «${text}»`).toBe(every.at(-1));
        expect([...there].sort(), `Left stops at every letter of «${text}»`).toEqual([...every].sort());
        const back = await walk(page, text, 'ArrowRight');
        expect(back.at(-1), `Right comes back to the start of «${text}»`).toBe(every[0]);
        expect([...back].sort(), `Right stops at every letter of «${text}»`).toEqual([...every].sort());
    }
});

test('#1233: the caret stands beside the letter typed last, not on it', async ({ page }) => {
    for (const text of ['وصلت إلى مكة.', 'هذا', 'كتاب']) {
        await line(page, text);
        const bar = (await caret(page))!;
        const all = await place(page, 0, text, text);
        const [last] = await ink(page, { ...all, left: all.left - 10 });
        expect(last!.left, `the ink of the last letter of «${text}» is free`).toBeGreaterThanOrEqual(
            bar.x + 2,
        );
    }
});

const SENTENCE = 'قرأت كتاب Word 2024، ثم 25/12 «يومًا» كَتَبَ؟ جمـــيل';

test('Ctrl+Left and Ctrl+Right stop at the same words, there and back, and Shift takes them', async ({
    page,
}) => {
    await line(page, SENTENCE, 'Home');
    const there = await walk(page, SENTENCE, 'Control+ArrowLeft');
    expect(there[0]).toBe(`|${SENTENCE}`);
    expect(there.at(-1)).toBe(`${SENTENCE}|`);
    for (const word of ['كتاب', 'Word', '2024', 'ثم', '25', 'يومًا', 'كَتَبَ', 'جمـــيل']) {
        expect(there.some((stop) => stop.includes(`|${word}`)), `a stop before «${word}»`).toBe(true);
    }
    for (const stop of there) {
        const [before, behind] = stop.split('|') as [string, string];
        expect(/\p{L}$/u.test(before) && /^[\p{L}\p{M}ـ]/u.test(behind), `no stop inside a word: ${stop}`).toBe(
            false,
        );
    }
    expect((await walk(page, SENTENCE, 'Control+ArrowRight')).reverse()).toEqual(there);

    await keys(page, 'Control+Shift+ArrowLeft', 'Control+Shift+ArrowLeft');
    expect(await at(page, SENTENCE)).toBe(`[${SENTENCE.slice(0, 10)}]${SENTENCE.slice(10)}`);
    await oneStep(page, () => type(page, 'ز'));
    /* What the keys selected is typed over whole, the space behind it too; only a
       double click leaves it (#723). */
    expect(await spoken(page)).toEqual([`rtl: ز${SENTENCE.slice(10)}`]);
});

test('Home and End stay on their line where the text wraps, and a letter typed there belongs to it', async ({
    page,
}) => {
    const text =
        'هذه فقرة طويلة نكتبها كي تمتد على أكثر من سطر واحد في الصفحة مع كلمة Microsoft Word في نهايته، ونرى أين يبدأ السطر الأول وأين يبدأ السطر الثاني وما بعده في عام 2026.';
    await line(page, text, 'Home');
    await keys(page, 'Control+Home', 'End');
    /* Which word it is that ends the line is the font's affair. */
    const stop = (await at(page, text)).indexOf('|');
    expect(stop, 'the text wraps').toBeLessThan(text.length - 20);
    expect(text[stop], 'End: in front of the space that ends the line').toBe(' ');
    const end = (await caret(page))!;
    await keys(page, 'ArrowLeft');
    const second = (await caret(page))!;
    expect(second.y, 'Left goes on to the next line').toBeGreaterThan(end.y + 10);
    expect(second.x, 'at its right edge').toBeGreaterThan(end.x + 400);
    await keys(page, 'End');
    expect(await at(page, text)).toBe(`${text}|`);
    await keys(page, 'Home', 'ArrowRight');
    expect((await caret(page))!, 'Right comes back to the end of the first line').toEqual(end);
    await type(page, 'ز');
    expect((await spoken(page))[0]).toBe(`rtl: ${text.slice(0, stop)}ز${text.slice(stop)}`);
});

test('the mouse: a click into, a drag across and a double click beside numbers and Latin names', async ({
    page,
}) => {
    await line(page, SENTENCE);
    const canvas = (await page.locator('.editor-page canvas').first().boundingBox())!;
    const middle = async (word: string): Promise<{ x: number; y: number }> => {
        const box = await place(page, 0, SENTENCE, word);
        return { x: canvas.x + (box.left + box.right) / 2, y: canvas.y + (box.top + box.bottom) / 2 };
    };
    for (const word of ['كتاب', 'Word', '2024', '25', 'يومًا', 'كَتَبَ', 'جمـــيل']) {
        const { x, y } = await middle(word);
        await page.mouse.dblclick(x, y);
        const [, taken = ''] = /\[(.*)\]/.exec(await at(page, SENTENCE)) ?? [];
        /* The Arabic comma and question mark belong to the word before them. */
        const sign = /^[،؟]?/.exec(SENTENCE.slice(SENTENCE.indexOf(word) + word.length))![0];
        expect(taken.trim(), `a double click takes «${word}»`).toBe(word + sign);
    }
    for (const [from, to] of [['كتاب', '2024'], ['Word', 'قرأت'], ['25', 'Word']] as const) {
        const [a, b] = [await middle(from), await middle(to)];
        await page.mouse.move(a.x, a.y);
        await page.mouse.down();
        await page.mouse.move((a.x + b.x) / 2, a.y, { steps: 4 });
        await page.mouse.move(b.x, b.y, { steps: 4 });
        await page.mouse.up();
        const [, taken = ''] = /\[(.*)\]/.exec(await at(page, SENTENCE)) ?? [];
        const [first, last] = [from, to].sort((v, w) => SENTENCE.indexOf(v) - SENTENCE.indexOf(w));
        const between = SENTENCE.slice(
            SENTENCE.indexOf(first!) + first!.length,
            SENTENCE.indexOf(last!),
        );
        expect(taken, `from «${from}» to «${to}»`).toContain(between);
        expect(taken).not.toContain(first);
        expect(taken).not.toContain(last);
    }
    const { x, y } = await middle('كتاب');
    await page.mouse.click(x, y, { clickCount: 3 });
    expect(await at(page, SENTENCE), 'a triple click takes the paragraph').toBe(`[${SENTENCE}]`);
    await settle(page);
    await keys(page, 'ArrowLeft');
    expect(await at(page, SENTENCE), 'Left leaves the selection at its end').toBe(`${SENTENCE}|`);
});
