import { expect, type Locator, type Page } from '@playwright/test';
import { readZipEntry } from '../zip-append';
import { settle } from './editor';
import { openFile } from './files';
import { DOCX_MIME } from './tables';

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
    /* The answer, then the list the pane asks for when it has it: the pane may
       be empty now because the changes themselves have not come yet. */
    await settle(page);
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(0);
}

/** File -> Save; the downloaded `.docx`. */
export { saveFile as saveThroughFileMenu } from './files';

/** File -> Open of `bytes`. */
export async function openThroughFileMenu(page: Page, bytes: Buffer): Promise<void> {
    await openFile(page, { name: 'reviewed.docx', mimeType: DOCX_MIME, buffer: bytes });
}

/** One part of a saved package as text. */
export function partXml(bytes: Buffer, name: string): string {
    const part = readZipEntry(bytes, name);
    if (part === undefined) throw new Error(`no ${name} in the package`);
    return new TextDecoder().decode(part);
}
