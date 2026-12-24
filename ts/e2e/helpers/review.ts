import { expect, type Locator, type Page } from '@playwright/test';
import { readZipEntry } from '../zip-append';
import { openTab, ribbonTool, settle } from './editor';
import { openFile } from './files';
import { DOCX_MIME } from './tables';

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

/**
 * Accept or reject the change of one row with its own button. A row names its
 * change by what that changed (`revision_id`), and the pane asks for its list
 * once the typing has paused: a row from the middle of a word names no change
 * any more, and the engine refuses it (issue #960). So the press waits for the
 * row of the change as it is now.
 */
export async function decide(row: Locator, what: 'Accept' | 'Reject'): Promise<void> {
    const current = () =>
        row.evaluate(async (li) => {
            const all = await (window as any).__engineClient.revisionsSnapshot();
            const { revisionId } = (li as HTMLElement).dataset;
            return all.some((r: any) => String(r.revision_id) === revisionId);
        });
    await expect.poll(current).toBe(true);
    await row.getByRole('button', { name: `${what} revision` }).click();
}

/** The toolbar's Accept all / Reject all. */
export async function decideAll(page: Page, what: 'Accept' | 'Reject'): Promise<void> {
    await (await ribbonTool(page, 'Review', `${what} all revisions`)).click();
    /* The answer, then the list the pane asks for when it has it: the pane may
       be empty now because the changes themselves have not come yet. */
    await settle(page);
    await settle(page);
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
export { saveFile as saveThroughFileMenu } from './files';

/** File -> Open of `bytes`. */
export async function openThroughFileMenu(page: Page, bytes: Uint8Array): Promise<void> {
    const buffer = Buffer.from(bytes);
    await openFile(page, { name: 'reviewed.docx', mimeType: DOCX_MIME, buffer });
}

/** One part of a saved package as text. */
export function partXml(bytes: Buffer, name: string): string {
    const part = readZipEntry(bytes, name);
    if (part === undefined) throw new Error(`no ${name} in the package`);
    return new TextDecoder().decode(part);
}
