import { readFileSync } from 'node:fs';
import { expect, type Locator, type Page } from '@playwright/test';
import { readZipEntry } from '../zip-append';
import { openTab, settle } from './editor';

/* The review shelf as a user drives it (issues #618 / #804 / #368): the
 * Track changes toggle, the review pane's rows and their buttons, and
 * File -> Save / Open for what the file carries. */

/** Press the Track changes toggle and wait for the engine's answer. */
export async function setTracking(page: Page, on: boolean): Promise<void> {
    await openTab(page, 'Review');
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

export type MarkupViewName = 'All Markup' | 'Simple Markup' | 'No Markup' | 'Original';

/** The button that says how the page shows tracked changes. */
export const viewButton = (page: Page, name: MarkupViewName): Locator =>
    page.getByRole('button', { name: `Markup view: ${name}` });

/** Choose a markup view from its menu. */
export async function showMarkup(page: Page, name: MarkupViewName): Promise<void> {
    await openTab(page, 'Review');
    await page.getByRole('button', { name: /^Markup view:/ }).click();
    await page.getByRole('menuitemradio', { name, exact: true }).click();
    await expect(viewButton(page, name)).toBeVisible();
}

/** Press Previous / Next change, or Accept / Reject and move to next. */
export async function step(
    page: Page,
    what: 'Previous change' | 'Next change' | 'Accept and move to next' | 'Reject and move to next',
): Promise<void> {
    await openTab(page, 'Review');
    await page.getByRole('button', { name: what, exact: true }).click();
    await settle(page);
}

/** File -> Save; the downloaded `.docx`. */
export async function saveThroughFileMenu(page: Page): Promise<Buffer> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return readFileSync(await (await download).path());
}

/** File -> Open of `bytes`; done when the document is the one of the file. */
export async function openThroughFileMenu(page: Page, bytes: Buffer): Promise<void> {
    const opened = page.evaluate(
        () =>
            new Promise<void>((done) => {
                const { __engineClient: client } = window as unknown as {
                    __engineClient: { subscribe(fn: (e: { type: string }) => void): () => void };
                };
                const stop = client.subscribe((e) => {
                    if (e.type !== 'DOCUMENT_LOADED') return;
                    stop();
                    done();
                });
            }),
    );
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'reviewed.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: bytes,
    });
    await opened;
    await settle(page);
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);
}

/** One part of a saved package as text. */
export function partXml(bytes: Buffer, name: string): string {
    const part = readZipEntry(bytes, name);
    if (part === undefined) throw new Error(`no ${name} in the package`);
    return new TextDecoder().decode(part);
}
