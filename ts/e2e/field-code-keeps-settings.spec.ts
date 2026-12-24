import { expect, test, type Page } from '@playwright/test';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, openTab, settle } from './helpers/editor';
import { openThroughFileMenu, partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issue #274 - "Edit code" changes the code of a field and nothing else of it:
 * the settings of a form field, the bookmark of its name, a locked field and a
 * field that is one element come back out of the file as they went in.
 *
 * Every step is a real click or key; `__dispatch` only measures where a
 * character is. */

const run = (content: string, rsid = '00A1B2C3'): string =>
    `<w:r w:rsidR="${rsid}">${content}</w:r>`;
const text = (t: string): string => `<w:t xml:space="preserve">${t}</w:t>`;

const form = (code: string): string =>
    run(
        '<w:fldChar w:fldCharType="begin"><w:ffData><w:name w:val="City"/><w:enabled/>' +
            '<w:calcOnExit w:val="0"/><w:textInput><w:maxLength w:val="12"/></w:textInput>' +
            '</w:ffData></w:fldChar>',
    ) +
    '<w:bookmarkStart w:id="3" w:name="City"/>' +
    run(`<w:instrText xml:space="preserve"> ${code} </w:instrText>`, '00D4E5F6') +
    run('<w:fldChar w:fldCharType="separate"/>') +
    run(text('Riyadh')) +
    run('<w:fldChar w:fldCharType="end"/>') +
    '<w:bookmarkEnd w:id="3"/>';
const simple = (code: string): string =>
    `<w:fldSimple w:instr=" ${code} " w:fldLock="true">${run(text('7'))}</w:fldSimple>`;

const body = (formCode: string, simpleCode: string): string =>
    `<w:p>${run(text('City: '))}${form(formCode)}</w:p>` +
    `<w:p>${run(text('Pages: '))}${simple(simpleCode)}</w:p><w:p>${run(text('The end.'))}</w:p>`;

async function editCode(page: Page, line: number, at: number, code: string): Promise<void> {
    const rect = await caretRectAt(page, block(line), at);
    const p = await client(page, rect.x, rect.y + rect.h / 2);
    await caretRectAt(page, block(2), 0);
    await page.mouse.click(p.x, p.y);
    await settle(page);
    await openTab(page, 'References');
    const chip = page.locator('.nge-fields__chip');
    await chip.getByRole('button', { name: 'Edit code' }).click();
    await page.getByRole('dialog', { name: 'Field code' }).getByRole('textbox').fill(code);
    await page.getByRole('button', { name: 'Apply', exact: true }).click();
    await settle(page);
    await expect(chip).toHaveAttribute('title', code);
}

const savedBody = async (page: Page): Promise<string> => {
    const xml = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    return xml.slice(xml.indexOf('<w:body>') + '<w:body>'.length, xml.indexOf('</w:body>'));
};

test('an edited code keeps the settings of its field, and Undo brings the old one back', async ({
    page,
}) => {
    await boot(page);
    await openDocx(
        page,
        'fields.docx',
        storedDocx(documentXml(body('FORMTEXT', 'NUMPAGES'))),
    );
    await editCode(page, 0, 'City: Ri'.length, 'FORMTEXT \\* Upper');
    await editCode(page, 1, 'Pages: 7'.length, 'NUMPAGES \\* roman');

    const saved = await saveThroughFileMenu(page);
    const xml = partXml(saved, 'word/document.xml');
    const [cityLine] = body('FORMTEXT \\* Upper', '').split('<w:p>').slice(1, 2);
    expect(xml).toContain(`<w:p>${cityLine}`);
    /* A save writes the value of today into a page count. */
    expect(xml).toContain('<w:fldSimple w:instr=" NUMPAGES \\* roman " w:fldLock="true">');

    await openThroughFileMenu(page, saved);
    await editCode(page, 0, 'City: Ri'.length, 'FORMTEXT');
    expect(await savedBody(page)).toContain(form('FORMTEXT'));
    await page.locator('textarea').first().focus();
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await savedBody(page)).toContain(form('FORMTEXT \\* Upper'));
});
