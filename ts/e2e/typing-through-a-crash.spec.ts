import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ENGINE_START, ribbonTool, settle } from './helpers/editor';
import { cancelNextQuestion, crash, holdNextEngine } from './helpers/event-log';

/* Issue #98 - nobody stops typing because the engine crashed.
 *
 * The next engine needs a second or more. What was typed in that time went to a
 * button of the crash dialog: 30 to 37 letters of somebody typing twelve a second
 * on a busy machine, and nobody said so. Now the keys wait for the next engine.
 *
 * Real keys. The recovery is held back until all of them are pressed. */

/* Two starts of the engine in each. */
test.describe.configure({ timeout: 120_000 });

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

/** Types `One `, and the engine dies in the key that follows it. The next one
 *  comes when the answer is called. */
async function typeAndCrash(page: Page): Promise<() => Promise<void>> {
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('One ');
    await settle(page);
    const engineComes = await holdNextEngine(page);
    await page.evaluate(() => (window as any).__engineClient.armTrap(1, { inside: true }));
    await page.keyboard.press('x');
    await expect(page.locator('.boot-overlay')).toHaveText(
        'Restoring your document… You can go on typing.',
    );
    return engineComes;
}

test('what is typed while the engine starts again goes where it belongs', async ({ page }) => {
    await boot(page);
    const engineComes = await typeAndCrash(page);
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('two, three');
    await page.keyboard.press('Enter');
    await page.keyboard.type('fourr');
    await page.keyboard.press('Backspace');
    /* A key that needs the pages, which are not there yet. */
    await page.keyboard.press('Home');
    await page.keyboard.type('and ');
    await page.keyboard.press('End');
    await expect(page.locator('.nge-trap')).toHaveCount(0);

    await engineComes();
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('One two, three\nand four!');
    await expect(page.locator('.nge-recovery-banner')).toContainText('Your last change was lost');
});

test('a page that is loaded anew meanwhile takes it along (#1273)', async ({ page }) => {
    await boot(page);
    await typeAndCrash(page);
    await page.keyboard.type('two, threee');
    await page.keyboard.press('Backspace');
    page.once('dialog', (question) => void question.accept());
    await page.reload();
    const offer = page.locator('[data-kind="previous-session"]');
    await expect(offer).toBeVisible({ timeout: ENGINE_START });
    await offer.getByRole('button', { name: 'Recover' }).click();
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: ENGINE_START,
    });
    expect(await documentText(page)).toBe('One two, three');
    await expect(page.locator('.nge-recovery-banner')).toContainText('Your last change was lost');
});

test('when it takes long the crash dialog comes, and what was typed until then stays', async ({
    page,
}) => {
    await page.clock.install();
    await boot(page);
    const engineComes = await typeAndCrash(page);
    await page.keyboard.type('two');
    await page.clock.fastForward(10_000);
    await expect(page.getByRole('button', { name: 'Reload engine' })).toBeFocused();
    /* No log has what waits, so the browser asks. */
    const question = cancelNextQuestion(page);
    await page.getByRole('button', { name: /Reload page/ }).click();
    expect(await question).toBe('beforeunload');

    await engineComes();
    await expect(page.locator('.nge-trap')).toHaveCount(0);
    await expect(input(page), 'the dialog hands the keyboard back').toBeFocused();
    await page.keyboard.type(' three');
    expect(await documentText(page)).toBe('One two three');
});

/** "The price is 100", with the comment "Check" on it. */
async function commented(page: Page): Promise<void> {
    await boot(page);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('The price is 100');
    await page.keyboard.press('ControlOrMeta+a');
    await (await ribbonTool(page, 'Review', 'New comment')).click();
    await page.getByPlaceholder('Comment text…').fill('Check');
    await page.getByRole('button', { name: 'Comment', exact: true }).click();
}

/* The box of the answer goes with the engine, and the text the comment is about is
 * selected: the rest of the answer was typed over it. More of it:
 * answer-through-a-crash.spec.ts. */
test('an answer to a comment does not go on in the document', async ({ page }) => {
    await commented(page);
    await page.getByRole('button', { name: 'Reply to comment' }).click();
    await page.getByPlaceholder('Reply…').pressSequentially('Are you ');
    await crash(page);
    await page.keyboard.type('sure?');
    await expect(page.getByPlaceholder('Reply…')).toHaveValue('Are you sure?');
    expect(await documentText(page)).toBe('The price is 100');
});

/* Issue #1420 - the words of a correction were the column's, which goes with the
 * engine. */
test('a half-written correction of a comment is there again after a crash', async ({ page }) => {
    await commented(page);
    await page.getByRole('button', { name: 'Edit comment' }).click();
    const box = page.getByRole('textbox', { name: 'Edit comment' });
    await expect(box).toHaveValue('Check');
    await box.pressSequentially(' the sum');
    await crash(page);
    await expect(box).toHaveValue('Check the sum');
    expect(await documentText(page)).toBe('The price is 100');
});
