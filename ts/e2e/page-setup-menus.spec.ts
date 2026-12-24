import { test, expect, type Locator, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import {
    boot,
    documentText,
    openTab,
    ribbonTool,
    scrollViewportTo,
    settle,
} from './helpers/editor';
import { eventLog } from './helpers/event-log';
import { saveFile } from './helpers/files';
import { pixels } from './helpers/images';
import { openDocx, p } from './helpers/tables';

/* Issues #705 / #812 / #610 / #874 - the Columns and Margins menus, the Columns
 * dialog and Page Setup, against what Word for the web does (observed live on
 * 2026-12-24 on a Letter page with 1 in margins, i.e. 6.5 in of text):
 *
 *   Left   = 1.83 in + 0.5 in + 4.17 in, so column 2 starts 1 + 1.83 + 0.5 in
 *            from the page's left edge = 320 px at 100 %;
 *   Two    = 3 in + 0.5 in + 3 in, "Equal column width" on.
 *
 * Everything under test is a real mouse click or key press on the real menus
 * and dialogs; the document is opened through the File menu. `__engineClient`
 * only OBSERVES (`hasUnsavedChanges`, the worker-side pixel read-back:
 * headless Chrome never composites the interactive canvas). Where a line
 * starts is the caret overlay's x after a click on the line and Home. */

const PX_PER_IN = 96;
/** Letter, 1 in margins. */
const PAGE_W_IN = 8.5;
const TEXT_TOP_PX = PX_PER_IN;
const BANNER = '.nge-recovery-banner[data-kinds~="previous-session"]';
const fixture = (name: string): Buffer =>
    readFileSync(
        fileURLToPath(new URL(`../../crates/format-docx/tests/fixtures/${name}`, import.meta.url)),
    );

/** 11 pt Liberation Sans, no paragraph spacing: about 51 lines to the page. */
const STYLES = stylesXml(
    '<w:docDefaults><w:rPrDefault><w:rPr>' +
        '<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="22"/>' +
        '</w:rPr></w:rPrDefault></w:docDefaults>',
);
const SENTENCE =
    'Here is a line of text that is long enough to be broken in a column of any width we try. ';
/** Two pages of text in one column, so every column of page 1 is full. */
const BODY = Array.from({ length: 18 }, (_, i) => p(`H${i}. ${SENTENCE.repeat(5)}`)).join('');

/** A Letter section with 1 in margins; `inner` goes after its `<w:pgMar>`. */
const letter = (inner = ''): string =>
    '<w:sectPr><w:pgSz w:w="12240" w:h="15840"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" ' +
    `w:header="720" w:footer="720" w:gutter="0"/>${inner}</w:sectPr>`;

/** Boot, open `body` in `sectPr`'s section and put the caret at its start. */
async function openLetter(page: Page, sectPr = letter(), body = BODY): Promise<void> {
    await boot(page);
    await openTab(page, 'Layout');
    await openDocx(page, 'columns.docx', storedDocx(documentXml(body + sectPr), STYLES));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('H17.');
    await toStart(page);
}

async function toStart(page: Page): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
}

/** Ctrl+Z in the document (a menu leaves the focus on its button). */
async function undo(page: Page): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
}

const card = (page: Page, idx: number): Locator =>
    page.locator(`.editor-page[data-page-index="${idx}"]`);

/** The caret overlay's top left corner on page `idx`, CSS px (= px at 100 %). */
async function caretOn(page: Page, idx = 0): Promise<{ x: number; y: number }> {
    await settle(page);
    return card(page, idx)
        .locator('.caret')
        .evaluate((el) => ({ x: parseFloat(el.style.left), y: parseFloat(el.style.top) }));
}

/** Where the line under page `idx`'s point `(x, y)` starts and ends: a real
 *  click on it, then Home and End. */
async function lineAt(
    page: Page,
    idx: number,
    x: number,
    y: number,
): Promise<{ start: number; end: number }> {
    const box = (await card(page, idx).boundingBox())!;
    await page.mouse.click(box.x + x, box.y + y);
    await page.keyboard.press('Home');
    const start = (await caretOn(page, idx)).x;
    await page.keyboard.press('End');
    return { start, end: (await caretOn(page, idx)).x };
}

/** Within 1 px, as the issue asks. */
function expectAt(actual: number, inches: number, what: string): void {
    expect(Math.abs(actual - inches * PX_PER_IN), `${what}: ${actual} px, want ${inches} in`)
        .toBeLessThanOrEqual(1);
}

