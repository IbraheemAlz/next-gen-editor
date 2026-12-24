import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { expect, test, type Page } from '@playwright/test';
import { editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';
import { settle } from './helpers/editor';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #1120 — Ctrl+V into a form field put the text BEHIND the field and
 * left its prompt standing: a filled form was empty for whoever reads it. */

const FIXTURE = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/content_controls.docx', import.meta.url),
    ),
);
/** `Name: [Enter your full name] (required)` of the fixture, and its last line. */
const NAME = 7;
const END = 16;

test.use({ viewport: { width: 1280, height: 1400 } });

const line = (page: Page, idx: number) => page.locator('.a11y-mirror p').nth(idx);

/** The control that holds `text`: what stands between its tags in the file. */
async function controlWith(page: Page, text: string): Promise<string> {
    const xml = await savedXml(page);
    const controls = xml.match(/<w:sdt>(?:(?!<w:sdt>)[\s\S])*?<\/w:sdt>/g) ?? [];
    return controls.find((control) => control.includes(text)) ?? '';
}

/** Click into the prompt of the name field. */
async function clickPrompt(page: Page): Promise<void> {
    const from = await caretRectAt(page, block(NAME), 'Name: '.length);
    await caretRectAt(page, block(END), 0);
    /* Measured last: showing the caret can move the page. */
    const at = await client(page, from.x, from.y + from.h / 2);
    await page.mouse.click(at.x + 20, at.y);
    await expect(page.locator('.nge-content-control__title')).toHaveText('Name');
}

test('Ctrl+V fills the form field one stands in', async ({ context }) => {
    test.setTimeout(90_000);
    const page = await editorPage(context);
    await openDocx(page, 'form.docx', FIXTURE);
    await expect(line(page, NAME)).toHaveText('Name: Enter your full name (required)');
    for (const [html, plain, text] of [
        ['<p><b>Sara</b> Ahmed</p>', 'Sara Ahmed', 'Sara Ahmed'],
        ['', 'سارة أحمد', 'سارة أحمد'],
    ] as const) {
        if (html) await putOnClipboard(page, html, plain);
        else await page.evaluate((text) => navigator.clipboard.writeText(text), plain);
        await clickPrompt(page);
        await pasteKeys(page);
        await expect(line(page, NAME)).toHaveText(`Name: ${text} (required)`);
        const control = await controlWith(page, text.split(' ')[1]!);
        expect(control).toContain('<w:sdtContent>');
        expect(control).not.toContain('showingPlcHdr');
        /* What is typed next belongs to it as well. */
        await page.keyboard.type('!');
        await expect(line(page, NAME)).toHaveText(`Name: ${text}! (required)`);
        expect(await controlWith(page, '!')).not.toBe('');
        /* One step for the typing, one for the paste: the prompt is back. */
        await page.keyboard.press('Control+z');
        await page.keyboard.press('Control+z');
        await expect(line(page, NAME)).toHaveText('Name: Enter your full name (required)');
    }
});
