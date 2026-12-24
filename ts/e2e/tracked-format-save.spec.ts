import { readFileSync } from 'node:fs';
import { test, expect, type Page } from '@playwright/test';
import { boot, burst, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './zip-append';

/* Issue #381 — a formatting change made with Track Changes on survives a
 * save. Before the fix the engine recorded the change in memory only: the
 * writer had no path for a NEW `<w:rPrChange>`, so the saved file showed
 * the bold as untracked and the reopened document listed no revision.
 *
 * Real UI end to end: the toolbar's Track changes toggle, Shift+Arrow keys
 * and Ctrl+B through the hidden textarea (one synchronous `burst`), File →
 * Save (the download), File → Open of that download, and the review pane's
 * row + its Accept / Reject buttons. `__dispatch` only seeds the text and
 * parks the caret. Assertions read the downloaded package, the review pane
 * (`revisions_snapshot`) and the accessibility mirror's bold run (engine
 * truth, valid under headless Chrome). */

async function seed(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const dispatch = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        const pos = (offset: number) => ({ path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset });
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'Hello brave world' });
        await dispatch({
            type: 'SET_SELECTION',
            range: { start: pos(6), end: pos(6) },
            caret: pos(6),
        });
    });
}

/** File → Save; the downloaded `.docx` bytes. */
async function saveThroughFileMenu(page: Page): Promise<Buffer> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const path = await (await download).path();
    return readFileSync(path);
}

/** File → Open of `bytes`. */
async function openThroughFileMenu(page: Page, bytes: Buffer): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'tracked.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: bytes,
    });
}

test('a tracked Ctrl+B is saved as a formatting revision that reopens, accepts and rejects (#381)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await seed(page);

    const track = await ribbonTool(page, 'Review', 'Track changes');
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');

    /* Select "brave" with Shift+ArrowRight and bold it with Ctrl+B. */
    const shiftRight = { key: 'ArrowRight', shift: true };
    await burst(page, [shiftRight, shiftRight, shiftRight, shiftRight, shiftRight, 'B']);
    await settle(page);

    const paragraph = page.locator('.a11y-mirror > p').first();
    const spans = paragraph.locator('span');
    await expect(spans).toHaveText(['Hello ', 'brave', ' world']);
    await expect(spans.nth(1)).toHaveCSS('font-weight', '700');

    const sidebar = page.getByRole('complementary', { name: 'Track changes' });
    const rows = sidebar.locator('.nge-tc__row');
    await sidebar.getByRole('button', { name: 'Refresh' }).click();
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Formatted');

    /* The saved package carries the change as the run's <w:rPrChange>,
     * holding the previous (empty) run properties. */
    const saved = await saveThroughFileMenu(page);
    const xml = new TextDecoder().decode(readZipEntry(saved, 'word/document.xml'));
    expect(xml).toMatch(
        /<w:rPr><w:b\/><w:bCs\/><w:rPrChange w:id="\d+" w:author="[^"]*" w:date="[^"]*"><w:rPr\/><\/w:rPrChange><\/w:rPr><w:t xml:space="preserve">brave<\/w:t>/,
    );

    /* Reopen the download: the review pane lists the formatting change. */
    await openThroughFileMenu(page, saved);
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);
    await expect(spans).toHaveText(['Hello ', 'brave', ' world'], { timeout: 15_000 });
    await sidebar.getByRole('button', { name: 'Refresh' }).click();
    await expect(rows).toHaveCount(1);
    await expect(rows.first()).toContainText('Formatted');

    /* Accept keeps the bold and drops the record. */
    await rows.first().getByRole('button', { name: 'Accept revision' }).click();
    await expect(rows).toHaveCount(0);
    await expect(spans.nth(1)).toHaveCSS('font-weight', '700');

    /* Reopen again; Reject restores the plain word. */
    await openThroughFileMenu(page, saved);
    await sidebar.getByRole('button', { name: 'Refresh' }).click();
    await expect(rows).toHaveCount(1);
    await rows.first().getByRole('button', { name: 'Reject revision' }).click();
    await expect(rows).toHaveCount(0);
    await expect(paragraph).toHaveText('Hello brave world');
    await expect(paragraph.locator('span')).toHaveCount(1);
    await expect(paragraph.locator('span').first()).not.toHaveCSS('font-weight', '700');
});
