/* Issue #1164 — what somebody typed into the link dialog or the find box is
 * not lost by a press beside it, a refusal, or a click into the document. The
 * comment boxes have `comment-writing.spec.ts`. Real keys and clicks;
 * `__dispatch` only places the caret of a fixture. */
import { test, expect, type Locator, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, settle } from './helpers/editor';
import { write } from './helpers/comments';
import { block, caretRectAt, openDocx } from './helpers/tables';

const dialog = (page: Page): Locator => page.locator('.nge-dialog');
const box = (page: Page, name: string): Locator => page.getByRole('textbox', { name });

/** A press on the grey beside the open dialog. */
const pressBeside = (page: Page): Promise<void> => page.mouse.click(20, 400);

test('a press beside the link dialog closes it only while nothing is typed in it', async ({
    page,
}) => {
    await boot(page);
    await write(page, 'alpha beta gamma');
    await page.keyboard.press('ControlOrMeta+k');
    await expect(dialog(page)).toBeVisible();
    await pressBeside(page);
    await expect(dialog(page)).toHaveCount(0);

    await page.keyboard.press('ControlOrMeta+k');
    await page.keyboard.type('example.com/a-long-');
    await pressBeside(page);
    await page.keyboard.type('address');
    await expect(box(page, 'Address')).toHaveValue('example.com/a-long-address');

    await page.keyboard.press('Escape');
    await expect(dialog(page)).toHaveCount(0);
    expect(await documentText(page)).toBe('alpha beta gamma');
});

test('a link the document refuses stays in its dialog, with the reason', async ({ page }) => {
    /* "Read: Cannot be edited.", whose control begins behind the colon. */
    const LOCKED = 9;
    await boot(page);
    await openDocx(
        page,
        'controls.docx',
        readFileSync(
            fileURLToPath(
                new URL(
                    '../../crates/format-docx/tests/fixtures/content_controls.docx',
                    import.meta.url,
                ),
            ),
        ),
    );
    await caretRectAt(page, block(LOCKED), 0);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (let i = 0; i < 10; i += 1) await page.keyboard.press('Shift+ArrowRight');
    await settle(page);
    await page.keyboard.press('ControlOrMeta+k');
    await page.keyboard.type('example.com/a');
    await page.keyboard.press('Enter');
    await expect(dialog(page).getByRole('alert')).toContainText('content of this control is locked');
    await expect(box(page, 'Address')).toHaveValue('example.com/a');
});

test('the find box and its replacement outlive a click into the document and a closed pane', async ({
    page,
}) => {
    await boot(page);
    await write(page, 'alpha beta gamma');
    await page.keyboard.press('ControlOrMeta+h');
    await box(page, 'Search in document').fill('beta');
    await box(page, 'Replace with').fill('delta');
    await page.locator('.editor-page canvas').first().click({ position: { x: 400, y: 100 } });
    await settle(page);
    await expect(box(page, 'Search in document')).toHaveValue('beta');
    await expect(box(page, 'Replace with')).toHaveValue('delta');

    await page.getByRole('button', { name: 'Close navigation' }).click();
    await page.keyboard.press('ControlOrMeta+h');
    await expect(box(page, 'Search in document')).toHaveValue('beta');
    await expect(box(page, 'Replace with')).toHaveValue('delta');
});