/** Painted: visibly darker than white paper behind it (a glyph's antialiased
 *  pixels are written with their own alpha). */
const isInk = (px: [number, number, number, number] | null): boolean =>
    px !== null && 255 - (px[3] / 255) * (255 - px[0]) < 200;

/** The x of `[from, to)` where a line runs down the page: ink at every
 *  sampled height of `top..bottom`. */
async function ruledXs(
    page: Page,
    from: number,
    to: number,
    top: number,
    bottom: number,
): Promise<number[]> {
    const xs = Array.from({ length: to - from }, (_, i) => from + i);
    const ys = Array.from({ length: 12 }, (_, i) => Math.round(top + ((bottom - top) * i) / 11));
    const read = await pixels(page, xs.flatMap((x) => ys.map((y) => ({ x, y }))));
    return xs.filter((_, i) => read.slice(i * ys.length, (i + 1) * ys.length).every(isInk));
}

/** The leftmost painted x in `[from, to)` on the rows `top..bottom`. */
async function firstInk(
    page: Page,
    from: number,
    to: number,
    top: number,
    bottom: number,
): Promise<number | undefined> {
    const xs = Array.from({ length: to - from }, (_, i) => from + i);
    const ys = Array.from({ length: bottom - top }, (_, i) => top + i);
    const read = await pixels(page, xs.flatMap((x) => ys.map((y) => ({ x, y }))));
    return xs.find((_, i) => read.slice(i * ys.length, (i + 1) * ys.length).some(isInk));
}

/** Page `idx` at the top of the viewport. */
async function scrollToPage(page: Page, idx: number): Promise<void> {
    const top = await card(page, idx).evaluate((el) => {
        const v = document.querySelector<HTMLElement>('.editor-viewport')!;
        return v.scrollTop + el.getBoundingClientRect().top - v.getBoundingClientRect().top;
    });
    await scrollViewportTo(page, Math.max(0, top - 10));
}

/** Record every reply, so the engine is seen to have ACCEPTED what it was
 *  asked; `asked` reads those of `commands`. */
async function recordReplies(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        w.__replies = [];
        w.__engineClient.onCommandReply((cmd: { type: string }, evt: { type: string }) =>
            w.__replies.push(`${cmd.type}->${evt.type}`),
        );
    });
}

const asked = async (page: Page, commands: RegExp): Promise<string[]> =>
    (await page.evaluate(() => (window as any).__replies as string[])).filter((r) =>
        commands.test(r),
    );

const columnsButton = (page: Page) => page.getByRole('button', { name: 'Columns', exact: true });
const marginsButton = (page: Page) => page.getByRole('button', { name: 'Margins', exact: true });
const columnsDialog = (page: Page) => page.getByRole('dialog', { name: 'Columns' });
const pageSetup = (page: Page) => page.getByRole('dialog', { name: 'Page Setup' });
const width = (page: Page, n: number) => page.getByLabel(`Width of column ${n}`, { exact: true });
const spacing = (page: Page, n: number) =>
    page.getByLabel(`Spacing after column ${n}`, { exact: true });

/** The names and the checked one of an open menu. */
async function menuItems(page: Page): Promise<{ names: string[]; checked: string[] }> {
    const items = page.getByRole('menu').locator('[role^="menuitem"]');
    const read = await items.evaluateAll((els) =>
        els.map((el) => ({
            name: (el.querySelector('.nge-layout-menu__name') ?? el).textContent!.trim(),
            checked: el.getAttribute('aria-checked') === 'true',
        })),
    );
    return {
        names: read.map((r) => r.name),
        checked: read.filter((r) => r.checked).map((r) => r.name),
    };
}

/** What the open menu of `trigger` has checked; the menu is closed again. */
async function checkedIn(page: Page, trigger: Locator): Promise<string[]> {
    await trigger.click();
    const { checked } = await menuItems(page);
    await page.keyboard.press('Escape');
    await expect(page.getByRole('menu')).toHaveCount(0);
    return checked;
}

async function chooseColumns(page: Page, name: string): Promise<void> {
    await columnsButton(page).click();
    await page.getByRole('menuitemradio', { name, exact: true }).click();
    await settle(page);
}

async function openColumnsDialog(page: Page): Promise<void> {
    await columnsButton(page).click();
    await page.getByRole('menuitem', { name: 'More Columns' }).click();
    await expect(columnsDialog(page)).toBeVisible();
}

