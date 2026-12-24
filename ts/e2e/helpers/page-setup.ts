/* Helpers for the Page Setup dialog, opened from the Layout tab. */
import { expect, type Locator, type Page } from '@playwright/test';
import { ribbonTool, settle } from './editor';

export const pageSetupDialog = (page: Page): Locator =>
    page.getByRole('dialog', { name: 'Page Setup' });

export async function openPageSetup(page: Page): Promise<Locator> {
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await expect(pageSetupDialog(page)).toBeVisible();
    return pageSetupDialog(page);
}

export async function applyPageSetup(page: Page): Promise<void> {
    await pageSetupDialog(page).getByRole('button', { name: 'Apply' }).click();
    await expect(pageSetupDialog(page)).toHaveCount(0);
    await settle(page);
}

/** What "Apply to" offers; an entry that cannot be chosen in brackets. */
export const applyToEntries = (d: Locator): Promise<string[]> =>
    d
        .getByLabel('Apply to')
        .locator('option')
        .evaluateAll((els) =>
            els.map((el) =>
                (el as HTMLOptionElement).disabled ? `[${el.textContent}]` : el.textContent!,
            ),
        );
