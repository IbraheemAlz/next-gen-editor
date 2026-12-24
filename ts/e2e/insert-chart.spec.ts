import { test, expect, type Page } from '@playwright/test';
import { BLUE, GREY, ORANGE, is, lattice } from './helpers/charts';
import { boot, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';
import { dispatch, images } from './helpers/images';
import { outline, savedXml } from './helpers/outline';
import { tool } from './helpers/picture-tools';

/* Issue #947 - Insert > Chart: a kind, the sheet with Word's example numbers,
 * OK. The chart stands at the caret, selected, is drawn, saved with a workbook
 * of its own, and "Edit Data…" goes on with it. What the parts of the file say
 * is in `new_chart_tests.rs`, the places it goes into in
 * `insert_chart_tests.rs`. */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const NEW = 'Insert Chart';

const dialog = (page: Page, name = NEW) => page.getByRole('dialog', { name });
const cell = (page: Page, name: string, box = NEW) =>
    dialog(page, box).getByRole('textbox', { name, exact: true });
const button = (page: Page, name: string, box = NEW) =>
    dialog(page, box).getByRole('button', { name, exact: true });

/** What the engine says the one chart shows. */
async function told(page: Page): Promise<any> {
    const all = await images(page);
    expect(all).toHaveLength(1);
    const { path, at } = all[0]!;
    const evt = await dispatch(page, { type: 'GET_CHART', path, at, story: [] });
    expect(evt).toMatchObject({ type: 'CHART_DATA', locked: false });
    return evt.data;
}
const values = async (page: Page): Promise<unknown[][]> =>
    (await told(page)).series.map((s: any) => [s.name, ...s.values]);

/** `first line`, the caret in front of `line`; the sheet of a new `kind`. */
async function begin(page: Page, kind: string): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('first line');
    for (const _ of 'line') await page.keyboard.press('ArrowLeft');
    await settle(page);
    await (await ribbonTool(page, 'Insert', 'Chart')).click();
    await page.getByRole('menuitem', { name: kind, exact: true }).click();
    await expect(cell(page, 'Series 1, Category 1')).toBeFocused();
}

/** Every one of `colours` is seen in the one chart. */
async function expectDrawn(page: Page, colours: number[][]): Promise<void> {
    const drawn = async (): Promise<boolean[]> => {
        const [chart] = await images(page);
        const points = await lattice(page, chart!);
        return colours.map((c) => points.some((p) => is(p, c)));
    };
    await expect.poll(drawn, { timeout: 15_000 }).toEqual(colours.map(() => true));
}

test('a chart with other numbers stands at the caret, and in the file', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await begin(page, 'Column chart');
    await expect(cell(page, 'Series 1, Category 1')).toHaveValue('4.3');
    await expect(cell(page, 'Series 3, Category 4')).toHaveValue('5');
    await page.keyboard.type('8.5');
    await dialog(page).getByLabel('Title', { exact: true }).fill('Sales');
    await button(page, 'OK').click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);

    expect(outline(await savedXml(page))).toEqual(['first [chart]line']);
    expect(await values(page)).toEqual([
        ['Series 1', 8.5, 2.5, 3.5, 4.5],
        ['Series 2', 2.4, 4.4, 1.8, 2.8],
        ['Series 3', 2, 2, 3, 5],
    ]);
    expect(await told(page)).toMatchObject({ kind: 'column', title: 'Sales', legend: 'bottom' });
    await expect(page.locator('.a11y-mirror img')).toHaveAttribute('alt', 'Column chart: Sales');
    await expect(page.locator('.image-handles'), 'it is selected').toHaveCount(1);
    await expectDrawn(page, [BLUE, ORANGE, GREY]);

    /* One step, there and back. */
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await images(page)).toHaveLength(0);
    await page.keyboard.press('Control+y');
    await settle(page);
    expect((await values(page))[0]).toEqual(['Series 1', 8.5, 2.5, 3.5, 4.5]);

    /* The file has the chart, its workbook, and opens the same. */
    const saved = await saveFile(page);
    expect(readZipEntry(saved, 'word/charts/chart1.xml')).toContain('<c:v>8.5</c:v>');
    expect(readZipEntry(saved, 'word/charts/_rels/chart1.xml.rels')).toContain('.xlsx');
    await openFile(page, { name: 'again.docx', mimeType: DOCX, buffer: saved });
    expect((await values(page))[0]).toEqual(['Series 1', 8.5, 2.5, 3.5, 4.5]);
});