/** The dialog's table as the user reads it: `[width, spacing]` per column. */
async function table(page: Page): Promise<[string, string][]> {
    return columnsDialog(page)
        .locator('tbody tr')
        .evaluateAll((rows) =>
            rows
                .map((row) =>
                    Array.from(row.querySelectorAll('input')).map((input) => input.value),
                )
                .filter(([w]) => w !== '')
                .map(([w, s]) => [w ?? '', s ?? ''] as [string, string]),
        );
}

async function savedPart(page: Page, name: string): Promise<string> {
    return readZipEntry(await saveFile(page), name);
}

const savedDocumentXml = (page: Page) => savedPart(page, 'word/document.xml');

const hasUnsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges === true);

test('Columns > Left: column 2 starts where Word puts it, and one Undo takes it back (#705)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);

    await columnsButton(page).click();
    expect(await menuItems(page)).toEqual({
        names: ['One', 'Two', 'Three', 'Left', 'Right', 'More Columns'],
        checked: ['One'],
    });
    await page.getByRole('menuitemradio', { name: 'Left', exact: true }).click();
    await settle(page);

    /* Column 1: the left margin, 1.83 in wide. */
    const first = await lineAt(page, 0, 100, TEXT_TOP_PX + 6);
    expectAt(first.start, 1, 'the first line of column 1 starts at the margin');
    expect(first.end, 'column 1 wraps at its own width').toBeLessThanOrEqual((1 + 1.84) * PX_PER_IN);
    expect(first.end).toBeGreaterThan(2 * PX_PER_IN);

    /* Column 2, to the pixel: the caret and the first painted glyph. */
    const COLUMN_2_IN = 10 / 3;
    const second = await lineAt(page, 0, 330, TEXT_TOP_PX + 6);
    expectAt(second.start, COLUMN_2_IN, 'the first line of column 2');
    expect(second.end, 'column 2 ends inside the right margin').toBeLessThanOrEqual(7.51 * PX_PER_IN);
    expect(second.end, 'column 2 is 4.17 in wide').toBeGreaterThan(6.5 * PX_PER_IN);
    const ink = await firstInk(page, 280, 400, TEXT_TOP_PX, TEXT_TOP_PX + 16);
    expect(ink, 'nothing is painted in the space between the columns').toBeGreaterThanOrEqual(319);
    expect(ink, 'the first glyph of column 2 is painted at its edge').toBeLessThanOrEqual(323);

    expect(await checkedIn(page, columnsButton(page))).toEqual(['Left']);

    /* What a save writes: Word's spelling of its own preset. */
    const xml = await savedDocumentXml(page);
    expect(xml).toMatch(/<w:cols [^>]*w:num="2"[^>]*>/);
    expect(xml).toMatch(/<w:cols [^>]*w:equalWidth="0"[^>]*>/);
    expect(xml).toContain('<w:col w:w="2640" w:space="720"/><w:col w:w="6000"/>');

    /* Right is the mirror. */
    await chooseColumns(page, 'Right');
    expectAt(
        (await lineAt(page, 0, 610, TEXT_TOP_PX + 6)).start,
        1 + 25 / 6 + 0.5,
        'Right: the first line of column 2',
    );
    expect(await checkedIn(page, columnsButton(page))).toEqual(['Right']);

    /* One choice, one step. */
    await undo(page);
    expect(await checkedIn(page, columnsButton(page))).toEqual(['Left']);
    await undo(page);
    expect(await checkedIn(page, columnsButton(page))).toEqual(['One']);
    expect((await lineAt(page, 0, 330, TEXT_TOP_PX + 6)).start).toBeCloseTo(PX_PER_IN, 0);
});

