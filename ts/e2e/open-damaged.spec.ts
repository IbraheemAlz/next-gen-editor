import { test, expect } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { expectNoMessage, toast } from './helpers/messages';

/* Issue #491 (item 2) - a package whose main part is beyond a faithful
 * repair (#483: here a SECOND root element behind the real one) is refused
 * with the typed `Event::Error { kind: 'DocumentUnreadable' }` through the
 * real shell + worker + WASM engine, not an untyped error the user never
 * sees. The File menu's open banner (the surface `PackageTooLarge` uses)
 * says the document is damaged and names the part and what is wrong - never
 * the document's own text; the Dev HUD's "Last error" row records the kind;
 * the previous document stays open (issue #341). */

const BODY = (text: string) => `<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`;

/** `word/document.xml` with a second `<w:document>` root appended (its XML
 *  declaration dropped, so the root count is the only defect). */
const TWO_ROOT_DOCX = (() => {
    const first = documentXml(BODY('zzfirstsecret'));
    const second = documentXml(BODY('zzsecondsecret')).replace(/^<\?xml[^>]*\?>/, '');
    return storedDocx(first + second);
})();

test('a damaged .docx is refused with a visible typed message; the document stays', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await page.evaluate(async () => {
        const dispatch = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'previous document' });
    });
    const before = await documentText(page);
    expect(before).toContain('previous document');

    /* The real File -> Open flow. */
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'damaged.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(TWO_ROOT_DOCX),
    });

    const banner = page.locator('.nge-fm__error');
    await expect(banner).toContainText('This document is damaged and cannot be opened');
    await expect(banner).toContainText('word/document.xml');
    await expect(banner).toContainText('second root element');
    /* The part name and the defect, never the document's own text. */
    await expect(banner).not.toContainText('secret');
    /* The banner is the open surface; the toast is not used for this kind. */
    await expectNoMessage(toast(page));

    /* The Dev HUD's last-error row records the typed kind. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Shift+D');
    const row = page.locator('.nge-hud__lasterror');
    await expect(row).toBeVisible();
    await expect(row).toContainText('DocumentUnreadable');

    /* Still the previous document, and the worker never trapped. */
    expect(await documentText(page)).toBe(before);
    await expect(page.locator('.nge-trap')).toHaveCount(0);

    /* The next, intact open works (the refusal left the session usable). */
    const intact = await page.evaluate(
        async (arr: number[]) =>
            (window as any).__dispatch({
                type: 'OPEN_DOCUMENT',
                bytes: new Uint8Array(arr),
                format: 'docx',
                name: 'intact.docx',
            }),
        Array.from(storedDocx(documentXml(BODY('after the refusal')))),
    );
    expect(intact.type).toBe('DOCUMENT_LOADED');
    expect(await documentText(page)).toContain('after the refusal');
});

/* Issues #536 / #530 - a paragraph where no block may stand. Both parts
 * below stop early; the reader's EOF repair closes what is open, which
 * makes the stray `<w:p>` ENCLOSE the body (#536) or nests the second
 * paragraph inside the first (#530). Such a package used to open and its
 * zero-edit save read back the body twice / lost the outer paragraph's
 * text; it is now refused through the real File -> Open flow with the
 * damaged-document banner, naming the part and the defect, never the text.
 * Issue #564 extends it to a table cell's blocks. */
const ROOT_OPEN = documentXml('').split('<w:body>')[0] ?? '';
/** A closed, well-formed part whose body is one table holding `rows`. */
const CELL = (rows: string): string =>
    `${ROOT_OPEN}<w:body><w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="2000"/></w:tblGrid>` +
    `${rows}</w:tbl></w:body></w:document>`;
const MISPLACED = [
    {
        name: 'enclosing-body.docx',
        xml: `${ROOT_OPEN}<w:p><w:body>${BODY('zzinnersecret')}`,
        defect: 'outside the document body',
    },
    {
        name: 'nested-paragraph.docx',
        xml: `${ROOT_OPEN}<w:body><w:p><w:r><w:t>zzoutersecret</w:t></w:r>${BODY('zzinnersecret')}`,
        defect: 'inside a paragraph',
    },
    /* Issue #564 - the same rule for a table CELL's blocks (the table walker
     * used to read a `<w:p>` nested in a cell paragraph as the inner
     * paragraph only, silently dropping `zzoutersecret`; a `<w:p>` directly
     * in a `<w:tr>` was ignored). */
    {
        name: 'cell-nested-paragraph.docx',
        xml: CELL(
            `<w:tr><w:tc><w:p><w:r><w:t>zzoutersecret</w:t></w:r>` +
                `<w:smartTag w:element="x">${BODY('zzinnersecret')}</w:smartTag>` +
                `<w:r><w:t>tail</w:t></w:r></w:p></w:tc></w:tr>`,
        ),
        defect: 'inside a paragraph',
    },
    {
        name: 'row-stray-paragraph.docx',
        xml: CELL(`<w:tr>${BODY('zzstraysecret')}<w:tc>${BODY('cell')}</w:tc></w:tr>`),
        defect: 'outside a table cell',
    },
];

test('a paragraph where no block may stand is refused as damaged; the document stays', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await boot(page);
    await page.evaluate(async () => {
        const dispatch = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'previous document' });
    });
    const before = await documentText(page);
    expect(before).toContain('previous document');

    const banner = page.locator('.nge-fm__error');
    for (const { name, xml, defect } of MISPLACED) {
        await page.locator('.nge-fm input[type="file"]').setInputFiles({
            name,
            mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
            buffer: Buffer.from(storedDocx(xml)),
        });
        await expect(banner).toContainText('This document is damaged and cannot be opened');
        await expect(banner).toContainText('word/document.xml');
        await expect(banner).toContainText(defect);
        await expect(banner).not.toContainText('secret');
        expect(await documentText(page)).toBe(before);
    }
    await expect(page.locator('.nge-trap')).toHaveCount(0);
});
