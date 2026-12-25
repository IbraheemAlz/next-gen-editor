import { expect, type Locator, type Page } from '@playwright/test';
import { ribbonTool, settle } from './editor';

/* Home > Paragraph options…, as a user drives it. */

export const paragraphDialog = (page: Page): Locator =>
    page.getByRole('dialog', { name: 'Paragraph', exact: true });

/** The dialog's list of alignments; the dialog is open then. */
export async function alignments(page: Page): Promise<Locator> {
    await (await ribbonTool(page, 'Home', 'Paragraph options…')).click();
    await expect(paragraphDialog(page)).toBeVisible();
    return paragraphDialog(page).getByLabel('Alignment', { exact: true });
}

/** The paragraphs of the selection get the alignment the dialog calls `name`. */
export async function align(page: Page, name: string): Promise<void> {
    await (await alignments(page)).selectOption(name);
    await paragraphDialog(page).getByRole('button', { name: 'OK' }).click();
    await expect(paragraphDialog(page)).toHaveCount(0);
    await settle(page);
}