test('More Columns: the table edits like Word, "Line between" is painted, OK is one step (#705)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    await openColumnsDialog(page);
    const dialog = columnsDialog(page);

    /* As the section is: one column, nothing to edit. */
    await expect(dialog.getByRole('button', { name: 'One' })).toHaveAttribute('aria-pressed', 'true');
    expect(await table(page)).toEqual([['6.5', '']]);
    await expect(width(page, 1)).toBeDisabled();
    await expect(dialog.getByRole('columnheader')).toHaveText([
        'Column number',
        'Width',
        'Spacing',
    ]);

    /* Two: equal, the first row stands for both. */
    await dialog.getByRole('button', { name: 'Two' }).click();
    expect(await table(page)).toEqual([
        ['3', '0.5'],
        ['3', ''],
    ]);
    await expect(dialog.getByLabel('Equal column width')).toBeChecked();
    await expect(width(page, 1)).toBeEnabled();
    await expect(spacing(page, 1)).toBeEnabled();
    await expect(width(page, 2)).toBeDisabled();
    await expect(spacing(page, 2)).toBeDisabled();
    /* A wider space comes out of both columns. */
    await spacing(page, 1).fill('1');
    await page.keyboard.press('Tab');
    expect(await table(page)).toEqual([
        ['2.75', '1'],
        ['2.75', ''],
    ]);

    /* Left: Word's numbers, both rows open. */
    await dialog.getByRole('button', { name: 'Left' }).click();
    expect(await table(page)).toEqual([
        ['1.83', '0.5'],
        ['4.17', ''],
    ]);
    await expect(dialog.getByLabel('Equal column width')).not.toBeChecked();
    await expect(width(page, 2)).toBeEnabled();
    await expect(spacing(page, 2)).toBeDisabled();

    /* The total stays the text width: column 2 pays for column 1. */
    await width(page, 1).fill('2.5');
    await page.keyboard.press('Tab');
    expect(await table(page)).toEqual([
        ['2.5', '0.5'],
        ['3.5', ''],
    ]);
    /* An arrow is a step of 0.1 in and moves the other column at once. */
    await width(page, 1).focus();
    await page.keyboard.press('ArrowUp');
    expect(await table(page)).toEqual([
        ['2.6', '0.5'],
        ['3.4', ''],
    ]);
    await expect(width(page, 1), 'the field keeps the focus').toBeFocused();
    await page.keyboard.press('ArrowDown');
    expect((await table(page))[0]).toEqual(['2.5', '0.5']);

    /* Nothing reached the document yet: the draft is the dialog's. */
    expect(await hasUnsaved(page)).toBe(false);
    const GAP: [number, number] = [340, 380];
    const PAGE_ROWS: [number, number] = [TEXT_TOP_PX + 4, 9.5 * PX_PER_IN];

    await dialog.getByLabel('Line between').check();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);

    /* 1 + 2.5 + 0.5 in; the line halfway through the space. */
    expectAt((await lineAt(page, 0, 400, TEXT_TOP_PX + 6)).start, 4, 'column 2');
    const rule = await ruledXs(page, ...GAP, ...PAGE_ROWS);
    expect(rule.length, 'a line is painted between the columns').toBeGreaterThan(0);
    for (const x of rule) expectAt(x, 3.75, 'the line between is in the middle of the space');

    /* The dialog reads the section back, the menu's presets keep the line. */
    await openColumnsDialog(page);
    expect(await table(page)).toEqual([
        ['2.5', '0.5'],
        ['3.5', ''],
    ]);
    await expect(dialog.getByLabel('Line between')).toBeChecked();
    await page.keyboard.press('Escape');
    await chooseColumns(page, 'Two');
    const middle = await ruledXs(page, 390, 430, ...PAGE_ROWS);
    expect(middle.length, 'Two keeps "Line between"').toBeGreaterThan(0);
    for (const x of middle) expectAt(x, 4.25, 'the line between two equal columns');

    /* The dialog's OK was ONE step: widths and line go together. */
    await undo(page);
    await undo(page);
    expect(await checkedIn(page, columnsButton(page))).toEqual(['One']);
    await openColumnsDialog(page);
    await expect(dialog.getByLabel('Line between')).not.toBeChecked();
});

test('"Line between" is drawn once the text reaches the second column (#705)', async ({ page }) => {
    /* Word's page rendering has no line beside an empty column. */
    test.setTimeout(60_000);
    await openLetter(page, letter(), p('H17. One line.'));
    await openColumnsDialog(page);
    const dialog = columnsDialog(page);
    await dialog.getByRole('button', { name: 'Two' }).click();
    await dialog.getByLabel('Line between').check();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    const FIRST_LINE: [number, number] = [TEXT_TOP_PX + 4, TEXT_TOP_PX + 12];
    expect(await ruledXs(page, 390, 430, ...FIRST_LINE), 'column 2 is empty').toEqual([]);

    /* 51 lines fill the column; the text goes on in the next one. */
    await toStart(page);
    await page.keyboard.press('End');
    for (let i = 0; i < 54; i++) await page.keyboard.press('Enter');
    await page.keyboard.type('Two');
    await page.keyboard.press('Home');
    expectAt((await caretOn(page)).x, 4.5, 'the caret is in column 2');
    const rule = await ruledXs(page, 390, 430, TEXT_TOP_PX + 4, 9.5 * PX_PER_IN);
    expect(rule.length, 'the line came with the text').toBeGreaterThan(0);
    for (const x of rule) expectAt(x, 4.25, 'the line between two equal columns');
});

