import { expect, test, type Page } from '@playwright/test';
import { editorPage, pasteKeys, savedXml } from './helpers/clipboard';
import { burst, settle } from './helpers/editor';
import { outline } from './helpers/outline';

/* Issues #1094 and #309 — of several pasted lines the last looked like the
 * text behind the caret, and formatting chosen before the paste counted for
 * the first line alone. All of them look like text typed at the caret. */

const writeText = (page: Page, text: string): Promise<void> =>
    page.evaluate((text) => navigator.clipboard.writeText(text), text);

/** The texts of the bold runs and those of the others. */
async function byWeight(page: Page): Promise<{ bold: string[]; plain: string[] }> {
    const xml = await savedXml(page);
    const out = { bold: [] as string[], plain: [] as string[] };
    for (const [run] of xml.matchAll(/<w:r[ >][\s\S]*?<\/w:r>/g)) {
        const text = [...run.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((t) => t[1]).join('');
        if (text) out[/<w:b\/>/.test(run) ? 'bold' : 'plain'].push(text);
    }
    return out;
}

test('every pasted line looks like the text in front of the caret', async ({ context }) => {
    const page = await editorPage(context);
    await page.keyboard.type('plain');
    await page.keyboard.press('Control+b');
    await page.keyboard.type('BOLD');
    await writeText(page, 'one\ntwo\nthree');
    await page.keyboard.press('Home');
    for (let i = 0; i < 5; i += 1) await page.keyboard.press('ArrowRight');
    await pasteKeys(page);
    expect(outline(await savedXml(page))).toEqual(['plainone', 'two', 'threeBOLD']);
    const { bold, plain } = await byWeight(page);
    expect(bold).toEqual(['BOLD']);
    expect(plain.join('')).toBe('plainonetwothree');
    /* One step. */
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(outline(await savedXml(page))).toEqual(['plainBOLD']);
});

test('bold chosen before the paste counts for every line', async ({ context }) => {
    const page = await editorPage(context);
    await page.keyboard.type('plain');
    await writeText(page, 'one\ntwo');
    await page.keyboard.press('Control+b');
    await pasteKeys(page);
    expect(await byWeight(page)).toEqual({ bold: ['one', 'two'], plain: ['plain'] });
    /* And for what is typed on. */
    await page.keyboard.type('!');
    expect((await byWeight(page)).bold.join('')).toBe('onetwo!');
    /* As fast as fingers are: the paste does not overtake the key. */
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Control+b');
    await page.keyboard.type('x');
    await settle(page);
    await burst(page, ['B', { paste: 'three\nfour' }, 'B', '.']);
    await settle(page);
    const { bold, plain } = await byWeight(page);
    expect(bold.join('')).toContain('threefour');
    expect(plain.join('')).toBe('plainx.');
});
