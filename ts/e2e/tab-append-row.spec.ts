import { test, expect, type Page } from '@playwright/test';
import { boot, burst, ribbonTool, settle } from './helpers/editor';
import { reviewRows } from './helpers/review';
import { documentXml, protectionSettingsXml, readZipEntry, storedDocx } from './helpers/docx';
import { expectNoMessage, toast } from './helpers/messages';

/* Issues #745 / #601 - the real Tab key in a table's LAST cell appends a row
 * (Word), and that is an edit although it travels as a caret move:
 *
 *  - a protected document refuses it (it used to grow a read-only table) and
 *    says why in the toast; walking the cells still works; one for tracked
 *    changes records it (#814);
 *  - an accepted one leaves the document unsaved;
 *  - with Track Changes on the row is an inserted row: the review pane lists
 *    it, Reject all removes it, a save writes `<w:trPr><w:ins>`;
 *  - a crash replays it: the recovered document has the same recorded row.
 *
 * `__dispatch` only opens the fixture and saves for reading; the click, the
 * Tab key, typing and the review toolbar are the shell's own. */

declare global {
    interface Window {
        __dispatch: (cmd: unknown) => Promise<any>;
    }
}

const p = (t: string): string => `<w:p><w:r><w:t>${t}</w:t></w:r></w:p>`;
const tc = (t: string): string => `<w:tc><w:tcPr><w:tcW w:w="3000" w:type="dxa"/></w:tcPr>${p(t)}</w:tc>`;
/* intro / one row `left | right` / outro */
const BODY =
    p('intro') +
    '<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="3000"/><w:gridCol w:w="3000"/></w:tblGrid>' +
    `<w:tr>${tc('left')}${tc('right')}</w:tr></w:tbl>` +
    p('outro') +
    '<w:sectPr/>';

const tableRows = (page: Page) => page.locator('table[role="table"] tr[role="row"]');

/** Boot and open the fixture, protected as `edit` when given. */
async function open(page: Page, edit?: Parameters<typeof protectionSettingsXml>[0]): Promise<void> {
    await boot(page);
    const bytes = Array.from(
        storedDocx(
            documentXml(BODY),
            undefined,
            edit === undefined ? undefined : protectionSettingsXml(edit),
        ),
    );
    const loaded = await page.evaluate(async (arr: number[]) => {
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') (window as any).__lastSel = e;
        });
        return window.__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new Uint8Array(arr),
            format: 'docx',
            name: 'table.docx',
        });
    }, bytes);
    expect(loaded.type).toBe('DOCUMENT_LOADED');
    await expect(tableRows(page)).toHaveCount(1);
}

/** The caret's `[row, col]`. */
async function caretCell(page: Page): Promise<[number, number]> {
    await settle(page);
    return page.evaluate(() => {
        const cell = (window as any).__lastSel.range.end.path.steps.find((s: any) => s.kind === 'CELL');
        return [cell.row, cell.col];
    });
}

/** After the first letter of cell `col` of the first row. */
const inCell = (col: number) => ({
    path: { steps: [{ kind: 'BLOCK', idx: 1 }, { kind: 'CELL', row: 0, col }, { kind: 'BLOCK', idx: 0 }] },
    offset: 1,
});

/** A real mouse click on the first letter of cell `col` of the first row:
 *  the point is the engine's own caret rect there. */
