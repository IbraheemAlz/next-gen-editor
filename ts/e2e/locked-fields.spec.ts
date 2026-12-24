import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, setClock, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issue #1205 — a field locked in Word (Ctrl+F11, `w:fldLock`): the date of a
 * contract stays the date of the contract. The page, F9 and the saved file
 * used to say today's. `__dispatch` only opens, saves and reads back. */

const dispatch = (page: Page, cmd: unknown): Promise<any> =>
    page.evaluate((c) => (window as any).__dispatch(c), cmd);

const dated = (label: string, lock: string): string =>
    [
        `<w:p><w:r><w:t xml:space="preserve">${label} </w:t></w:r>`,
        `<w:r><w:fldChar w:fldCharType="begin"${lock}/></w:r>`,
        '<w:r><w:instrText xml:space="preserve"> DATE \\@ "d MMMM yyyy" </w:instrText></w:r>',
        '<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1 January 2020</w:t></w:r>',
        '<w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>',
    ].join('');

const FILE = documentXml(dated('Signed', ' w:fldLock="1"') + dated('Printed', ''));

async function open(page: Page, document: string): Promise<void> {
    const type = await page.evaluate(
        async (arr: number[]) => {
            const evt = await (window as any).__dispatch({
                type: 'OPEN_DOCUMENT',
                bytes: new Uint8Array(arr),
                format: 'docx',
                name: 'contract.docx',
            });
            return evt.type as string;
        },
        Array.from(storedDocx(document)),
    );
    expect(type).toBe('DOCUMENT_LOADED');
    await settle(page);
}

async function savedXml(page: Page): Promise<string> {
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : null;
    });
    expect(saved, 'SAVE_DOCX succeeds').not.toBeNull();
    return readZipEntry(new Uint8Array(saved!), 'word/document.xml');
}

test('a locked date stays the date it was, one without a lock is today (#1205)', async ({
    page,
}) => {
    await boot(page);
    await setClock(page, [2026, 12, 24], [9, 5, 0]);
    await open(page, FILE);

    /* A save without an edit: the locked field is what it was. */
    const [signed, printed] = (await savedXml(page)).split('</w:p>') as [string, string];
    expect(signed).toBe(FILE.split('</w:p>')[0]);
    expect(printed).toContain('24 December 2026');

    /* The caret in the locked date, F9: only the other one is updated. */
    await page.locator('textarea').first().focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await page.keyboard.press('F9');
    await expect
        .poll(() => documentText(page))
        .toBe('Signed 1 January 2020\nPrinted 24 December 2026');

    /* Everything is up to date now: another F9 is no step to undo. */
    const depth = async (): Promise<number> =>
        (await dispatch(page, { type: 'SELECT_ALL' })).undo_depth;
    const steps = await depth();
    await page.keyboard.press('F9');
    await settle(page);
    expect(await depth()).toBe(steps);

    /* The lock is saved with an edit in the same paragraph, too. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('Now ');
    await settle(page);
    const edited = await savedXml(page);
    expect(edited.match(/w:fldLock="1"/g)).toHaveLength(1);
    expect(edited).toContain('1 January 2020');
});
