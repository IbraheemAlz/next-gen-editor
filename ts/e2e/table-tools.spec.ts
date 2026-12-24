import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, openTab, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { pixels } from './helpers/images';
import { pickTableSize } from './helpers/tables';

/* Issue #864 - the table tools: "Table design" (Word's table style gallery,
 * Table Color, Style Options), "Table layout" (alignment, header rows,
 * distribute, AutoFit, Sort) and the Table Properties dialog.
 *
 * Everything under test is a real click or key on the toolbar, the menus and
 * the dialogs. Evidence: the package File -> Save downloads (what Word gets),
 * the worker-side pixel read-back (headless Chrome never composites the
 * canvas), the engine's own GET_TABLE_PROPERTIES measures, and what Ctrl+Z
 * brings back. */

test.use({ viewport: { width: 1280, height: 1400 } });

const INPUT = 'textarea[data-nge-hidden-input]';

interface Report {
    from_row: number;
    to_row: number;
    width_shown_pt: number;
    row_height_shown_pt?: number;
    column_width_shown_pt?: number;
    style_id?: string;
    header_rows: number;
}

/** The engine's reading of the table the selection is in. */
async function table(page: Page): Promise<Report> {
    const evt = await page.evaluate(() =>
        (window as any).__dispatch({ type: 'GET_TABLE_PROPERTIES' }),
    );
    expect(evt.type).toBe('TABLE_PROPERTIES');
    return evt.table as Report;
}

/** An empty document with one 3 x 3 table, the caret in its first cell. */
async function withTable(page: Page): Promise<void> {
    await boot(page);
    await page.evaluate(() => {
        const w = window as any;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__caretAt = e.caret;
        });
    });
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Backspace');
    await settle(page);
    await expect(tableTab(page)).toHaveCount(0);
    await pickTableSize(page);
    await settle(page);
    await page.locator(INPUT).focus();
    /* It does not push itself in front of the open tab. */
    await expect(tableTab(page)).toHaveAttribute('aria-selected', 'false');
    await openTab(page, 'Table');
    await expect(design(page)).toBeEnabled();
}

/* On the Table tab, which is there with a table only. */
const design = (page: Page) => page.getByRole('button', { name: 'Table design', exact: true });
const layout = (page: Page) => page.getByRole('button', { name: 'Table layout', exact: true });
const tableTab = (page: Page) => page.getByRole('tab', { name: 'Table', exact: true });
const designPanel = (page: Page) => page.getByRole('dialog', { name: 'Table design' });
const tile = (page: Page, name: string) =>
    designPanel(page).getByRole('button', { name, exact: true });

/** Pick `name` from the "Table layout" menu. */
async function pick(page: Page, name: string, role: 'menuitem' | 'menuitemcheckbox' | 'menuitemradio' = 'menuitem') {
    /* The tab went if the caret was out of the table in between. */
    await openTab(page, 'Table');
    await layout(page).click();
    await page.getByRole(role, { name, exact: true }).click();
    await settle(page);
}

async function undo(page: Page, times = 1): Promise<void> {
    await page.locator(INPUT).focus();
    for (let i = 0; i < times; i++) await page.keyboard.press('Control+z');
    await settle(page);
}

/** File -> Save: the downloaded package. */
async function save(page: Page): Promise<Uint8Array> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return new Uint8Array(readFileSync(await (await download).path()));
}

const documentXml = (docx: Uint8Array) => readZipEntry(docx, 'word/document.xml');
const attr = (xml: string, tag: string) => xml.match(new RegExp(`<w:${tag}\\b[^>]*>`))?.[0] ?? '';
const gridOf = (xml: string) => [...xml.matchAll(/<w:gridCol w:w="(\d+)"/g)].map((m) => Number(m[1]));

/** The caret into the first cell: the table stands below the document's one
 *  (empty) paragraph. */
async function firstCell(page: Page): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await settle(page);
    /* Out of the table on the way: its tab closed. */
    await openTab(page, 'Table');
}

/** Type `rows` into the table from its first cell, Tab between cells. */
async function fill(page: Page, rows: string[][]): Promise<void> {
    await page.locator(INPUT).focus();
    const cells = rows.flat();
    for (const [i, text] of cells.entries()) {
        await page.keyboard.type(text);
        if (i < cells.length - 1) await page.keyboard.press('Tab');
    }
    await settle(page);
}

