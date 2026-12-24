import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issue #673 — edits that are no key this shell knows. The browser turns
 * Cmd+Backspace, its Edit menu, a spelling correction into `beforeinput`
 * events, and the hidden input cancelled them all and carried out six. */

const banner = (page: Page) => page.locator('.ui-error-banner[role="alert"]');

/** The browser's own editing command, as its key on a Mac sends it. */
async function editingCommand(page: Page, command: string): Promise<void> {
    const cdp = await page.context().newCDPSession(page);
    const key = { key: 'Backspace', code: 'Backspace', windowsVirtualKeyCode: 8, modifiers: 4 };
    await cdp.send('Input.dispatchKeyEvent', { type: 'rawKeyDown', commands: [command], ...key });
    await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', ...key });
    await cdp.detach();
    await settle(page);
}

/** A `beforeinput` no command of Chrome sends to an empty text box. */
async function ask(page: Page, inputType: string, data: string | null = null): Promise<void> {
    await page.evaluate(
        ([inputType, data]) => {
            const event = { inputType: inputType!, data: data ?? null };
            const input = document.querySelector('textarea[data-nge-hidden-input]')!;
            const init = { bubbles: true, cancelable: true };
            input.dispatchEvent(new InputEvent('beforeinput', { ...event, ...init }));
        },
        [inputType, data],
    );
    await settle(page);
}

async function start(page: Page, text: string): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    for (const [i, line] of text.split('\n').entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(line);
    }
    await settle(page);
}

const left = async (page: Page, times: number): Promise<void> => {
    for (let i = 0; i < times; i++) await page.keyboard.press('ArrowLeft');
    await settle(page);
};

test('Cmd+Backspace deletes to the start of the line, then the break in front of it', async ({
    page,
}) => {
    await start(page, 'first\nsecond words');
    await left(page, 5);
    await editingCommand(page, 'DeleteToBeginningOfLine');
    expect(await documentText(page)).toBe('first\nwords');

    /* One undo step. */
    await page.keyboard.press('Control+z');
    expect(await documentText(page)).toBe('first\nsecond words');
    await page.keyboard.press('Control+y');
    expect(await documentText(page)).toBe('first\nwords');

    await page.keyboard.press('Control+End');
    await page.keyboard.press('Home');
    await editingCommand(page, 'DeleteToBeginningOfLine');
    expect(await documentText(page)).toBe('firstwords');
});

test('… only that line of a longer paragraph, and only a selection that is there', async ({
    page,
}) => {
    const words = Array.from({ length: 40 }, (_, i) => `word${i}`).join(' ');
    await start(page, words);
    await editingCommand(page, 'DeleteToBeginningOfLine');
    const kept = await documentText(page);
    expect(kept.length).toBeGreaterThan(60);
    expect(words.startsWith(kept)).toBe(true);
    expect(kept.length).toBeLessThan(words.length);

    await page.keyboard.press('Control+End');
    await page.keyboard.press('Shift+ArrowLeft');
    await page.keyboard.press('Shift+ArrowLeft');
    await settle(page);
    await editingCommand(page, 'DeleteToBeginningOfLine');
    expect(await documentText(page)).toBe(kept.slice(0, -2));
});

test('to the end of the line, then the break behind it', async ({ page }) => {
    await start(page, 'first words\nsecond');
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowRight');
    await settle(page);
    await editingCommand(page, 'DeleteToEndOfParagraph');
    expect(await documentText(page)).toBe('first\nsecond');
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('End');
    await editingCommand(page, 'DeleteToEndOfParagraph');
    expect(await documentText(page)).toBe('firstsecond');
});

test('Undo and Redo of the browser’s own menu are the document’s', async ({ page }) => {
    await start(page, 'one');
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    await settle(page);
    await ask(page, 'historyUndo');
    expect(await documentText(page)).toBe('one\n');
    await ask(page, 'historyRedo');
    expect(await documentText(page)).toBe('one\ntwo');
});

test('a correction replaces the selected word; without one it says what to do', async ({ page }) => {
    await start(page, 'see teh');
    await ask(page, 'insertReplacementText', 'the');
    await expect(banner(page)).toContainText('which word “the” is for');
    expect(await documentText(page)).toBe('see teh');

    await page.keyboard.press('Control+End');
    await page.keyboard.press('Control+Shift+ArrowLeft');
    await settle(page);
    await ask(page, 'insertReplacementText', 'the');
    expect(await documentText(page)).toBe('see the');
});
