import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { clickCell, INPUT, tableMenu } from './helpers/cells';
import { savedXml } from './helpers/clipboard';
import { setTracking } from './helpers/review';
import { block, caretRectsAt, drag, openDocx, p, tbl } from './helpers/tables';

/* Issue #921 - Sort on the Home tab: the selected paragraphs, by all their
 * text or by a field of it, and the rows of the table the caret is in. By real
 * clicks and keys. */

test.use({ viewport: { width: 1280, height: 1000 } });

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'sort.docx', storedDocx(documentXml(body)));
    await settle(page);
}

/** Drag from inside paragraph `from` to inside paragraph `to`, behind their
 *  first `offset` bytes. */
async function select(page: Page, from: number, to: number, offset = 1): Promise<void> {
    const at = (n: number) => ({ steps: block(n), offset });
    const [a, b] = await caretRectsAt(page, [at(from), at(to)]);
    const middle = (r: { x: number; y: number; h: number }) => ({ x: r.x, y: r.y + r.h / 2 });
    await drag(page, middle(a!), middle(b!));
}

const dialog = (page: Page): Locator => page.getByRole('dialog', { name: 'Sort' });

async function openSort(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Home', 'Sort')).click();
    await expect(dialog(page)).toBeVisible();
}

async function ok(page: Page): Promise<void> {
    await dialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
}

const lines = async (page: Page) =>
    (await documentText(page)).split('\n').filter((line) => line.trim() !== '');

test('the selected paragraphs are sorted, one Ctrl+Z puts them back', async ({ page }) => {
    await open(page, ['zoo', 'pear', 'apple', 'Fig', 'end'].map((t) => p(t)).join(''));
    /* Nothing selected: the button says what is missing. */
    await page.locator(INPUT).press('Control+Home');
    const button = await ribbonTool(page, 'Home', 'Sort');
    await expect(button).toBeDisabled();
    await expect(button).toHaveAttribute('title', /select the paragraphs/);
    await page.keyboard.press('Escape');

    await select(page, 1, 3);
    await openSort(page);
    await expect(dialog(page).getByLabel('Sort by field')).toHaveValue('-2');
    await ok(page);
    /* They stay selected: the other way round, at once. */
    await openSort(page);
    await dialog(page).getByLabel('Sort by order').selectOption('desc');
    await ok(page);
    expect(await lines(page)).toEqual(['zoo', 'pear', 'Fig', 'apple', 'end']);
    await page.locator(INPUT).press('Control+z');
    await settle(page);
    expect(await lines(page)).toEqual(['zoo', 'apple', 'Fig', 'pear', 'end']);
    await page.locator(INPUT).press('Control+z');
    await settle(page);
    expect(await lines(page)).toEqual(['zoo', 'pear', 'apple', 'Fig', 'end']);
});

test('by a field between two tabs, below a heading', async ({ page }) => {
    const row = (name: string, n: string) =>
        `<w:p><w:r><w:t>${name}</w:t><w:tab/><w:t>${n}</w:t></w:r></w:p>`;
    await open(page, row('name', 'price') + row('tea', '9') + row('milk', '10') + row('salt', '2'));
    await select(page, 0, 3);
    await openSort(page);
    await dialog(page).getByLabel('Sort by field').selectOption({ label: 'Field 2' });
    await dialog(page).getByLabel('Sort by type').selectOption('Number');
    await dialog(page).getByLabel('My list has a header row').check();
    await ok(page);
    const names = (await savedXml(page)).match(/<w:t[^>]*>(name|tea|milk|salt)</g);
    expect(names?.map((t) => t.replace(/<[^>]*>|</g, ''))).toEqual(['name', 'salt', 'tea', 'milk']);
});

test('Arabic paragraphs by a character of one’s own', async ({ page }) => {
    const ar = (t: string) =>
        `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>${t}</w:t></w:r></w:p>`;
    await open(page, ar('ثاني؛ تفاح') + ar('أول؛ برتقال') + ar('ثالث؛ أناناس'));
    await select(page, 0, 2, 2);
    await openSort(page);
    await dialog(page).getByLabel('Separate fields at').selectOption('OTHER');
    await dialog(page).getByLabel('Other separator').pressSequentially('؛');
    await dialog(page).getByLabel('Sort by field').selectOption({ label: 'Field 2' });
    await ok(page);
    expect(await lines(page)).toEqual(['ثالث؛ أناناس', 'أول؛ برتقال', 'ثاني؛ تفاح']);
});

test('in a table the rows are sorted; Track Changes closes the tool for paragraphs', async ({
    page,
}) => {
    const table = tbl([1800, 1800], [['b', '1'], ['c', '3'], ['a', '2']].map((r) => r.map((c) => p(c))));
    /* A German Word's "Table Grid": it draws no heading, whatever its name. */
    const styled = table.replace(
        '<w:tbl>',
        '<w:tbl><w:tblPr><w:tblStyle w:val="Tabellenraster"/><w:tblW w:w="3600" w:type="dxa"/></w:tblPr>',
    );
    await open(page, p('before') + styled + p('after'));
    await clickCell(page, [1, 0]);
    await openSort(page);
    await expect(dialog(page).getByLabel('My list has a header row')).not.toBeChecked();
    await expect(dialog(page).getByLabel('Sort by column')).toHaveValue('0');
    await ok(page);
    const cells = (await savedXml(page)).match(/<w:t[^>]*>[abc]</g);
    expect(cells?.map((t) => t.at(-2))).toEqual(['a', 'b', 'c']);

    /* Rows that change places are recorded (#660), paragraphs are not (#1264). */
    await setTracking(page, true);
    await expect(await ribbonTool(page, 'Home', 'Sort')).toBeEnabled();
    await page.keyboard.press('Escape');
    await expect(await tableMenu(page, 'Table layout', 'Sort…')).toBeEnabled();
    await page.keyboard.press('Escape');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Enter');
    await page.keyboard.press('Shift+ArrowUp');
    const button = await ribbonTool(page, 'Home', 'Sort');
    await expect(button).toBeDisabled();
    await expect(button).toHaveAttribute('title', /cannot be tracked/);
});
