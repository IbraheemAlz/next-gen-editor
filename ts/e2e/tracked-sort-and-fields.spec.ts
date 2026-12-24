import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { saveFile } from './helpers/files';
import { decideAll, reviewRows, setTracking } from './helpers/review';
import { openDocx, p, tbl } from './helpers/tables';

/* Issue #1095 - with Track changes on, a sorted table, fields brought up to
 * date (F9) and a field with another code are changes like any other: the
 * review pane lists them, Reject all gives back the file that was opened,
 * Accept all what the command makes without review mode. Real clicks and keys;
 * the evidence is the file File -> Save writes. */

const INPUT = 'textarea[data-nge-hidden-input]';
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/></w:sectPr>';

const text = (t: string) => `<w:r><w:t xml:space="preserve">${t}</w:t></w:r>`;
const mark = (kind: string) => `<w:r><w:fldChar w:fldCharType="${kind}"/></w:r>`;
const field = (code: string, result: string) =>
    `${mark('begin')}<w:r><w:instrText xml:space="preserve"> ${code} </w:instrText></w:r>` +
    `${mark('separate')}${text(result)}${mark('end')}`;

/** Boot on a document of `body`, the keyboard in the page. */
async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'reviewed.docx', storedDocx(documentXml(body + SECTION)));
    await page.locator(INPUT).focus();
}

const saved = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');
const recorded = /<w:(ins|del)\b/;

/** Do `edit` with review mode on and take it back, then once more and keep
 *  it: the file as it was opened, and the file the plain command makes. */
async function reviewed(
    page: Page,
    edit: () => Promise<void>,
    listed: (marked: string) => Promise<void>,
): Promise<string> {
    const before = await saved(page);
    await setTracking(page, true);
    await edit();
    await expect(reviewRows(page)).not.toHaveCount(0);
    const marked = await saved(page);
    expect(marked).toMatch(recorded);
    await listed(marked);
    await decideAll(page, 'Reject');
    expect(await saved(page)).toBe(before);

    await edit();
    await decideAll(page, 'Accept');
    const accepted = await saved(page);
    expect(accepted).not.toMatch(recorded);
    expect(accepted).not.toBe(before);
    return accepted;
}

test('a table sorted with Track changes on is recorded row by row', async ({ page }) => {
    const names = ['pear', 'Apple', 'kiwi'];
    await open(page, p('Fruit:') + tbl([4000], names.map((name) => [p(name)])) + p('That is all.'));
    const order = (xml: string) =>
        [...xml.matchAll(/<w:tr[ >].*?<\/w:tr>/gs)].map(
            (row) => (row[0].match(/<w:(?:t|delText)(?: [^>]*)?>([^<]*)</) ?? [])[1],
        );
    const sort = async () => {
        await page.locator(INPUT).focus();
        await page.keyboard.press('Control+Home');
        await page.keyboard.press('ArrowDown');
        await settle(page);
        await openTab(page, 'Table');
        await page.getByRole('button', { name: 'Table layout', exact: true }).click();
        await page.getByRole('menuitem', { name: 'Sort…', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Sort' });
        await dialog.getByRole('button', { name: 'OK' }).click();
        await expect(dialog).toBeHidden();
        await settle(page);
    };
    const accepted = await reviewed(page, sort, async (marked) => {
        /* The row that moved stands at its old place, deleted, and at its new. */
        expect(order(marked)).toEqual(['pear', 'Apple', 'kiwi', 'pear']);
        await expect(reviewRows(page).first()).toContainText('row');
    });
    expect(order(accepted)).toEqual(['Apple', 'kiwi', 'pear']);
});

const FIGURE =
    `<w:p><w:bookmarkStart w:id="1" w:name="_Ref1"/>${text('Figure ')}` +
    `${field('SEQ Figure \\* ARABIC', '7')}<w:bookmarkEnd w:id="1"/>${text(': Boats')}</w:p>` +
    `<w:p>${text('See ')}${field('REF _Ref1 \\h', 'Figure 7')}${text('.')}</w:p>`;

test('F9 with Track changes on records what the fields say now', async ({ page }) => {
    await open(page, FIGURE);
    const update = async () => {
        await page.locator(INPUT).focus();
        await page.keyboard.press('F9');
        await settle(page);
    };
    const accepted = await reviewed(page, update, async (marked) => {
        expect(marked).toMatch(/<w:delText[^>]*>7<\/w:delText>/);
        expect(marked).toMatch(/<w:delText[^>]*>Figure 7<\/w:delText>/);
    });
    expect(accepted).not.toContain('7<');
    expect(accepted).toContain('Figure 1');
});

const chip = (page: Page) => page.locator('.nge-fields__chip');
const editButton = (page: Page) => chip(page).getByRole('button', { name: 'Edit code' });

test('a field with another code is recorded', async ({ page }) => {
    await open(page, FIGURE);
    const recode = async () => {
        await page.locator(INPUT).focus();
        for (const key of ['Control+Home', 'ArrowDown', 'End', 'ArrowLeft']) {
            await page.keyboard.press(key);
        }
        await settle(page);
        await openTab(page, 'References');
        await expect(chip(page)).toHaveAttribute('title', 'REF _Ref1 \\h');
        await editButton(page).click();
        const code = page.getByRole('dialog', { name: 'Field code' }).getByRole('textbox');
        await code.fill('PAGEREF _Ref1');
        await page.getByRole('button', { name: 'Apply', exact: true }).click();
        await settle(page);
        await expect(chip(page)).toHaveAttribute('title', 'PAGEREF _Ref1');
    };
    const accepted = await reviewed(page, recode, async (marked) => {
        expect(marked).toMatch(/<w:delInstrText[^>]*> REF _Ref1/);
        expect(marked).toMatch(/<w:instrText[^>]*>\s*PAGEREF _Ref1/);
    });
    expect(accepted).not.toContain(' REF _Ref1');
});

test('the code of a table of contents is closed while Track changes is on', async ({ page }) => {
    const toc =
        `<w:p>${mark('begin')}<w:r><w:instrText xml:space="preserve"> TOC \\o "1-3" </w:instrText></w:r>` +
        `${mark('separate')}${text('Boats')}</w:p><w:p>${mark('end')}</w:p>`;
    await open(page, toc + p('Behind it.'));
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowRight');
    await openTab(page, 'References');
    await expect(editButton(page)).toBeEnabled();
    await setTracking(page, true);
    await openTab(page, 'References');
    await expect(editButton(page)).toBeDisabled();
    await expect(editButton(page)).toHaveAttribute('title', /Track Changes/);
    await (await ribbonTool(page, 'Review', 'Track changes')).click();
    await openTab(page, 'References');
    await expect(editButton(page)).toBeEnabled();
});