test('a table style from the gallery: drawn, switched, recoloured, saved, undone', async ({ page }) => {
    test.setTimeout(90_000);
    await withTable(page);
    await design(page).click();
    const panel = designPanel(page);
    await expect(panel).toBeVisible();
    await expect(tile(page, 'Table Grid')).toHaveAttribute('aria-pressed', 'true');
    for (const section of ['Plain Tables', 'Grid Tables', 'List Tables']) {
        await expect(panel.getByRole('group', { name: section })).toBeVisible();
    }

    await tile(page, 'Grid Table 4 Accent 1').click();
    await expect(tile(page, 'Grid Table 4 Accent 1')).toHaveAttribute('aria-pressed', 'true');
    await settle(page);
    /* The gallery comes anew with every choice; the picked tile keeps the
     * focus, or the arrow keys and Escape would go nowhere. */
    await expect(tile(page, 'Grid Table 4 Accent 1')).toBeFocused();
    /* The header row is painted in the accent: a point beside the caret. */
    const caret = await page.evaluate(() => (window as any).__caretAt);
    const inHeader = async () => {
        const at = { x: Math.round(caret.x + 60), y: Math.round(caret.y + caret.h / 2) };
        return String((await pixels(page, [at]))[0]);
    };
    const accent = await inHeader();
    expect(accent).not.toBe('255,255,255,255');

    /* Another accent keeps the pattern and changes the colour. */
    await panel.getByRole('button', { name: 'Accent 2' }).click();
    await expect(tile(page, 'Grid Table 4 Accent 2')).toHaveAttribute('aria-pressed', 'true');
    await settle(page);
    expect(await inHeader()).not.toBe(accent);

    /* Style Options: without its header row the first row is a band. */
    const headerRow = panel.getByRole('checkbox', { name: 'Header Row' });
    await expect(headerRow).toBeChecked();
    await headerRow.uncheck();
    await expect(headerRow).not.toBeChecked();
    await settle(page);
    /* Two boxes in one go: the second builds on the first. */
    await page.evaluate(() => {
        for (const label of document.querySelectorAll<HTMLElement>('.nge-tdesign__option')) {
            if (/Total Row|Last Column/.test(label.textContent!)) label.click();
        }
    });
    await expect(panel.getByRole('checkbox', { name: 'Total Row' })).toBeChecked();
    await expect(panel.getByRole('checkbox', { name: 'Last Column' })).toBeChecked();
    await settle(page);

    await page.keyboard.press('Escape');
    await expect(panel).toBeHidden();
    await expect(design(page)).toBeFocused();

    const saved = await save(page);
    const xml = documentXml(saved);
    expect(attr(xml, 'tblStyle')).toBe('<w:tblStyle w:val="GridTable4-Accent2"/>');
    expect(attr(xml, 'tblLook')).toContain('w:firstRow="0"');
    expect(attr(xml, 'tblLook')).toContain('w:noVBand="1"');
    expect(attr(xml, 'tblLook')).toMatch(/w:lastRow="1".*w:lastColumn="1"/);
    const styles = readZipEntry(saved, 'word/styles.xml');
    expect(styles.match(/w:styleId="GridTable4-Accent2"/g)).toHaveLength(1);
    expect(styles).toContain('<w:name w:val="Grid Table 4 Accent 2"/>');

    /* Five choices, five undo steps, back to the table as inserted. */
    await undo(page, 3);
    expect(attr(documentXml(await save(page)), 'tblLook')).toContain('w:firstRow="1"');
    await undo(page, 2);
    expect((await table(page)).style_id).toBe('TableGrid');

    /* The saved file opens with its style, and the gallery knows it. */
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'styled.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(saved),
    });
    await expect.poll(async () => page.locator('table[role="table"] tr[role="row"]').count()).toBe(3);
    await firstCell(page);
    await design(page).click();
    await expect(tile(page, 'Grid Table 4 Accent 2')).toHaveAttribute('aria-pressed', 'true');
    await expect(panel.getByRole('checkbox', { name: 'Header Row' })).not.toBeChecked();
    await panel.getByRole('button', { name: 'Clear' }).click();
    await settle(page);
    expect((await table(page)).style_id).toBeUndefined();
    /* Clear is disabled now and gives the focus to the gallery. */
    await expect(panel.locator('.nge-tdesign__tile').first()).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(panel).toBeHidden();
});

