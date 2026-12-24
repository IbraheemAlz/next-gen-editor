import { test, expect, type Page } from '@playwright/test';
import { editorPage, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import { settle } from './helpers/editor';
import { decideAll, setTracking } from './helpers/review';
import { openDocx } from './helpers/tables';

/* Issue #1121 — a form filled in with Track changes on: what is typed over the
 * text of a field stays in the field, and a field that a decision empties
 * shows its prompt again. By the keys and the Review tab. */

const PROMPT = 'Click or tap here to enter text.';
const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const field = (id: number, flag: string, text: string): string =>
    `<w:sdt><w:sdtPr><w:id w:val="${id}"/>${flag}<w:text/></w:sdtPr>` +
    `<w:sdtContent>${run(text)}</w:sdtContent></w:sdt>`;
const BODY =
    `<w:p>${run('Name: ')}${field(11, '', 'John Smith')}${run(' (required)')}</w:p>` +
    `<w:p>${run('City: ')}${field(12, '<w:showingPlcHdr/>', PROMPT)}${run(' .')}</w:p>` +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/></w:sectPr>';

/** What each field holds in the file that would be saved now. */
async function fields(page: Page): Promise<string[]> {
    const xml = await savedXml(page);
    return [...xml.matchAll(/<w:sdtContent>([^]*?)<\/w:sdtContent>/g)].map(([, inner]) =>
        [...inner!.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((t) => t[1]).join(''),
    );
}

async function openForm(page: Page): Promise<void> {
    await openDocx(page, 'form.docx', storedDocx(documentXml(BODY)));
    await setTracking(page, true);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 'Name: '.length; i++) await page.keyboard.press('ArrowRight');
    for (let i = 0; i < 'John Smith'.length; i++) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
}

test('a name typed over the one in a field is in the field once it is accepted', async ({
    context,
}) => {
    const page = await editorPage(context);
    await openForm(page);
    await page.keyboard.type('Ann');
    await settle(page);
    await decideAll(page, 'Accept');
    expect(await fields(page)).toEqual(['Ann', PROMPT]);
    await expect(page.locator('.a11y-mirror')).toContainText('Name: Ann (required)');
});

test('an emptied field shows its prompt again', async ({ context }) => {
    const page = await editorPage(context);
    await openForm(page);
    await page.keyboard.press('Delete');
    await settle(page);
    await decideAll(page, 'Accept');
    expect(await fields(page)).toEqual([PROMPT, PROMPT]);

    /* Typed into the prompt, and the change rejected. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+End');
    for (let i = 0; i < ' .'.length; i++) await page.keyboard.press('ArrowLeft');
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('Riyadh');
    await settle(page);
    expect(await fields(page)).toEqual([PROMPT, 'Riyadh']);
    await decideAll(page, 'Reject');
    expect(await fields(page)).toEqual([PROMPT, PROMPT]);
});