async function clickCell(page: Page, col: number): Promise<void> {
    const caret = await page.evaluate(async (at) => {
        const home = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
        const sel = await window.__dispatch({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
        await window.__dispatch({ type: 'SET_SELECTION', range: { start: home, end: home }, caret: home });
        return sel.caret as { x: number; y: number; h: number };
    }, inCell(col));
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = (await canvas.boundingBox())!;
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    await page.mouse.click(box.x + caret.x / dpr, box.y + (caret.y + caret.h / 2) / dpr);
    expect(await caretCell(page)).toEqual([0, col]);
}

/** The unload guard's own question. */
const unsaved = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__engineClient.hasUnsavedChanges === true);

async function savedXml(page: Page): Promise<string> {
    const bytes = await page.evaluate(async () => {
        const evt = await window.__dispatch({ type: 'SAVE_DOCX' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(JSON.stringify(evt));
        return Array.from(evt.bytes as Uint8Array);
    });
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

async function trackChangesOn(page: Page): Promise<void> {
    const track = await ribbonTool(page, 'Review', 'Track changes');
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
}


for (const [edit, why] of [
    ['readOnly', 'read-only'],
    ['comments', 'comments only'],
    ['forms', 'filling in forms'],
] as const) {
    test(`a ${edit}-protected table does not grow by Tab`, async ({ page }) => {
        await open(page, edit);
        await clickCell(page, 0);
        await page.keyboard.press('Tab');
        expect(await caretCell(page), 'Tab walks the cells').toEqual([0, 1]);
        await expectNoMessage(toast(page));
        expect(await unsaved(page), 'a cell step is no edit').toBe(false);

        await page.keyboard.press('Tab');
        expect(await caretCell(page), 'the caret stays').toEqual([0, 1]);
        await expect(toast(page)).toContainText(`This document is protected (${why})`);
        await expect(tableRows(page)).toHaveCount(1);
        expect(await unsaved(page), 'a refused edit changes nothing').toBe(false);
        expect((await savedXml(page)).match(/<w:tr[ >]/g)).toHaveLength(1);
    });
}

/* Issue #814 - it takes every change that is recorded. */
test('a document for tracked changes grows by Tab, the new row recorded', async ({ page }) => {
    await open(page, 'trackedChanges');
    await clickCell(page, 1);
    await page.keyboard.press('Tab');
    expect(await caretCell(page)).toEqual([1, 0]);
    await expectNoMessage(toast(page));
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Table row inserted');
    expect(await savedXml(page)).toMatch(/<w:trPr>\s*<w:ins [^>]*\/>\s*<\/w:trPr>/);
});

test('the row Tab appends leaves the document unsaved; a cell step does not', async ({ page }) => {
    await open(page);
    await clickCell(page, 0);
    await page.keyboard.press('Tab');
    expect(await caretCell(page)).toEqual([0, 1]);
    expect(await unsaved(page), 'a cell step is no edit').toBe(false);
    await page.keyboard.press('Tab');
    expect(await caretCell(page)).toEqual([1, 0]);
    await expect(tableRows(page)).toHaveCount(2);
    expect(await unsaved(page), 'the new row is an edit').toBe(true);
});

test('review mode: the row Tab appends is listed, saved as inserted, and rejected', async ({ page }) => {
    await open(page);
    await clickCell(page, 1);
    await trackChangesOn(page);
    await page.keyboard.press('Tab');
    expect(await caretCell(page)).toEqual([1, 0]);
    await expect(tableRows(page)).toHaveCount(2);

    const rows = reviewRows(page);
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Table row inserted');
    await expect(rows.first()).toContainText('row 2');
    expect(await savedXml(page)).toMatch(/<w:trPr>\s*<w:ins [^>]*\/>\s*<\/w:trPr>/);

    /* Typing goes into the new row; Reject takes both away. */
    await page.keyboard.type('new');
    await (await ribbonTool(page, 'Review', 'Reject all revisions')).click();
    await expect(tableRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toHaveCount(0);
    const xml = await savedXml(page);
    expect(xml).not.toContain('new');
    expect(xml).toContain('right');
});

test('review mode: the appended row survives a crash as an inserted row', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page);
    await trackChangesOn(page);
    /* The caret goes in by position, not by a click: the replay has no
       layout to resolve a logged click with (issue #708). Then a real wasm
       trap right after the second input below is applied and logged. */
    await page.evaluate(async (at) => {
        await window.__dispatch({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
        await (window as any).__engineClient.armTrap(2);
    }, inCell(1));
    await burst(page, [{ key: 'Tab' }, 'crash']);
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, { timeout: 30_000 });
    const info = await page.evaluate(() => (window as any).__engineClient.lastRecovery);
    expect(info.appliedCommands).toBeGreaterThanOrEqual(2);

    await expect(tableRows(page)).toHaveCount(2);
    const xml = await savedXml(page);
    expect(xml).toMatch(/<w:trPr>\s*<w:ins [^>]*\/>\s*<\/w:trPr>/);
    expect(xml.indexOf('crash')).toBeGreaterThan(xml.indexOf('right'));
    await (await ribbonTool(page, 'Review', 'Reject all revisions')).click();
    await expect(tableRows(page)).toHaveCount(1);
});
