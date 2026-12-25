import { test, expect } from '@playwright/test';
import { copyKeys, count, editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import { documentText, settle } from './helpers/editor';
import { openDocx } from './helpers/tables';

/* Issue #1002 — a copied page number, caption number, date or table of
 * contents is one where it is pasted: F9 and Word go on updating it. */

test.use({ viewport: { width: 1280, height: 1400 } });

const field = (code: string, result: string): string =>
    '<w:r><w:fldChar w:fldCharType="begin"/></w:r>' +
    `<w:r><w:instrText xml:space="preserve"> ${code} </w:instrText></w:r>` +
    '<w:r><w:fldChar w:fldCharType="separate"/></w:r>' +
    `<w:r><w:t>${result}</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>`;
const text = (t: string): string => `<w:r><w:t xml:space="preserve">${t}</w:t></w:r>`;
const BODY =
    `<w:p>${text('Figure ')}${field('SEQ Figure \\* ARABIC', '8')}${text(' of ')}` +
    `${field('NUMPAGES', '9')}</w:p>` +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';

test('fields copied with the keyboard count on, here and in another document', async ({
    context,
}) => {
    const a = await editorPage(context);
    await openDocx(a, 'fields.docx', storedDocx(documentXml(BODY)));
    await a.locator('textarea').first().focus();
    await a.keyboard.press('Control+a');
    const copied = await copyKeys(a, 'Figure');
    /* The number of pages is the page's, not the file's (issue #854). */
    expect(copied['text/plain']).toBe('Figure 8 of 1');

    await a.keyboard.press('Control+End');
    await a.keyboard.press('Enter');
    await pasteKeys(a);
    expect(count(await savedXml(a), 'SEQ Figure')).toBe(2);
    await a.keyboard.press('Control+a');
    await a.keyboard.press('F9');
    await settle(a);
    expect(await documentText(a)).toBe('Figure 1 of 1\nFigure 2 of 1');

    const b = await editorPage(context);
    await pasteKeys(b);
    const xml = await savedXml(b);
    expect(count(xml, 'SEQ Figure')).toBe(1);
    expect(count(xml, 'NUMPAGES')).toBe(1);
    await b.keyboard.press('Control+a');
    await b.keyboard.press('F9');
    await settle(b);
    expect(await documentText(b)).toBe('Figure 1 of 1');
});

test("Word's fields come as fields; what would reach out of the document as text", async ({
    context,
}) => {
    const page = await editorPage(context);
    const begin = (code: string): string =>
        "<!--[if supportFields]><span style='mso-element:field-begin'></span>" +
        `${code}<span style='mso-element:field-separator'></span><![endif]-->`;
    const end = "<!--[if supportFields]><span style='mso-element:field-end'></span><![endif]-->";
    await putOnClipboard(
        page,
        `<html><body><p class=MsoNormal>on ${begin(' PAGE ')}<span>3</span>${end} and ` +
            `${begin(' INCLUDETEXT "c:\\\\private.txt" ')}<span>shown</span>${end}</p></body></html>`,
        'on 3 and shown',
    );
    await pasteKeys(page);
    const xml = await savedXml(page);
    expect(count(xml, /<w:instrText[^>]*>\s*PAGE\s*</)).toBe(1);
    expect(xml).not.toContain('INCLUDETEXT');
    expect(xml).not.toContain('private');
    /* It stands on page 1 here, and says so. */
    expect(await documentText(page)).toBe('on 1 and shown');
});
