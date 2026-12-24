import { expect, test, type Locator, type Page } from '@playwright/test';
import { blank, keys, oneStep, spoken, type } from './helpers/arabic';
import { openTab, settle } from './helpers/editor';

/* Issue #1267: Ctrl and a Shift key, pressed and let go, turn the paragraph. */

const button = (page: Page, name: string): Locator => page.getByRole('button', { name, exact: true });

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
    await openTab(page, 'Home');
    await expect(button(page, 'Right to left')).toHaveAttribute(
        'title',
        'Right to left (Ctrl+Right Shift)',
    );
    await expect(button(page, 'Left to right')).toHaveAttribute(
        'title',
        'Left to right (Ctrl+Left Shift)',
    );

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
    await openTab(page, 'Home');
    await expect(button(page, 'Right to left')).toHaveAttribute('title', 'Right to left');
});
