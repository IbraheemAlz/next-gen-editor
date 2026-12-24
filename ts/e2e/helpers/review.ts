import { readFileSync } from 'node:fs';
import { expect, type Locator, type Page } from '@playwright/test';
import { readZipEntry } from '../zip-append';
import { ribbonTool } from './editor';

/* The review shelf as a user drives it (issues #618 / #804 / #368): the
 * Track changes toggle, the review pane's rows and their buttons, and
 * File -> Save / Open for what the file carries. */

/** Press the Track changes toggle and wait for the engine's answer. */
export async function setTracking(page: Page, on: boolean): Promise<void> {
    const toggle = await ribbonTool(page, 'Review', 'Track changes');
    await expect(toggle).toHaveAttribute('aria-pressed', String(!on));
    await toggle.click();
    await expect(toggle).toHaveAttribute('aria-pressed', String(on));
}

/** The review pane's rows. */
export const reviewRows = (page: Page): Locator =>
    page.getByRole('complementary', { name: 'Track changes' }).locator('.nge-tc__row');

/** Accept or reject the change of one row with its own button. */
export async function decide(row: Locator, what: 'Accept' | 'Reject'): Promise<void> {
    await row.getByRole('button', { name: `${what} revision` }).click();
}

/** The toolbar's Accept all / Reject all. */
export async function decideAll(page: Page, what: 'Accept' | 'Reject'): Promise<void> {
    await (await ribbonTool(page, 'Review', `${what} all revisions`)).click();
    await expect(reviewRows(page)).toHaveCount(0);
}

/** File -> Save; the downloaded `.docx`. */
export async function saveThroughFileMenu(page: Page): Promise<Buffer> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return readFileSync(await (await download).path());
}

/** File -> Open of `bytes`. */
export async function openThroughFileMenu(page: Page, bytes: Buffer): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'reviewed.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: bytes,
    });
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);
}

/** One part of a saved package as text. */
export function partXml(bytes: Buffer, name: string): string {
    const part = readZipEntry(bytes, name);
    if (part === undefined) throw new Error(`no ${name} in the package`);
    return new TextDecoder().decode(part);
}