test('the Columns dialog by keyboard: refused entries, Enter is OK, Escape is Cancel (#705)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    const textInput = page.locator('textarea[data-nge-hidden-input]');
    await openLetter(page);
    await columnsButton(page).focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    const dialog = columnsDialog(page);
    await expect(dialog.getByRole('button', { name: 'One' }), 'the first control').toBeFocused();

    /* 6.5 in holds 13 columns of half an inch. */
    const count = dialog.getByLabel('Number of columns');
    await count.focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('14');
    await page.keyboard.press('Enter');
    await expect(dialog.getByRole('alert')).toHaveText('Enter a number of columns from 1 to 13.');
    await expect(count, 'the refused number went back').toHaveValue('1');
    await expect(dialog, 'and that Enter did not close the dialog').toBeVisible();

    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('3');
    await page.keyboard.press('Tab');
    await expect(dialog.getByRole('alert')).toHaveText('');
    await expect(width(page, 1)).toBeFocused();
    expect(await table(page)).toEqual([
        ['1.83', '0.5'],
        ['1.83', '0.5'],
        ['1.83', ''],
    ]);
    /* Three equal columns are at most a third of the text wide. */
    await page.keyboard.type('4');
    await page.keyboard.press('Tab');
    await expect(dialog.getByRole('alert')).toHaveText(
        'Enter the column width from 0.5" to 2.17".',
    );
    await expect(width(page, 1)).toHaveValue('1.83');

    /* The document's page-break shortcut is not the dialog's. */
    await page.keyboard.press('ControlOrMeta+Enter');
    await settle(page);
    await expect(dialog).toBeVisible();
    expect(await hasUnsaved(page), 'no page break behind the dialog').toBe(false);

    /* Escape: nothing happened, the keys are back in the text (#1444). */
    await page.keyboard.press('Escape');
    await expect(dialog).toHaveCount(0);
    await expect(textInput).toBeFocused();
    expect(await hasUnsaved(page)).toBe(false);

    /* Again, and Enter this time. */
    await columnsButton(page).focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await count.focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('3');
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await expect(textInput).toBeFocused();
    await settle(page);
    expectAt(
        (await lineAt(page, 0, 330, TEXT_TOP_PX + 6)).start,
        1 + 11 / 6 + 0.5,
        'column 2 of three',
    );
    expectAt(
        (await lineAt(page, 0, 552, TEXT_TOP_PX + 6)).start,
        1 + 2 * (11 / 6 + 0.5),
        'column 3 of three',
    );
});

test('OK, Apply and the checked menu items change nothing: no Undo step, no banner after a reload (#812)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    const dialogs: string[] = [];
    page.on('dialog', (d) => {
        dialogs.push(d.type());
        void d.accept();
    });
    /* A section as Word saves its Left preset with the line between. */
    await openLetter(
        page,
        letter(
            '<w:cols w:num="2" w:sep="1" w:space="720" w:equalWidth="0">' +
                '<w:col w:w="2640" w:space="720"/><w:col w:w="6000"/></w:cols>',
        ),
    );
    await recordReplies(page);
    const undoButton = page.getByRole('button', { name: 'Undo' });
    await expect(undoButton).toBeDisabled();

    await openColumnsDialog(page);
    expect(await table(page)).toEqual([
        ['1.83', '0.5'],
        ['4.17', ''],
    ]);
    await expect(columnsDialog(page).getByLabel('Line between')).toBeChecked();
    await columnsDialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(columnsDialog(page)).toHaveCount(0);

    expect(await checkedIn(page, columnsButton(page))).toEqual(['Left']);
    await chooseColumns(page, 'Left');

    expect(await checkedIn(page, marginsButton(page))).toEqual(['Normal']);
    await marginsButton(page).click();
    await page.getByRole('menuitemradio', { name: /^Normal/ }).click();

    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await pageSetup(page).getByRole('button', { name: 'Apply' }).click();
    await expect(pageSetup(page)).toHaveCount(0);
    await settle(page);

    /* The dialogs saw no change and asked nothing; the menus asked, and the
       engine refused nothing. */
    expect(await asked(page, /^SET_(COLUMNS|PAGE|SECTION)/)).toEqual([
        'SET_COLUMNS->SELECTION_CHANGED',
        'SET_PAGE_MARGINS->SELECTION_CHANGED',
    ]);
    await expect(undoButton, 'no step to undo').toBeDisabled();
    expect(await hasUnsaved(page)).toBe(false);

    /* The worker's own marker, which the next boot reads, agrees. */
    expect((await eventLog(page)).clean).toBe(true);
    const reload = async () => {
        await page.reload();
        await page.waitForFunction(() => (window as any).__paintIdle === true);
        await expect(page.locator('.nge-shell')).toBeVisible();
    };
    await reload();
    expect(dialogs, 'no unsaved-changes prompt').not.toContain('beforeunload');
    await expect(page.locator(BANNER)).toHaveCount(0);

    /* The same controls, with a change: both are back. */
    await openTab(page, 'Layout');
    await page.locator('.editor-page').first().click({ position: { x: 120, y: 110 } });
    await chooseColumns(page, 'Two');
    await expect.poll(() => hasUnsaved(page)).toBe(true);
    expect((await eventLog(page)).clean).toBe(false);
    await reload();
    expect(dialogs).toContain('beforeunload');
    await expect(page.locator(BANNER)).toBeVisible();
});

