import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, setClock, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';

/* Issue #697 — field-audit fixes that show in the editor, through the REAL
 * UI (the field chip's "Edit code" editor, F9 on the hidden textarea):
 *
 *  - the code-view spelling `{ NUMPAGES }` typed into the editor is stored
 *    as `NUMPAGES` (it used to keep its braces: keyword `{`, a field no
 *    pass understands);
 *  - a paragraph-local field cannot be turned into a TOC (it would never
 *    generate and F9 would call it current): the edit is refused with the
 *    "not supported here" toast and the code is unchanged;
 *  - F9 reaches a DATE field in a table NESTED in a table (the restamp
 *    walked one cell level only).
 *
 * `__dispatch` only sets up (documents, caret) and reads
 * back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const pos = (block: number, offset: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: block }] },
    offset,
});

async function editCode(page: Page, code: string): Promise<void> {
    const chip = page.locator('.nge-fields__chip');
    await openTab(page, 'References');
    await chip.getByRole('button', { name: 'Edit code' }).click();
    await page.getByRole('dialog', { name: 'Field code' }).getByRole('textbox').fill(code);
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    await settle(page);
}

test('the field-code editor unwraps { CODE } and refuses turning a page field into a TOC (#697)', async ({
    page,
}) => {
    await boot(page);
    const opened = await dispatch(page, {
        type: 'OPEN_DOCUMENT',
        bytes: new TextEncoder().encode('Page '),
        format: 'plain_text',
        name: 'codes.txt',
    });
    expect(opened.type).toBe('DOCUMENT_LOADED');
    const at = pos(0, 5);
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await settle(page);
    await (await ribbonTool(page, 'Insert', 'Field')).click();
    await page.getByRole('menuitem', { name: 'Page Number', exact: true }).click();
    const chip = page.locator('.nge-fields__chip');
    await expect(chip).toHaveAttribute('title', 'PAGE');

    /* `{ NUMPAGES }` — Word's Alt+F9 spelling — is stored without braces. */
    await editCode(page, '{ NUMPAGES \\* Arabic }');
    await expect(chip).toHaveAttribute('title', 'NUMPAGES \\* Arabic');
    await expect(chip.locator('.nge-fields__chip-key')).toHaveText('NUMPAGES');

    /* A local field cannot become a TOC: refused, visibly, nothing changed. */
    await editCode(page, 'TOC \\o "1-3"');
    await expect(page.locator('.nge-toast [data-nge-toast="error"]')).toContainText(
        'not supported here',
    );
    await expect(chip).toHaveAttribute('title', 'NUMPAGES \\* Arabic');
});

/** A DATE field (stale cached result) in a table nested in a table. */
const NESTED = [
    '<w:tbl><w:tblPr><w:tblW w:w="6000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="6000"/></w:tblGrid>',
    '<w:tr><w:tc><w:tcPr><w:tcW w:w="6000" w:type="dxa"/></w:tcPr>',
    '<w:tbl><w:tblPr><w:tblW w:w="5000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="5000"/></w:tblGrid>',
    '<w:tr><w:tc><w:tcPr><w:tcW w:w="5000" w:type="dxa"/></w:tcPr>',
    '<w:p><w:r><w:t xml:space="preserve">On </w:t></w:r>',
    '<w:r><w:fldChar w:fldCharType="begin"/></w:r>',
    '<w:r><w:instrText xml:space="preserve"> DATE \\@ "d MMMM yyyy" </w:instrText></w:r>',
    '<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1 January 2000</w:t></w:r>',
    '<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>',
    '</w:tc></w:tr></w:tbl><w:p/></w:tc></w:tr></w:tbl>',
    '<w:p><w:r><w:t>After</w:t></w:r></w:p>',
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>',
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>',
].join('');

test('F9 updates a DATE field inside a nested table (#697)', async ({ page }) => {
    await boot(page);
    await setClock(page, [2026, 11, 27]);
    const bytes = Array.from(storedDocx(documentXml(NESTED)));
    const type = await page.evaluate(async (arr: number[]) => {
        const evt = await (window as any).__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new Uint8Array(arr),
            format: 'docx',
            name: 'nested.docx',
        });
        return evt.type as string;
    }, bytes);
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
    /* As the page says it (issue #854), the file keeps the old one till F9. */
    expect(await documentText(page)).toContain('On 27 November 2026');
    const steps = async (): Promise<number> =>
        (await dispatch(page, { type: 'SELECT_ALL' })).undo_depth;
    const before = await steps();

    /* F9 on the editor's hidden textarea, caret in the body. */
    const at = pos(1, 0);
    await dispatch(page, { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
    await page.locator('textarea').first().focus();
    await page.keyboard.press('F9');
    await expect.poll(steps, 'F9 has written the date').toBe(before + 1);
    expect(await documentText(page)).toContain('On 27 November 2026');
});