test('Table Properties changes what was edited, in one undo step', async ({ page }) => {
    test.setTimeout(90_000);
    await withTable(page);
    const before = documentXml(await save(page));
    const dialog = page.getByRole('dialog', { name: 'Table Properties' });

    /* OK without an edit changes nothing. */
    await pick(page, 'Table Properties…');
    await expect(dialog).toBeVisible();
    await expect(dialog.getByLabel('Table alignment')).toBeFocused();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toBeHidden();
    expect(documentXml(await save(page))).toBe(before);

    await pick(page, 'Table Properties…');
    await dialog.getByLabel('Table alignment').selectOption('Center');
    await dialog.getByLabel('Preferred width is in').selectOption('PERCENT');
    await dialog.getByRole('textbox', { name: 'Preferred width' }).fill('50');
    await dialog.getByLabel('Row height is').selectOption('EXACTLY');
    await dialog.getByRole('textbox', { name: 'Row height' }).fill('40');
    await dialog.getByLabel('Allow row to break across pages').uncheck();
    await dialog.getByLabel('Vertical alignment').selectOption('Bottom');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);

    const now = await table(page);
    expect(now.row_height_shown_pt).toBeCloseTo(40, 0);
    expect(now.width_shown_pt).toBeGreaterThan(200);
    expect(now.width_shown_pt).toBeLessThan(260);
    const xml = documentXml(await save(page));
    expect(attr(xml, 'tblW')).toMatch(/w:w="2500"/);
    expect(attr(xml, 'tblW')).toMatch(/w:type="pct"/);
    expect(xml.match(/<w:trHeight [^>]*w:val="800"[^>]*>/g)).toHaveLength(1);
    expect(xml.match(/<w:cantSplit\/>/g)).toHaveLength(1);
    expect(xml.match(/<w:vAlign w:val="bottom"\/>/g)).toHaveLength(1);

    /* Rows of different heights: the box opens empty and stays untouched. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Shift+ArrowDown');
    await settle(page);
    const rows = await table(page);
    expect([rows.from_row, rows.to_row]).toEqual([0, 1]);
    await pick(page, 'Table Properties…');
    await expect(dialog.getByLabel('Row height is')).toHaveValue('');
    await dialog.getByRole('button', { name: 'Cancel' }).click();

    /* A number that is none is said, and nothing is changed. */
    await pick(page, 'Table Properties…');
    await dialog.getByRole('textbox', { name: 'Preferred width' }).fill('wide');
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog.getByRole('alert')).toContainText('Preferred width');
    await page.keyboard.press('Escape');
    await expect(dialog).toBeHidden();

    await undo(page);
    expect(documentXml(await save(page))).toBe(before);
});

test('AutoFit, Distribute Columns and Distribute Rows even out the table', async ({ page }) => {
    test.setTimeout(90_000);
    await withTable(page);
    await fill(page, [['a considerably longer first cell', 'b', 'c']]);
    await pick(page, 'AutoFit Contents');
    const fitted = gridOf(documentXml(await save(page)));
    expect(fitted[0]!).toBeGreaterThan(2 * fitted[1]!);

    await pick(page, 'AutoFit Window');
    const wide = await table(page);
    expect(wide.width_shown_pt).toBeGreaterThan(440);

    await pick(page, 'Distribute Columns');
    const even = gridOf(documentXml(await save(page)));
    expect(Math.max(...even) - Math.min(...even)).toBeLessThanOrEqual(1);
    await undo(page);
    const back = gridOf(documentXml(await save(page)));
    expect(Math.max(...back) - Math.min(...back)).toBeGreaterThan(100);

    /* One tall row: every row gets the height that holds it. */
    await page.keyboard.press('Enter');
    await page.keyboard.press('Enter');
    await settle(page);
    const tall = (await table(page)).row_height_shown_pt!;
    await pick(page, 'Distribute Rows');
    expect((await table(page)).row_height_shown_pt).toBeCloseTo(tall, 0);
    await page.keyboard.press('ArrowDown');
    await settle(page);
    const second = await table(page);
    expect(second.from_row).toBe(1);
    expect(second.row_height_shown_pt).toBeCloseTo(tall, 0);
});

test('the nine alignment buttons and Repeat Header Rows', async ({ page }) => {
    test.setTimeout(90_000);
    await withTable(page);
    await fill(page, [['x', 'y']]);
    await firstCell(page);

    await pick(page, 'Align Center Center', 'menuitemradio');
    let xml = documentXml(await save(page));
    expect(xml.match(/<w:vAlign w:val="center"\/>/g)).toHaveLength(1);
    expect(xml.match(/<w:jc w:val="center"\/>/g)).toHaveLength(1);
    await layout(page).click();
    await expect(page.getByRole('menuitemradio', { name: 'Align Center Center' })).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await page.keyboard.press('Escape');
    await expect(layout(page)).toBeFocused();
    await undo(page);
    xml = documentXml(await save(page));
    expect(xml).not.toContain('<w:vAlign');
    expect(xml).not.toContain('<w:jc w:val="center"/>');

    /* From the second row: both rows repeat; again: none does. */
    await page.keyboard.press('ArrowDown');
    await pick(page, 'Repeat Header Rows', 'menuitemcheckbox');
    expect((await table(page)).header_rows).toBe(2);
    expect(documentXml(await save(page)).match(/<w:tblHeader\/>/g)).toHaveLength(2);
    await layout(page).click();
    const item = page.getByRole('menuitemcheckbox', { name: 'Repeat Header Rows' });
    await expect(item).toHaveAttribute('aria-checked', 'true');
    await item.click();
    await settle(page);
    expect((await table(page)).header_rows).toBe(0);
});

