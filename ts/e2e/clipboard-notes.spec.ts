import { test, expect, type Locator, type Page } from '@playwright/test';
import { copyKeys, editorPage, firePaste, pasteKeys, savedXml } from './helpers/clipboard';
import { ribbonTool, settle } from './helpers/editor';

/* Issue #1086 — a cut or copied footnote left only its number behind: the note
 * was gone, and in another document the number meant nothing. */

/** The footnotes a screen reader finds, in the order of the text. */
const footnotes = (page: Page): Locator =>
    page.locator('.a11y-mirror > [role="doc-footnote"] p');

async function press(page: Page, key: string, times = 1): Promise<void> {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
}

/** A footnote behind the caret, `plain` and `bold` in it. */
async function writeNote(page: Page, plain: string, bold: string): Promise<void> {
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    const close = page.getByRole('button', { name: 'Close footnote editing' });
    await expect(close).toBeVisible();
    await page.keyboard.type(plain);
    await press(page, 'Control+b');
    await page.keyboard.type(bold);
    await close.click();
    await expect(close).toHaveCount(0);
    await settle(page);
}

test('a cut footnote is one again where it is pasted, in one step', async ({ context }) => {
    test.setTimeout(90_000);
    const page = await editorPage(context, 'Alpha beta gamma');
    await press(page, 'ArrowLeft', ' gamma'.length);
    await writeNote(page, 'See ', 'the book');
    await expect(footnotes(page)).toHaveText(['1 See the book']);

    /* "beta" and its number. */
    await press(page, 'Home');
    await press(page, 'ArrowRight', 'Alpha '.length);
    await press(page, 'Shift+ArrowRight', 'beta1'.length);
    await copyKeys(page, 'the book', 'Control+x');
    await expect(footnotes(page)).toHaveCount(0);

    await press(page, 'End');
    await pasteKeys(page);
    await expect(footnotes(page)).toHaveText(['1 See the book']);
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('Alpha  gammabeta1');
    const body = await savedXml(page);
    const id = body.match(/<w:footnoteReference w:id="(\d+)"\/>/)?.[1];
    expect(id, body).toBeDefined();
    const notes = await savedXml(page, 'word/footnotes.xml');
    const note = notes.match(new RegExp(`<w:footnote w:id="${id}">.*?</w:footnote>`, 's'))?.[0];
    expect(note).toContain('<w:footnoteRef/>');
    expect(note).toMatch(/<w:b\/>.*the book/s);

    await press(page, 'Control+z');
    await expect(footnotes(page)).toHaveCount(0);
    await press(page, 'Control+y');
    await expect(footnotes(page)).toHaveText(['1 See the book']);
});

test('in another document a copy has a note of its own', async ({ context }) => {
    test.setTimeout(90_000);
    const a = await editorPage(context, 'Alpha');
    await writeNote(a, 'From ', 'the first');
    /* The whole paragraph, its end too. */
    await press(a, 'Enter');
    await press(a, 'Control+Home');
    await press(a, 'Shift+ArrowDown');
    await copyKeys(a, 'the first');

    const b = await editorPage(context, 'Mine');
    await writeNote(b, 'From ', 'here');
    await press(b, 'Home');
    await pasteKeys(b);
    await expect(footnotes(b)).toHaveText(['1 From the first', '2 From here']);
    await expect(b.locator('.a11y-mirror > p')).toHaveText(['Alpha1', 'Mine2']);
    /* Writing in the pasted one changes no other. */
    await press(b, 'Control+Home');
    await pasteKeys(b);
    await expect(footnotes(b)).toHaveText([
        '1 From the first',
        '2 From the first',
        '3 From here',
    ]);
});

/* Word's own markup, from memory: the notes stand behind the text. */
test('a footnote copied in Word is a footnote', async ({ context }) => {
    test.setTimeout(60_000);
    const page = await editorPage(context, 'Before ');
    const number = (to: string, name: string): string =>
        `<a style='mso-footnote-id:ftn1' href="#${to}" name="${name}" title="">` +
        `<span class=MsoFootnoteReference><span style='mso-special-character:footnote'>` +
        `<![if !supportFootnotes]><span class=MsoFootnoteReference>[1]</span><![endif]>` +
        `</span></span></a>`;
    const html =
        `<html xmlns:o="urn:schemas-microsoft-com:office:office"><body><!--StartFragment-->` +
        `<p class=MsoNormal>A word${number('_ftn1', '_ftnref1')} more<o:p></o:p></p>` +
        `<div style='mso-element:footnote-list'><![if !supportFootnotes]><br clear=all>` +
        `<hr align=left size=1 width="33%"><![endif]>` +
        `<div style='mso-element:footnote' id=ftn1><p class=MsoFootnoteText>` +
        `${number('_ftnref1', '_ftn1')} What <i>Word</i> says<o:p></o:p></p></div></div>` +
        `<!--EndFragment--></body></html>`;
    await firePaste(page, { 'text/html': html, 'text/plain': 'A word[1] more' });
    await expect(footnotes(page)).toHaveText(['1 What Word says']);
    await expect(page.locator('.a11y-mirror > p').first()).toHaveText('Before A word1 more');
});
