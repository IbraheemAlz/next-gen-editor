import { readFileSync } from 'node:fs';
import { expect, type Locator, type Page } from '@playwright/test';
import { readZipEntry } from '../zip-append';

/* The review shelf as a user drives it (issues #618 / #804 / #368): the
 * Track changes toggle, the review pane's rows and their buttons, and
 * File -> Save / Open for what the file carries. */

/** Press the Track changes toggle and wait for the engine's answer. */
export async function setTracking(page: Page, on: boolean): Promise<void> {
    const toggle = page.getByRole('button', { name: 'Track changes', exact: true });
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
    await page.getByRole('button', { name: `${what} all revisions` }).click();
    await expect(reviewRows(page)).toHaveCount(0);
}

/** File -> Save; the downloaded `.docx`. */
export async function saveThroughFileMenu(page: Page): Promise<Buffer> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return readFileSync(await (await download).path());
}

/** File -> Open of `bytes`; done once that document is in the window. A
 *  reopened file shows the very text and rows of the one it replaces, so
 *  nothing on the page says when (issue #960). */
export async function openThroughFileMenu(page: Page, bytes: Uint8Array): Promise<void> {
    const loaded = page.evaluate(
        () =>
            new Promise<void>((resolve) => {
                const off = (window as any).__engineClient.subscribe((evt: { type: string }) => {
                    if (evt.type !== 'DOCUMENT_LOADED') return;
                    off();
                    resolve();
                });
            }),
    );
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'reviewed.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(bytes),
    });
    await loaded;
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);
}

/** One part of a saved package as text. */
export function partXml(bytes: Buffer, name: string): string {
    const part = readZipEntry(bytes, name);
    if (part === undefined) throw new Error(`no ${name} in the package`);
    return new TextDecoder().decode(part);
}
