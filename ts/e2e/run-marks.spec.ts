import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, openTab, settle } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { newDocument } from './helpers/files';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';

/* Issue #852 — Arabic typed here is Arabic in Word. Word reads the direction
 * of text off its runs (`<w:rtl/>`), so the runs of what is typed say it: an
 * Arabic word shows in Word's Arabic font and size, and the brackets, digits
 * and full stops around it stand where they stood on this screen.
 *
 * Real keys and the File menu; the runs are read off the SAVED package. */

const INPUT = 'textarea[data-nge-hidden-input]';

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

/** An empty page: the start line is gone, and the caret is in its paragraph. */
async function clear(page: Page): Promise<void> {
    await press(page, 'Control+a', 'Backspace');
    expect(await documentText(page)).toBe('');
}

/** The runs of the main part, `[...]` around the ones that are marked. */
function runs(document: string): string[] {
    return [...document.matchAll(/<w:p(?: [^>]*)?>(.*?)<\/w:p>/gs)].map(([, paragraph = '']) =>
        [...paragraph.matchAll(/<w:r(?: [^>]*)?>(.*?)<\/w:r>/gs)]
            .map(([, run = '']) => {
                const text = [...run.matchAll(/<w:t[^>]*>([^<]*)/g)].map(([, t]) => t).join('');
                return /<w:rtl\/>/.test(run) ? `[${text}]` : text;
            })
            .join(''),
    );
}

/** Where the caret stands at each of the first `n` stops of the document. */
async function stops(page: Page, forward: string, n: number): Promise<number[]> {
    await press(page, 'Control+Home');
    const at: number[] = [];
    for (let i = 0; i < n; i++) {
        const box = await page.locator('.caret').boundingBox();
        at.push(Math.round(box?.x ?? Number.NaN));
        await press(page, forward);
    }
    return at;
}

/* A new document names its fonts; the page the test server starts with, as a
   host's may, names none and shows the default ones. */
for (const [where, start] of [
    ['a new document', newDocument],
    ['a page without a font', clear],
] as const) {
    test(`Arabic typed on ${where} is saved the way Word saves it`, async ({ page }) => {
        await boot(page);
        await start(page);
        const line = 'نص word (نص) 12 نص.';
        await page.locator(INPUT).focus();
        await page.keyboard.type(line);
        await page.keyboard.press('Enter');
        await page.keyboard.type('word نص');
        await settle(page);
        const typed = await stops(page, 'ArrowLeft', line.length);

        const bytes = await saveThroughFileMenu(page);
        const xml = partXml(bytes, 'word/document.xml');
        /* A paragraph that starts in Arabic is a right-to-left one (issue #731),
           and the next one goes on like it. */
        expect(runs(xml)).toEqual(['[نص ]word[ (نص) 12 نص.]', 'word[ نص]']);
        expect(xml.match(/<w:bidi\/>/g)).toHaveLength(2);

        /* The file reads as the page did, every character in its place. */
        await openThroughFileMenu(page, bytes);
        await expect.poll(() => documentText(page)).toBe(`${line}\nword نص`);
        expect(await stops(page, 'ArrowLeft', line.length)).toEqual(typed);
        expect(partXml(await saveThroughFileMenu(page), 'word/document.xml')).toBe(xml);
    });
}

test('keys that arrive together are marked like keys typed one by one', async ({ page }) => {
    await boot(page);
    await clear(page);
    await burst(page, [...'word ', ...'نص (نص) 12 نص', ...' end']);
    await settle(page);
    expect(await documentText(page)).toBe('word نص (نص) 12 نص end');
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(runs(xml)).toEqual(['word [نص (نص) 12 نص] end']);

    /* One Undo takes the burst back, marks and all. */
    await press(page, 'Control+z');
    expect(await documentText(page)).toBe('');
});

test('the size box and the page show what the mark makes of the text', async ({ page }) => {
    const styles = stylesXml(
        '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/>' +
            '<w:rPr><w:sz w:val="24"/><w:szCs w:val="48"/></w:rPr></w:style>',
    );
    /* The second word is Arabic that no run marks, as some programs write it:
       Word shows it in the size of Latin text, and so do we. */
    const docx = storedDocx(
        documentXml('<w:p><w:r><w:t xml:space="preserve">word نص</w:t></w:r></w:p>'),
        styles,
    );
    await boot(page);
    await openThroughFileMenu(page, Buffer.from(docx));
    await expect.poll(() => documentText(page)).toBe('word نص');
    await openTab(page, 'Home');
    const size = page.getByLabel('Font size (pt)');
    const caretHeight = async (): Promise<number> =>
        (await page.locator('.caret').boundingBox())?.height ?? 0;
    await press(page, 'Control+End');
    await expect(size).toHaveValue(/^12(\.0+)?$/);
    const small = await caretHeight();

    await press(page, 'Enter');
    await page.keyboard.type('word ');
    await settle(page);
    await expect(size).toHaveValue(/^12(\.0+)?$/);
    await page.keyboard.type('نص');
    await settle(page);
    await expect(size).toHaveValue(/^24(\.0+)?$/);
    expect(await caretHeight()).toBeGreaterThan(1.5 * small);
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(runs(xml)).toEqual(['word نص', 'word [نص]']);
});