test('Margins: Word\'s presets move the text, Custom Margins opens Page Setup on them', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    await marginsButton(page).click();
    expect(await menuItems(page)).toEqual({
        names: ['Normal', 'Narrow', 'Moderate', 'Wide', 'Office 2003 Default', 'Custom Margins'],
        checked: ['Normal'],
    });
    await page.keyboard.press('Escape');

    for (const { name, top, side } of [
        { name: 'Narrow', top: 0.5, side: 0.5 },
        { name: 'Moderate', top: 1, side: 0.75 },
        { name: 'Wide', top: 1, side: 2 },
        { name: 'Office 2003 Default', top: 1, side: 1.25 },
        { name: 'Normal', top: 1, side: 1 },
    ]) {
        await marginsButton(page).click();
        await page.getByRole('menuitemradio', { name: new RegExp(`^${name}`) }).click();
        await toStart(page);
        const at = await caretOn(page);
        expectAt(at.x, side, `${name}: left`);
        /* The caret hangs a little below the line's top. */
        expect(at.y, `${name}: top`).toBeGreaterThanOrEqual(top * PX_PER_IN - 1);
        expect(at.y, `${name}: top`).toBeLessThanOrEqual(top * PX_PER_IN + 4);
        await page.keyboard.press('End');
        const end = (await caretOn(page)).x;
        const right = (PAGE_W_IN - side) * PX_PER_IN;
        expect(end, `${name}: right`).toBeLessThanOrEqual(right + 1);
        expect(end, `${name}: right`).toBeGreaterThan(right - 70);
        expect(await checkedIn(page, marginsButton(page))).toEqual([name]);
    }

    await marginsButton(page).click();
    await page.getByRole('menuitem', { name: /^Custom Margins/ }).click();
    const dialog = pageSetup(page);
    await expect(dialog.getByLabel('Top')).toBeFocused();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('1.5');
    await page.keyboard.press('Enter');
    await expect(dialog).toHaveCount(0);
    await toStart(page);
    const at = await caretOn(page);
    expectAt(at.x, 1, 'the other margins stay');
    expect(at.y).toBeGreaterThanOrEqual(1.5 * PX_PER_IN - 1);
    expect(at.y).toBeLessThanOrEqual(1.5 * PX_PER_IN + 4);
    expect(await checkedIn(page, marginsButton(page)), 'no preset has a 1.5 in top').toEqual([]);

    /* Margins that leave no room are said so, and nothing is applied. */
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await dialog.getByLabel('Left').fill('5');
    await dialog.getByLabel('Right').fill('5');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog.getByRole('alert')).toHaveText(/leave no room for text/);
    await page.keyboard.press('Escape');
    await toStart(page);
    expectAt((await caretOn(page)).x, 1, 'the refused margins');
});

test('in a right-to-left host the inch mark stays behind its number (#685)', async ({ page }) => {
    await openLetter(page);
    await page.locator('.nge-ribbon').evaluate((el) => el.setAttribute('dir', 'rtl'));
    await marginsButton(page).click();
    /* `1"` as it is drawn: the mark to the right of the digit. */
    const [digit, mark] = await page
        .getByRole('menuitemradio', { name: /^Normal/ })
        .locator('.nge-layout-menu__measures > span')
        .first()
        .evaluate((el) => {
            const walk = document.createTreeWalker(el, NodeFilter.SHOW_TEXT);
            let last: Text | undefined;
            while (walk.nextNode()) last = walk.currentNode as Text;
            const left = (i: number) => {
                const range = document.createRange();
                range.setStart(last!, i);
                range.setEnd(last!, i + 1);
                return range.getBoundingClientRect().left;
            };
            return [left(last!.length - 2), left(last!.length - 1)];
        });
    expect(mark!, `the mark at ${mark}, the digit at ${digit}`).toBeGreaterThan(digit!);
});