test('"Edit Data…" goes on with it at once', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await begin(page, 'Line chart');
    /* By keyboard alone. */
    await page.keyboard.press('Control+Enter');
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
    expect((await told(page)).kind).toBe('line');
    await (await tool(page, 'Edit Data…', 'Shape')).click();
    const EDIT = 'Edit Chart Data';
    await expect(cell(page, 'Series 1, Category 1', EDIT)).toBeFocused();
    await page.keyboard.type('7');
    await button(page, 'OK', EDIT).click();
    await expect(dialog(page, EDIT)).toHaveCount(0);
    await settle(page);
    expect((await values(page))[0]).toEqual(['Series 1', 7, 2.5, 3.5, 4.5]);
});

test('slices have an example of their own, typed numbers stay, Cancel leaves nothing', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await begin(page, 'Pie chart');
    const kind = dialog(page).getByLabel('Chart type', { exact: true });
    await expect(cell(page, 'Series 1, Category 1')).toHaveValue('8.2');
    await expect(cell(page, 'Name of series 2')).toHaveCount(0);
    await kind.selectOption('Bar chart');
    await expect(cell(page, 'Series 3, Category 4')).toHaveValue('5');
    await kind.selectOption('Doughnut chart');
    await expect(cell(page, 'Name of series 2')).toHaveCount(0);
    await cell(page, 'Series 1, Category 1').fill('9');
    await kind.selectOption('Area chart');
    await expect(cell(page, 'Series 1, Category 1')).toHaveValue('9');
    await expect(cell(page, 'Name of series 2')).toHaveCount(0);

    await button(page, 'Cancel').click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
    expect(await images(page)).toHaveLength(0);
    /* The keys are back in the text, where the caret was. */
    await page.keyboard.type('X');
    await settle(page);
    expect(outline(await savedXml(page))).toEqual(['first Xline']);
    /* The next one begins with the examples again. */
    await (await ribbonTool(page, 'Insert', 'Chart')).click();
    await page.getByRole('menuitem', { name: 'Doughnut chart', exact: true }).click();
    await expect(cell(page, 'Series 1, Category 1')).toHaveValue('8.2');
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toHaveCount(0);
});

test('with Track Changes on it is rejected without a trace', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await (await ribbonTool(page, 'Review', 'Track changes')).click();
    await begin(page, 'Doughnut chart');
    await button(page, 'OK').click();
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
    await expectDrawn(page, [BLUE, ORANGE, GREY]);
    expect(await savedXml(page)).toMatch(/<w:ins [^>]*>(?:(?!<\/w:ins>)[\s\S])*<c:chart\b/);
    await dispatch(page, { type: 'REJECT_ALL_REVISIONS' });
    await settle(page);
    expect(await images(page)).toHaveLength(0);
    const saved = await saveFile(page);
    expect(saved.includes('word/charts/')).toBe(false);
    expect(saved.includes('.xlsx')).toBe(false);
});

test('in the Arabic interface its words are Arabic', async ({ page }) => {
    test.setTimeout(90_000);
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.getByRole('tab', { name: 'إدراج', exact: true }).click();
    await page.getByRole('button', { name: 'مخطط', exact: true }).click();
    await page.getByRole('menuitem', { name: 'مخطط عمودي', exact: true }).click();
    const box = page.getByRole('dialog', { name: 'إدراج مخطط' });
    await expect(box.getByRole('textbox', { name: 'اسم السلسلة 1' })).toHaveValue('سلسلة 1');
    await box.getByRole('button', { name: 'موافق', exact: true }).click();
    await expect(box).toHaveCount(0);
    await settle(page);
    const chart = await told(page);
    expect(chart.title).toBe('عنوان المخطط');
    expect(chart.categories).toEqual(['الفئة 1', 'الفئة 2', 'الفئة 3', 'الفئة 4']);
    expect(chart.series.map((s: any) => s.name)).toEqual(['سلسلة 1', 'سلسلة 2', 'سلسلة 3']);
});
