import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle, styleTool } from './helpers/editor';
import {
    documentState,
    expectBackInText,
    input,
    modal,
    okOf,
    watchDocument,
} from './helpers/dialogs';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { saveFile } from './helpers/files';
import { openDocx, p, tbl } from './helpers/tables';

/* What OK does in the dialogs of the ribbon, with the keys and the mouse:
 * Enter in a box is OK, once; what a box refuses stays on the screen with a
 * sentence; a dialog confirmed as it opened changes nothing. */

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:rPr><w:sz w:val="32"/></w:rPr></w:style>',
);
const SECTION =
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
    'w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

async function open(page: Page, body: string): Promise<void> {
    await boot(page);
    await openDocx(page, 'dialogs.docx', storedDocx(documentXml(body + SECTION), STYLES));
    await expect(page.locator('.a11y-mirror')).toContainText('first line');
    await watchDocument(page);
}

async function press(page: Page, ...keys: string[]): Promise<void> {
    await input(page).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

const saved = async (page: Page, part = 'word/document.xml'): Promise<string> =>
    readZipEntry(await saveFile(page), part);

/** A line of a menu of the Table tab. */
async function tableDialog(page: Page, menu: string, line: string): Promise<void> {
    await openTab(page, 'Table');
    await page.getByRole('button', { name: menu, exact: true }).click();
    await page.getByRole('menuitem', { name: line, exact: true }).click();
    await expect(modal(page)).toBeVisible();
    await settle(page);
}

async function layoutDialog(page: Page, menu: string, line: string): Promise<void> {
    await (await ribbonTool(page, 'Layout', menu)).click();
    await page.getByRole('menuitem', { name: line }).click();
    await expect(modal(page)).toBeVisible();
}

async function styleDialog(page: Page, name: string): Promise<void> {
    await (await styleTool(page, name, 'Edit style…')).click();
    await expect(modal(page)).toBeVisible();
}

const BODY =
    p('first line') +
    p('second line') +
    tbl([3000, 3000], [
        [p('pear'), p('3')],
        [p('apple'), p('1')],
    ]) +
    p('last line');

test('Enter in a box is OK: Font, Paragraph Borders, Edit Style', async ({ page }) => {
    test.setTimeout(120_000);
    await open(page, BODY);
    await openTab(page, 'Home');
    await press(page, 'Shift+End');
    const start = await documentState(page);

    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const size = modal(page).locator('[data-nge-font-slot="Latin"][data-nge-field="size"]');
    await size.fill('20');
    await size.press('Enter');
    await expectBackInText(page);
    const font = await documentState(page);
    expect(font.undoSteps).toBe(start.undoSteps + 1);
    expect(font.selection).toBe(start.selection);

    await (await ribbonTool(page, 'Home', 'Paragraph borders')).click();
    await modal(page).getByRole('button', { name: 'Top border', exact: true }).click();
    const space = page.locator('#nge-para-border-space-top');
    await space.fill('7');
    await space.press('Enter');
    await expectBackInText(page);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 2);

    await styleDialog(page, 'Heading 1');
    const styleSize = modal(page).locator('[data-nge-font-slot="Latin"][data-nge-field="size"]');
    await expect(styleSize).toHaveValue('16');
    await styleSize.fill('30');
    await styleSize.press('Enter');
    await expectBackInText(page);
    const all = await documentState(page);
    expect(all.undoSteps).toBe(start.undoSteps + 3);
    expect(all.selection).toBe(start.selection);

    const xml = await saved(page);
    expect(xml).toMatch(/<w:sz w:val="40"\/>/);
    expect(xml).toMatch(/<w:top [^>]*w:space="7"/);
    expect(await saved(page, 'word/styles.xml')).toMatch(
        /w:styleId="Heading1".*<w:sz w:val="60"\/>/s,
    );
});