test('Page Setup: the section direction runs the columns from the right (#705)', async ({ page }) => {
    test.setTimeout(60_000);
    await openLetter(page);
    await chooseColumns(page, 'Left');
    await toStart(page);
    expectAt((await caretOn(page)).x, 1, 'left to right: the document starts on the left');

    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const dialog = pageSetup(page);
    const direction = dialog.getByRole('radiogroup', { name: 'Section direction' });
    await expect(direction.getByRole('radio', { name: 'Left-to-right' })).toHaveAttribute(
        'aria-checked',
        'true',
    );
    await direction.getByRole('radio', { name: 'Right-to-left' }).click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);

    /* The first column (1.83 in) is now the rightmost, so the page shows
       Word's Right: the text starts 7.5 - 1.83 in from the left. */
    await toStart(page);
    expectAt((await caretOn(page)).x, 7.5 - 11 / 6, 'the document starts in the right column');
    expect(await checkedIn(page, columnsButton(page))).toEqual(['Right']);
    expect(await savedDocumentXml(page)).toMatch(/<w:cols .*<w:bidi\/>.*<\/w:sectPr>/s);

    /* A preset names the side of the PAGE its narrow column is on. */
    await chooseColumns(page, 'Left');
    await toStart(page);
    expectAt((await caretOn(page)).x, 1 + 11 / 6 + 0.5, 'Left in a right-to-left section');
    expect(await checkedIn(page, columnsButton(page))).toEqual(['Left']);
});

test('Page Setup: a right-to-left section numbers its lines on the right (#487)', async ({ page }) => {
    test.setTimeout(60_000);
    await openLetter(page, letter('<w:lnNumType w:countBy="1"/>'));
    const FIRST_LINE: [number, number] = [TEXT_TOP_PX, TEXT_TOP_PX + 16];
    const inLeftMargin = () => firstInk(page, 20, 92, ...FIRST_LINE);
    const inRightMargin = () => firstInk(page, 724, 800, ...FIRST_LINE);
    expect(await inLeftMargin(), 'left to right: the 1 ends 0.25 in before the text').toBeGreaterThan(60);
    expect(await inRightMargin()).toBeUndefined();

    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const dialog = pageSetup(page);
    await dialog.getByRole('radio', { name: 'Right-to-left' }).click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    /* 0.25 in past the right edge of the text (7.5 in). */
    const one = await inRightMargin();
    expect(one, 'the 1 is painted in the right margin').toBeGreaterThanOrEqual(7.75 * PX_PER_IN);
    expect(one).toBeLessThanOrEqual(7.75 * PX_PER_IN + 4);
    expect(await inLeftMargin(), 'nothing is left of the text any more').toBeUndefined();
});

test('a Word document with a gutter: the binding side of a mirrored page (#610)', async ({ page }) => {
    /* Letter, 1 in margins, a 0.5 in gutter, mirrored margins: 6 in of text,
       set in from the left on page 1 and from the right on page 2. */
    test.setTimeout(60_000);
    await boot(page);
    await openTab(page, 'Layout');
    await openDocx(page, 'gutter.docx', fixture('gutter_mirrored.docx'));
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Three:');

    const one = await lineAt(page, 0, 200, TEXT_TOP_PX + 6);
    expectAt(one.start, 1.5, 'page 1: the margin and the gutter');
    expect(one.end).toBeLessThanOrEqual(7.5 * PX_PER_IN + 1);
    expect(one.end).toBeGreaterThan(6.7 * PX_PER_IN);

    await scrollToPage(page, 1);
    const two = await lineAt(page, 1, 200, TEXT_TOP_PX + 6);
    expectAt(two.start, 1, 'page 2: only the margin');
    expect(two.end, 'page 2 leaves the gutter on its right').toBeLessThanOrEqual(7 * PX_PER_IN + 1);
    expect(two.end).toBeGreaterThan(6.2 * PX_PER_IN);

    /* The gutter is not a margin: Page Setup shows the file's own inch, and
       an Apply that changes nothing leaves the document alone. */
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await expect(pageSetup(page).getByLabel('Inside')).toHaveValue('1');
    await pageSetup(page).getByRole('button', { name: 'Apply' }).click();
    await settle(page);
    expect(await hasUnsaved(page)).toBe(false);
});

