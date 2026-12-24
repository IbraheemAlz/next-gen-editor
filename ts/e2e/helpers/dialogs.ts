import { expect, type Locator, type Page } from '@playwright/test';
import { settle } from './editor';

/* What a dialog of the ribbon owes the person who opened it: the keys, and the
 * document as it was until something is changed. */

export const input = (page: Page): Locator => page.locator('textarea[data-nge-hidden-input]');
export const modal = (page: Page): Locator => page.locator('[role="dialog"][aria-modal="true"]');
/** Apply, OK or Insert. */
export const okOf = (page: Page): Locator => modal(page).locator('.nge-btn--primary');

export interface DocumentState {
    /** Moves with every change of the text. */
    revision: number;
    undoSteps: number;
    unsaved: boolean;
    selection: string;
}

/** Follows what the engine says about the document from here on, the caret at
 *  its start. After the boot. */
export async function watchDocument(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__told = e;
        });
    });
    await input(page).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
}

export async function documentState(page: Page): Promise<DocumentState> {
    await settle(page);
    return page.evaluate(async () => {
        const w = window as any;
        const told = w.__told;
        return {
            revision: told.document_revision ?? 0,
            undoSteps: told.undo_depth,
            unsaved: w.__engineClient.hasUnsavedChanges,
            selection: JSON.stringify([told.range, told.selection_kind]),
        };
    });
}

/** The dialog went, and the keys and the selection are the document's again. */
export async function expectBackInText(page: Page): Promise<void> {
    await expect(modal(page)).toHaveCount(0);
    await expect(input(page)).toBeFocused();
}