test('Enter in a box is OK: Cell Properties, Sort, Table Properties', async ({ page }) => {
    test.setTimeout(120_000);
    await open(page, BODY);
    await press(page, 'ArrowDown', 'ArrowDown');
    const start = await documentState(page);

    await tableDialog(page, 'Cell borders', 'Borders and Shading…');
    await page.locator('#nge-cell-shading').fill('#ff8800');
    await page.locator('#nge-cell-shading').press('Enter');
    await expectBackInText(page);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);

    await tableDialog(page, 'Table layout', 'Table Properties…');
    const indent = modal(page).getByRole('textbox', { name: 'Indent from start' });
    await indent.fill('12');
    await indent.press('Enter');
    await expectBackInText(page);

    const before = await documentState(page);
    await tableDialog(page, 'Table layout', 'Sort…');
    /* Enter on a list opens it in some systems, on a box it is OK in all. */
    await modal(page).getByRole('checkbox', { name: 'My list has a header row' }).focus();
    await page.keyboard.press('Enter');
    await expectBackInText(page);
    expect((await documentState(page)).undoSteps).toBe(before.undoSteps + 1);

    const xml = await saved(page);
    expect(xml).toMatch(/w:fill="FF8800"/i);
    expect(xml).toMatch(/<w:tblInd w:w="240" w:type="dxa"\/>/);
    expect(xml.indexOf('apple')).toBeLessThan(xml.indexOf('pear'));
});

test('a number no dialog takes is refused with a sentence, and the dialog stays', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await open(page, BODY);
    await press(page, 'Shift+End');
    const start = await documentState(page);
    const said = modal(page).getByRole('alert');

    await (await ribbonTool(page, 'Home', 'Paragraph borders')).click();
    await modal(page).getByRole('button', { name: 'Top border', exact: true }).click();
    const space = page.locator('#nge-para-border-space-top');
    const was = await space.inputValue();
    for (const typed of ['99', '-5']) {
        await space.fill(typed);
        await space.press('Enter');
        await expect(said).toContainText('Enter a distance up to 31 pt.');
        await expect(space).toHaveValue(was);
    }
    await page.keyboard.press('Escape');
    await expectBackInText(page);

    await styleDialog(page, 'Heading 1');
    const size = modal(page).locator('[data-nge-font-slot="Latin"][data-nge-field="size"]');
    for (const typed of ['5000', '0', '-5']) {
        await size.fill(typed);
        await size.press('Enter');
        await expect(said).toHaveText('Latin text: size must be between 1 and 1638 pt.');
        await expect(size).toBeFocused();
    }
    await size.fill('16');
    const above = page.locator('#nge-style-edit-paragraph-before');
    await above.fill('5000');
    await above.press('Enter');
    await expect(said).toHaveText('Before: type a number from 0 to 1584 pt.');
    await expect(above).toBeFocused();
    await page.keyboard.press('Escape');

    await layoutDialog(page, 'Page color', 'More Colors…');
    const hex = modal(page).getByRole('textbox', { name: 'Hex' });
    await hex.fill('blue');
    await hex.press('Enter');
    await expect(said).toHaveText('Enter a colour such as #1F4E79.');
    await hex.fill('#12ab34');
    await expect(said).toHaveText('');
    await hex.press('Enter');
    await expectBackInText(page);
    const end = await documentState(page);
    expect(end.undoSteps).toBe(start.undoSteps + 1);
    expect(end.selection).toBe(start.selection);
    expect(await saved(page)).toMatch(/<w:background [^>]*w:color="12AB34"/i);
});

test('a count is read as it was typed: "-5" is not 5, "1,5" not 15', async ({ page }) => {
    test.setTimeout(120_000);
    await open(page, BODY);
    const start = await documentState(page);
    const pageNumbers = async () => {
        await openTab(page, 'Insert');
        await page.getByRole('button', { name: /^Page Numbers/ }).click();
        await page.getByRole('menuitem', { name: 'Page Number Settings...' }).click();
    };
    const table = async () => {
        await (await ribbonTool(page, 'Insert', 'Insert table')).click();
        await page.getByRole('menuitem', { name: 'Insert Table...' }).click();
    };
    const notes = async () => (await ribbonTool(page, 'References', 'Note Options')).click();
    for (const [show, name, sentence] of [
        [table, 'Columns', 'Enter a number of columns from 1 to 63.'],
        [pageNumbers, 'First page number', 'Enter a first page number from 0 to 32767.'],
        [notes, 'Start at', 'Enter a first number from 1 to 16383.'],
    ] as const) {
        await show();
        const box = modal(page).getByLabel(name, { exact: true });
        for (const typed of ['-5', '1.5', '1,5']) {
            await box.press('Control+a');
            await page.keyboard.type(typed);
            await expect(box, name).toHaveValue(typed);
            await page.keyboard.press('Enter');
            await expect(modal(page).getByRole('alert'), name).toHaveText(sentence);
            await expect(box, name).toHaveValue(typed);
        }
        await page.keyboard.press('Escape');
        await expectBackInText(page);
    }
    expect(await documentState(page)).toEqual(start);
});

