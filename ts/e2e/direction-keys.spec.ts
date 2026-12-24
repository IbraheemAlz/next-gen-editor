import { expect, test, type Page } from '@playwright/test';
import { blank, keys, oneStep, open, spoken, type } from './helpers/arabic';
import { documentXml, protectionSettingsXml, storedDocx } from './helpers/docx';
import { ribbonTool, settle } from './helpers/editor';
import { toast } from './helpers/messages';

/* Issue #1267: Ctrl and a Shift key, pressed and let go, turn the paragraph. */

/* What the two buttons say, wherever this width has them. */
async function titles(page: Page): Promise<(string | null)[]> {
    const says = async (name: string) => (await ribbonTool(page, 'Home', name)).getAttribute('title');
    const both = [await says('Right to left'), await says('Left to right')];
    await page.keyboard.press('Escape');
    return both;
}

async function chord(page: Page, shift: 'ShiftLeft' | 'ShiftRight', between?: string): Promise<void> {
    await page.keyboard.down('ControlLeft');
    await page.keyboard.down(shift);
    if (between) await page.keyboard.press(between);
    await page.keyboard.up(shift);
    await page.keyboard.up('ControlLeft');
    await settle(page);
}

test('Ctrl and the right Shift key: right to left, the left one: left to right, one step each', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'مرحبا\nWord 25');
    expect(await spoken(page)).toEqual(['rtl: مرحبا', 'rtl: Word 25']);
    await oneStep(page, () => chord(page, 'ShiftLeft'));
    expect(await spoken(page)).toEqual(['rtl: مرحبا', 'ltr: Word 25']);
    await oneStep(page, () => chord(page, 'ShiftRight'));
    expect(await spoken(page)).toEqual(['rtl: مرحبا', 'rtl: Word 25']);
    expect(await titles(page)).toEqual([
        'Right to left (Ctrl+Right Shift)',
        'Left to right (Ctrl+Left Shift)',
    ]);
    await keys(page, 'F1');
    const row = page.getByRole('dialog').getByRole('row').filter({ hasText: 'Right to left' });
    await expect(row.locator('kbd')).toHaveText('Ctrl+Right Shift');
    await page.keyboard.press('Escape');

    /* Another key in between takes the two for itself. */
    await chord(page, 'ShiftLeft', 'ArrowRight');
    expect(await spoken(page)).toEqual(['rtl: مرحبا', 'rtl: Word 25']);
    await type(page, 'x');
    expect(await spoken(page), 'the word was selected').toEqual(['rtl: مرحبا', 'rtl: Word x']);

    /* Every paragraph that is selected. */
    await keys(page, 'Control+a');
    await oneStep(page, () => chord(page, 'ShiftLeft'));
    expect(await spoken(page)).toEqual(['ltr: مرحبا', 'ltr: Word x']);
});

test('nothing for somebody who does not write from right to left, and no step for what is so already', async ({
    page,
}) => {
    await blank(page);
    await type(page, 'plain English');
    const undo = page.getByRole('button', { name: /^Undo/ }).first();
    await keys(page, 'Control+z');
    await expect(undo).toBeDisabled();
    await chord(page, 'ShiftRight');
    await chord(page, 'ShiftLeft');
    await expect(undo).toBeDisabled();
    expect((await spoken(page))[0]).toMatch(/^ltr/);
    expect(await titles(page)).toEqual(['Right to left', 'Left to right']);
});

test('a protected document is not turned, and says why', async ({ page }) => {
    await blank(page);
    const text = '<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr><w:rtl/></w:rPr><w:t>مرحبا</w:t></w:r></w:p>';
    await open(page, storedDocx(documentXml(text), undefined, protectionSettingsXml('readOnly')));
    await expect.poll(() => spoken(page)).toEqual(['rtl: مرحبا']);
    await keys(page, 'End');
    await chord(page, 'ShiftLeft');
    await expect(toast(page)).toContainText('This document is protected (read-only)');
    expect(await spoken(page)).toEqual(['rtl: مرحبا']);
});
