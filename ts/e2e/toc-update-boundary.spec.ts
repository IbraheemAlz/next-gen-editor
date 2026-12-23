import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issue #696 — F9 on a Word table of contents whose field END opens the
 * first heading's paragraph (Word's shape once the empty closing paragraph
 * was deleted), through the REAL key handler (F9 on the hidden textarea).
 * Regeneration used to remove that heading paragraph and append its text
 * after the last entry's page number in `TOC N` style; it also flattened
 * the text before the TOC to plain text and dropped bookmarks inside the
 * old result. Now only the result is replaced: the heading stays a heading
 * (and is listed), the caret in it stays put, the bold lead keeps its run,
 * and the user bookmark from the old result survives in the saved file.
 *
 * `__dispatch` only opens the fixture, places the caret (setup) and reads
 * back (document text, the saved package). */

const W_TOC = [
    '<w:p><w:pPr><w:pStyle w:val="TOC1"/></w:pPr>',
    '<w:r><w:rPr><w:b/></w:rPr><w:t xml:space="preserve">Lead </w:t></w:r>',
    '<w:r><w:fldChar w:fldCharType="begin"/></w:r>',
    '<w:r><w:instrText xml:space="preserve"> TOC \\o "1-3" \\h \\z \\u </w:instrText></w:r>',
    '<w:r><w:fldChar w:fldCharType="separate"/></w:r>',
    '<w:hyperlink w:anchor="_Toc111"><w:r><w:t>Old</w:t></w:r><w:r><w:tab/></w:r><w:r><w:t>9</w:t></w:r></w:hyperlink></w:p>',
    '<w:p><w:pPr><w:pStyle w:val="TOC2"/></w:pPr><w:bookmarkStart w:id="5" w:name="_Ref5"/>',
    '<w:r><w:t>Stale</w:t></w:r><w:bookmarkEnd w:id="5"/></w:p>',
    '<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:fldChar w:fldCharType="end"/></w:r>',
    '<w:bookmarkStart w:id="0" w:name="_Toc111"/><w:r><w:t>Alpha</w:t></w:r><w:bookmarkEnd w:id="0"/></w:p>',
    '<w:p><w:pPr><w:pStyle w:val="Heading2"/></w:pPr><w:r><w:t>Beta</w:t></w:r></w:p>',
    '<w:p><w:r><w:t>Body text.</w:t></w:r></w:p>',
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>',
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>',
].join('');

const pos = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

async function openToc(page: Page): Promise<void> {
    const bytes = Array.from(storedDocx(documentXml(W_TOC)));
    const type = await page.evaluate(async (arr: number[]) => {
        const evt = await (window as any).__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new Uint8Array(arr),
            format: 'docx',
            name: 'toc.docx',
        });
        return evt.type as string;
    }, bytes);
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

/** Record every `SELECTION_CHANGED` the client sees (the F9 reply too). */
async function watchSelection(page: Page): Promise<void> {
    await page.evaluate(() => {
        const log: any[] = [];
        (window as any).__selLog = log;
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') log.push(e);
        });
    });
}

async function lastSelection(
    page: Page,
): Promise<{ block: number; offset: number; style: string | null; count: number }> {
    await settle(page);
    return page.evaluate(() => {
        const log = (window as any).__selLog as any[];
        const e = log[log.length - 1];
        return {
            block: e.range.end.path.steps[0].idx as number,
            offset: e.range.end.offset as number,
            style: (e.paragraph_style_id as string | undefined) ?? null,
            count: log.length,
        };
    });
}

test('F9 rebuilds only the TOC result: the heading holding the field end, the lead text and inner bookmarks survive (#696)', async ({
    page,
}) => {
    await boot(page);
    await openToc(page);
    await watchSelection(page);
    expect(await documentText(page)).toBe('Lead Old\t9\nStale\nAlpha\nBeta\nBody text.');

    /* Setup: the caret inside the heading that holds the field end. */
    const at = pos(2, 2);
    await page.evaluate(
        (p) => (window as any).__dispatch({ type: 'SET_SELECTION', range: { start: p, end: p }, caret: p }),
        at,
    );
    const before = await lastSelection(page);
    expect(before.style).toBe('Heading1');

    /* F9 on the editor's hidden textarea. */
    await page.locator('textarea').first().focus();
    await page.keyboard.press('F9');
    await expect.poll(async () => (await lastSelection(page)).count).toBeGreaterThan(before.count);
    const after = await lastSelection(page);
    expect(after.style, 'the caret is still in the Heading 1 paragraph').toBe('Heading1');
    expect([after.block, after.offset], 'the caret stays in the heading').toEqual([2, 2]);

    /* Both headings are listed; the heading stays its own paragraph. */
    expect(await documentText(page)).toBe('Lead Alpha\t1\nBeta\t1\nAlpha\nBeta\nBody text.');

    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(saved, 'SAVE_DOCX succeeds').not.toBeNull();
    const xml = readZipEntry(new Uint8Array(saved!), 'word/document.xml');
    /* The heading paragraph is written as it was read. */
    expect(xml).toContain(
        '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:fldChar w:fldCharType="end"/></w:r>' +
            '<w:bookmarkStart w:id="0" w:name="_Toc111"/><w:r><w:t>Alpha</w:t></w:r>',
    );
    /* The user bookmark from inside the old result survives; the stale
       entry text does not. */
    expect(xml).toContain('<w:bookmarkStart w:id="5" w:name="_Ref5"/>');
    expect(xml).toContain('<w:bookmarkEnd w:id="5"/>');
    expect(xml).not.toContain('Stale');
    /* The lead keeps its bold run, ahead of the field's begin. */
    const lead = xml.indexOf('<w:t xml:space="preserve">Lead </w:t>');
    expect(lead).toBeGreaterThan(-1);
    expect(xml.lastIndexOf('<w:b/>', lead)).toBeGreaterThan(xml.lastIndexOf('<w:p', lead));
    expect(lead).toBeLessThan(xml.indexOf('w:fldCharType="begin"'));
});