test('a comma makes a whole number none, and a font size of "10,5" ten and a half', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await open(page, BODY);
    const start = await documentState(page);
    const columns = () => layoutDialog(page, 'Columns', 'More Columns');
    const numbers = async () => {
        await layoutDialog(page, 'Line Numbers', 'Line Numbering Options...');
        await modal(page).getByLabel('Add line numbering', { exact: true }).check();
    };
    const dropCap = async () => {
        await (await ribbonTool(page, 'Insert', 'Drop Cap')).click();
        await page.getByRole('menuitem', { name: 'Drop Cap Options...' }).click();
        await modal(page).getByLabel('Dropped', { exact: true }).check();
    };
    for (const [show, name, typed, sentence] of [
        [columns, 'Number of columns', '1,2', 'Enter a number of columns from 1 to 12.'],
        [numbers, 'Start at', '1,5', 'Enter a first number from 1 to 32767.'],
        [numbers, 'Count by', '1,5', 'Enter a step from 1 to 100.'],
        [dropCap, 'Lines to drop', '1,0', 'Enter a number of lines from 1 to 10.'],
    ] as const) {
        await show();
        const box = modal(page).getByLabel(name, { exact: true });
        const was = await box.inputValue();
        await box.press('Control+a');
        await page.keyboard.type(typed);
        await expect(box, name).toHaveValue(typed);
        await page.keyboard.press('Enter');
        await expect(modal(page).getByRole('alert'), name).toHaveText(sentence);
        await expect(box, name).toHaveValue(was);
        await page.keyboard.press('Escape');
        await expectBackInText(page);
    }
    expect(await documentState(page)).toEqual(start);

    for (const leave of ['Enter', 'Tab']) {
        await press(page, 'Control+Home', 'Shift+End');
        await openTab(page, 'Home');
        const size = page.getByLabel('Font size (pt)', { exact: true });
        await size.press('Control+a');
        await page.keyboard.type('10,5');
        await page.keyboard.press(leave);
        await settle(page);
        await expect(size, leave).toHaveValue('10.5');
        expect((await documentState(page)).undoSteps, leave).toBe(start.undoSteps + 1);
        expect(await saved(page)).toContain('<w:sz w:val="21"/>');
        await press(page, 'Control+z');
    }
});

test('a number the ribbon does not take is refused with a sentence, and the text keeps what it has', async ({
    page,
}) => {
    await open(page, BODY);
    const start = await documentState(page);
    const toast = page.locator('.nge-toast__message');
    for (const [tab, name, typed] of [
        ['Home', 'Font size (pt)', '0'],
        ['Layout', 'Spacing before (pt)', '5000'],
        ['Layout', 'Indent left (in)', '-99'],
    ] as const) {
        await openTab(page, tab);
        const box = page.getByRole('spinbutton', { name, exact: true }).or(
            page.getByRole('combobox', { name, exact: true }),
        );
        const was = await box.inputValue();
        await box.fill(typed);
        await box.press('Enter');
        await expect(toast, name).toContainText('outside the allowed range');
        await expect(box, name).toHaveValue(was);
        await expect(input(page), name).toBeFocused();
        await expect(toast).toHaveCount(0, { timeout: 15_000 });
    }
    expect(await documentState(page)).toEqual(start);
});

