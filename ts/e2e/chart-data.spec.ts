import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, rightToLeftHost, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { crash } from './helpers/event-log';
import { openFile, saveFile } from './helpers/files';
import { clickRect, dispatch, images } from './helpers/images';
import { tool, undoButton } from './helpers/picture-tools';

/* Issue #947 — "Edit Data…": the numbers of a chart that is in the document,
 * changed in a sheet through the real mouse and keys. What the file says
 * afterwards is in `chart_commands_tests.rs`; here it is that the dialog says
 * it to the engine, and one undo step.
 *
 * Fixture: `format_docx::test_fixtures::chart_data_docx`, a chart over a
 * workbook as Word writes it: Sales 4.3 2.5 3.5 4.5, Costs 2.4 4.4 1.8 2.8. */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const file = (name: string) => ({
    name,
    mimeType: DOCX,
    buffer: readFileSync(
        fileURLToPath(new URL(`../../crates/format-docx/tests/fixtures/${name}`, import.meta.url)),
    ),
});

const dialog = (page: Page) => page.getByRole('dialog', { name: 'Edit Chart Data' });
const cell = (page: Page, name: string) =>
    dialog(page).getByRole('textbox', { name, exact: true });
const button = (page: Page, name: string) =>
    dialog(page).getByRole('button', { name, exact: true });

/** What the engine says the first chart shows. */
async function told(page: Page): Promise<any> {
    const [chart] = await images(page);
    const evt = await dispatch(page, { type: 'GET_CHART', path: chart!.path, at: chart!.at, story: [] });
    expect(evt.type).toBe('CHART_DATA');
    return evt.data;
}
const values = async (page: Page): Promise<unknown[][]> =>
    (await told(page)).series.map((s: any) => [s.name, ...s.values.map((v: any) => v ?? null)]);

async function openChart(page: Page, name = 'chart_data.docx'): Promise<void> {
    await openFile(page, file(name));
    const [chart] = await images(page);
    await clickRect(page, chart!.rect);
    await (await tool(page, 'Edit Data…', 'Shape')).click();
    await expect(cell(page, 'Sales, Q1')).toBeFocused();
}

const SALES = ['Sales', 4.3, 2.5, 3.5, 4.5];
const COSTS = ['Costs', 2.4, 4.4, 1.8, 2.8];

test('numbers are typed like in a spreadsheet, one undo step for all of them', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openChart(page);
    await expect(cell(page, 'Sales, Q1')).toHaveValue('4.3');

    /* Nothing changed: nothing to undo. */
    await button(page, 'OK').click();
    await expect(dialog(page)).toHaveCount(0);
    await expect(undoButton(page)).toBeDisabled();

    await (await tool(page, 'Edit Data…', 'Shape')).click();
    await expect(cell(page, 'Sales, Q1')).toBeFocused();
    await page.keyboard.type('8.5');
    await page.keyboard.press('Enter');
    await expect(cell(page, 'Sales, Q2')).toBeFocused();
    await page.keyboard.type('١٢٫٥');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.press('ArrowDown');
    await expect(cell(page, 'Costs, Q3')).toBeFocused();
    await page.keyboard.press('Delete');
    await dialog(page).getByLabel('Title', { exact: true }).fill('المبيعات');
    await dialog(page).getByLabel('Legend', { exact: true }).selectOption('Right');
    await dialog(page).getByLabel('Chart type', { exact: true }).selectOption('Line chart');
    await button(page, 'OK').click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await values(page)).toEqual([
        ['Sales', 8.5, 12.5, 3.5, 4.5],
        ['Costs', 2.4, 4.4, null, 2.8],
    ]);
    const now = await told(page);
    expect([now.kind, now.title, now.legend]).toEqual(['line', 'المبيعات', 'right']);
    await expect(page.locator('.a11y-mirror img')).toHaveAttribute('alt', 'Line chart: المبيعات');

    /* The file says it: the part, and the workbook "Edit Data" of Word opens. */
    const saved = await saveFile(page);
    expect(readZipEntry(saved, 'word/charts/chart1.xml')).toContain('<c:v>12.5</c:v>');

    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await values(page)).toEqual([SALES, COSTS]);
    await expect(undoButton(page)).toBeDisabled();
    await page.keyboard.press('Control+y');
    await settle(page);
    expect((await values(page))[0]).toEqual(['Sales', 8.5, 12.5, 3.5, 4.5]);
});