test('Sort orders the rows and refuses a table merged across rows', async ({ page }) => {
    test.setTimeout(90_000);
    await withTable(page);
    await fill(page, [
        ['Name', 'Age', 'x'],
        ['pear', '10', 'x'],
        ['Apple', '9', 'x'],
    ]);
    const order = async () =>
        [...documentXml(await save(page)).matchAll(/<w:tr[ >].*?<\/w:tr>/gs)].map(
            (row) => row[0].match(/<w:t(?: [^>]*)?>([^<]*)</)?.[1],
        );
    const dialog = page.getByRole('dialog', { name: 'Sort' });

    await pick(page, 'Sort…');
    await dialog.getByLabel('Sort by column').selectOption('1');
    await dialog.getByLabel('Sort by type').selectOption('Number');
    await dialog.getByLabel('My list has a header row').check();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);
    expect(await order()).toEqual(['Name', 'Apple', 'pear']);
    await undo(page);
    expect(await order()).toEqual(['Name', 'pear', 'Apple']);

    /* Merge two rows of a column through the context menu. */
    await page.keyboard.press('Shift+ArrowUp');
    await settle(page);
    const menu = async (name: string) => {
        await page.evaluate(() =>
            document.body.dispatchEvent(
                new MouseEvent('contextmenu', { clientX: 300, clientY: 1300, bubbles: true, cancelable: true }),
            ),
        );
        return page.getByRole('menu', { name: 'Table actions' }).getByRole('menuitem', { name });
    };
    await (await menu('Merge cells')).click();
    await settle(page);
    const sort = await menu('Sort…');
    await expect(sort).toBeInViewport();
    await expect(sort).toBeDisabled();
    await expect(sort).toHaveAttribute('title', /merged across rows/);
});

test('Cell Properties shows the lines a cell draws, and takes one off', async ({ page }) => {
    test.setTimeout(90_000);
    await withTable(page);
    await firstCell(page);
    const before = documentXml(await save(page));
    const dialog = page.getByRole('dialog', { name: 'Cell Properties' });
    const edge = (name: string) => dialog.getByRole('button', { name: `${name} border` });
    const open = async () => {
        const caret = await page.evaluate(() => {
            const box = document.querySelector('.caret')!.getBoundingClientRect();
            return { x: box.x + 2, y: box.y + box.height / 2 };
        });
        await page.mouse.click(caret.x, caret.y, { button: 'right' });
        await page.getByRole('menuitem', { name: 'Cell Properties…' }).click();
        await expect(dialog).toBeVisible();
    };
    const apply = async () => {
        await dialog.getByRole('button', { name: 'Apply' }).click();
        await expect(dialog).toBeHidden();
        await settle(page);
    };

    /* The lines are the table style's, and the dialog shows them. */
    await open();
    for (const name of ['Top', 'Right', 'Bottom', 'Left']) {
        await expect(edge(name)).toHaveAttribute('aria-pressed', 'true');
    }
    await edge('Left').click();
    await apply();
    const xml = documentXml(await save(page));
    const own = xml.match(/<w:tcBorders>.*?<\/w:tcBorders>/gs) ?? [];
    expect(own).toHaveLength(1);
    expect(own[0]).toMatch(/^<w:tcBorders><w:left w:val="none"[^>]*\/><\/w:tcBorders>$/);
    await open();
    await expect(edge('Left')).toHaveAttribute('aria-pressed', 'false');
    await expect(edge('Top')).toHaveAttribute('aria-pressed', 'true');
    await dialog.getByRole('button', { name: 'Cancel' }).click();
    await undo(page);
    expect(documentXml(await save(page))).toBe(before);

    /* Two cells, only a fill: their borders are left alone. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Shift+ArrowDown');
    await settle(page);
    await open();
    await dialog.getByRole('textbox', { name: 'Shading', exact: true }).fill('#FFFF00');
    await apply();
    const filled = documentXml(await save(page));
    expect(filled.match(/w:fill="FFFF00"/g)).toHaveLength(2);
    expect(filled).not.toContain('<w:tcBorders>');

    /* Issue #978 - a fill and a line in one Apply, and for both cells: every
     * answer of the engine put the old lines back into the dialog. */
    await open();
    await dialog.getByRole('textbox', { name: 'Shading', exact: true }).fill('#00FF00');
    await edge('Left').click();
    await apply();
    const both = documentXml(await save(page));
    expect(both.match(/w:fill="00FF00"/g)).toHaveLength(2);
    expect(both.match(/<w:tcBorders><w:left w:val="none"/g)).toHaveLength(2);
});