test('a width and a colour no line takes are refused with a sentence', async ({ page }) => {
    await open(page, BODY);
    await (await ribbonTool(page, 'Home', 'Paragraph borders')).click();
    const said = modal(page).getByRole('alert');
    const width = modal(page).getByLabel('Width', { exact: true });
    await width.fill('99999');
    await width.press('Enter');
    await expect(said).toContainText('Enter a width from');
    await expect(width).toHaveValue('96');
    const color = modal(page).getByRole('textbox', { name: 'Colour' });
    await color.fill('blue');
    await color.press('Enter');
    await expect(said).toHaveText('Enter a colour such as #1F4E79.');
    await expect(modal(page)).toBeVisible();
});

test('one Undo takes back a size given to Latin and complex scripts alike', async ({ page }) => {
    await open(page, BODY);
    await press(page, 'Shift+End');
    const start = await documentState(page);
    const before = await saved(page);
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    for (const slot of ['Latin', 'ComplexScript']) {
        await modal(page)
            .locator(`[data-nge-font-slot="${slot}"][data-nge-field="size"]`)
            .fill('20');
    }
    await page.keyboard.press('Enter');
    await expectBackInText(page);
    expect((await documentState(page)).undoSteps).toBe(start.undoSteps + 1);
    expect(await saved(page)).toMatch(/<w:sz w:val="40"\/><w:szCs w:val="40"\/>/);
    await page.keyboard.press('Control+z');
    await settle(page);
    expect(await saved(page)).toBe(before);
});

const COLUMNS = (n: number) => `<w:cols w:num="${n}" w:space="720"/>`;
const NOTES = '<w:footnotePr><w:numFmt w:val="upperRoman"/></w:footnotePr>';
const sect = (inner: string, notes = '') =>
    `<w:sectPr>${notes}<w:type w:val="continuous"/><w:pgSz w:w="11906" w:h="16838"/>` +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/>' +
    `${inner}</w:sectPr>`;

test('OK without a change changes nothing, not even where the selection differs', async ({
    page,
}) => {
    test.setTimeout(240_000);
    /* Three columns with numbered lines and footnotes I, II, then one without. */
    await open(
        page,
        p('first line', sect('<w:lnNumType w:countBy="5"/>' + COLUMNS(3), NOTES)) +
            tbl([3000, 3000], [[p('pear'), ['<w:shd w:val="clear" w:color="auto" w:fill="00FF00"/>', p('3')]]]) +
            p('last line'),
    );
    const dialogs: Record<string, () => Promise<void>> = {
        Font: async () => (await ribbonTool(page, 'Home', /^Font dialog/)).click(),
        'Paragraph Borders': async () =>
            (await ribbonTool(page, 'Home', 'Paragraph borders')).click(),
        'Page Setup': async () => (await ribbonTool(page, 'Layout', 'Page setup')).click(),
        Columns: () => layoutDialog(page, 'Columns', 'More Columns'),
        'Line Numbers': () => layoutDialog(page, 'Line Numbers', 'Line Numbering Options...'),
        'Page color': () => layoutDialog(page, 'Page color', 'More Colors…'),
        'Note Options': async () =>
            (await ribbonTool(page, 'References', 'Note Options')).click(),
        'Edit Style': async () => {
            await openTab(page, 'Home');
            await styleDialog(page, 'Heading 1');
        },
    };
    for (const [name, openDialog] of Object.entries(dialogs)) {
        await press(page, 'Control+a');
        const before = await documentState(page);
        await openDialog();
        await expect(modal(page), name).toBeVisible();
        await settle(page);
        await okOf(page).click();
        await expectBackInText(page);
        expect(await documentState(page), name).toEqual(before);
    }
    await press(page, 'Control+Home', 'ArrowDown');
    for (const [menu, line] of [
        ['Cell borders', 'Borders and Shading…'],
        ['Table layout', 'Table Properties…'],
    ] as const) {
        const before = await documentState(page);
        await tableDialog(page, menu, line);
        await okOf(page).click();
        await expectBackInText(page);
        expect(await documentState(page), line).toEqual(before);
    }
    expect((await documentState(page)).unsaved).toBe(false);
});