test('a restart leaves the sheet open with what is typed, and OK puts it into the chart', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await openChart(page);
    await page.keyboard.type('7');
    await crash(page);
    await expect(cell(page, 'Sales, Q1')).toHaveValue('7');
    await expect(cell(page, 'Sales, Q1')).toBeFocused();
    await page.keyboard.press('Control+Enter');
    await expect(dialog(page)).toHaveCount(0);
    await settle(page);
    expect((await values(page))[0]).toEqual(['Sales', 7, 2.5, 3.5, 4.5]);
});

test('from a shape to a chart with one click: "Edit Data…" comes on the open tab', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openFile(page, file('chart_data.docx'));
    const [chart] = await images(page);
    await (await ribbonTool(page, 'Insert', 'Shapes')).click();
    await page.getByRole('menuitem', { name: 'Oval', exact: true }).click();
    await settle(page);
    await openTab(page, 'Shape');
    const row = page.getByRole('tabpanel', { name: 'Shape', exact: true });
    const edit = row.getByRole('button', { name: 'Edit Data…', exact: true });
    await expect(row.getByRole('button', { name: 'Shape Fill' })).toBeEnabled();
    await expect(edit).toHaveCount(0);

    /* Its corner: the oval may stand in front of the rest. */
    const { x, y, w, h } = chart!.rect;
    await clickRect(page, { ...chart!.rect, x: x + w - 24, y: y + h - 24, w: 16, h: 16 });
    await expect(edit).toBeVisible();
    await expect(edit).toBeEnabled();
});

test('rows and series come and go, a block is pasted from a spreadsheet', async ({
    page,
    context,
}) => {
    test.setTimeout(60_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    await openChart(page);
    await button(page, 'Insert row below').click();
    await expect(cell(page, 'Sales, Category 2')).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await page.keyboard.type('New');
    await page.keyboard.press('ArrowRight');
    await page.keyboard.type('7%');
    await button(page, 'Insert series after').click();
    await expect(cell(page, 'Name of series 2')).toBeFocused();
    await page.keyboard.type('Goal');
    await page.keyboard.press('Enter');
    await expect(cell(page, 'Goal, Q1')).toBeFocused();
    await page.evaluate(() => navigator.clipboard.writeText('1\t10\r\n2\t20\r\n'));
    await page.keyboard.press('Control+v');
    await expect(cell(page, 'Costs, New')).toHaveValue('20');

    /* A word is no number: said, and shown where it is. */
    await page.keyboard.type('many');
    await page.keyboard.press('Control+Enter');
    await expect(dialog(page).getByRole('alert')).toHaveText('“many” is no number.');
    await expect(cell(page, 'Goal, Q1')).toBeFocused();
    await page.keyboard.type('1');
    await cell(page, 'Sales, Q4').click();
    await button(page, 'Delete row').click();
    await button(page, 'OK').click();
    await expect(dialog(page)).toHaveCount(0);
    expect(await values(page)).toEqual([
        ['Sales', 4.3, 0.07, 2.5, 3.5],
        ['Goal', 1, 2, null, null],
        ['Costs', 10, 20, 4.4, 1.8],
    ]);
    expect((await told(page)).categories).toEqual(['Q1', 'New', 'Q2', 'Q3']);
});

test('from right to left, on a narrow window, by keyboard alone', async ({ page }) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 1024, height: 700 });
    await rightToLeftHost(page);
    await boot(page);
    await openChart(page);
    const box = (await dialog(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(1024);
    /* The next series stands on the left. */
    await page.keyboard.press('ArrowLeft');
    await expect(cell(page, 'Costs, Q1')).toBeFocused();
    /* The sheet is one stop of Tab: then the buttons under it. */
    await page.keyboard.press('Tab');
    await expect(button(page, 'Insert row below')).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(cell(page, 'Costs, Q1')).toBeFocused();
    await page.keyboard.type('3');
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toHaveCount(0);
    expect(await values(page)).toEqual([SALES, COSTS]);
});