test('Page Setup: a turned page and a new margin in one visit are one Undo step (#874)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await openLetter(page);
    await recordReplies(page);
    /** The page's size in inches and where its text starts. */
    const expectPage = async (w: number, h: number, left: number, what: string) => {
        await settle(page);
        const box = (await card(page, 0).boundingBox())!;
        expectAt(box.width, w, `${what}: width`);
        expectAt(box.height, h, `${what}: height`);
        await toStart(page);
        expectAt((await caretOn(page)).x, left, `${what}: left margin`);
    };
    await expectPage(8.5, 11, 1, 'as opened');

    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const dialog = pageSetup(page);
    await dialog.getByRole('radio', { name: 'Landscape' }).click();
    await dialog.getByLabel('Left').fill('2');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await expectPage(11, 8.5, 2, 'applied');
    expect(await asked(page, /^SET_(PAGE|SECTION)/)).toEqual([
        'SET_PAGE_SETUP->SELECTION_CHANGED',
    ]);
    const xml = await savedDocumentXml(page);
    expect(xml).toContain('<w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>');
    expect(xml).toMatch(/<w:pgMar [^>]*w:left="2880"/);

    /* One Ctrl+Z takes both back, and there is nothing else to undo. */
    await undo(page);
    await expectPage(8.5, 11, 1, 'undone');
    await expect(page.getByRole('button', { name: 'Undo' })).toBeDisabled();
    await page.getByRole('button', { name: 'Redo' }).click();
    await expectPage(11, 8.5, 2, 'redone');
});

test('Page Setup: Mirror margins turns the even pages around, and the file says so (#610)', async ({
    page,
}) => {
    /* Three A4 pages, one line each: 2 in inside, 0.5 in outside. */
    test.setTimeout(90_000);
    await boot(page);
    await openTab(page, 'Layout');
    const source = fixture('mirror_margins.docx');
    await openDocx(page, 'mirror_margins.docx', source);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Page three');
    const settings = readZipEntry(source, 'word/settings.xml');
    expect(settings).toContain('<w:mirrorMargins/>');

    const starts = async (): Promise<number[]> => {
        const xs: number[] = [];
        for (const idx of [0, 1]) {
            await scrollToPage(page, idx);
            xs.push((await lineAt(page, idx, 300, TEXT_TOP_PX + 6)).start);
        }
        return xs;
    };
    const expectStarts = async (odd: number, even: number, what: string) => {
        const [one, two] = await starts();
        expectAt(one!, odd, `${what}: page 1`);
        expectAt(two!, even, `${what}: page 2`);
    };
    await expectStarts(2, 0.5, 'as opened');

    /* The dialog shows what the document says, in Word's words. */
    const dialog = pageSetup(page);
    const multiple = dialog.getByLabel('Multiple pages');
    const labels = () =>
        dialog
            .getByRole('group', { name: 'Margins' })
            .locator('label')
            .evaluateAll((els) => els.map((el) => el.textContent!.trim()));
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await expect(multiple).toHaveValue('mirror');
    expect(await labels()).toEqual(['Top', 'Bottom', 'Inside', 'Outside']);
    await expect(dialog.getByLabel('Inside')).toHaveValue('2');
    await expect(dialog.getByLabel('Outside')).toHaveValue('0.5');

    await multiple.selectOption({ label: 'Normal' });
    expect(await labels()).toEqual(['Top', 'Bottom', 'Left', 'Right']);
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await expectStarts(2, 2, 'without mirrored margins');
    expect(await savedPart(page, 'word/settings.xml')).toBe(
        settings.replace('<w:mirrorMargins/>', ''),
    );
    await marginsButton(page).click();
    await expect(page.getByRole('menuitemradio', { name: /^Normal/ })).toContainText('Left: 1"');
    await page.keyboard.press('Escape');

    /* Back on, with a new inside margin in the same visit: one step. */
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await expect(multiple).toHaveValue('normal');
    await multiple.selectOption({ label: 'Mirror margins' });
    await dialog.getByLabel('Inside').fill('1.5');
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await expectStarts(1.5, 0.5, 'mirrored again');
    expect(await savedPart(page, 'word/settings.xml')).toBe(settings);
    await marginsButton(page).click();
    await expect(page.getByRole('menuitemradio', { name: /^Normal/ })).toContainText('Inside: 1"');
    await page.keyboard.press('Escape');
    await undo(page);
    await expectStarts(2, 2, 'one Undo');
});
