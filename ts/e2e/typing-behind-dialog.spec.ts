import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import {
    documentState,
    expectBackInText,
    input,
    modal,
    okOf,
    watchDocument,
} from './helpers/dialogs';
import { readZipEntry } from './helpers/docx';
import { engineIsBusy } from './helpers/event-log';
import { saveFile } from './helpers/files';
import { alignments } from './helpers/paragraph';

/* Whoever writes fast presses OK and writes on. In a long document the engine
 * takes a moment for what the dialog said, and the dialog stands until then:
 * the letters are for the text behind it. */

/** The document `a line` with the caret behind it. */
async function open(page: Page): Promise<void> {
    await boot(page);
    await page.evaluate(async () => {
        await (window as any).__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: new TextEncoder().encode('a line'),
            format: 'plain_text',
            name: 'keys.txt',
        });
    });
    await watchDocument(page);
    await input(page).focus();
    await page.keyboard.press('End');
    await settle(page);
}

test('what is typed behind the OK of Font has the font chosen there', async ({ page }) => {
    await open(page);
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    const size = modal(page).locator('[data-nge-font-slot="Latin"][data-nge-field="size"]');
    await size.fill('20');
    await engineIsBusy(page, 1500);
    await size.press('Enter');
    await page.keyboard.type(' and more');
    await expectBackInText(page);
    await settle(page);
    expect(await documentText(page)).toBe('a line and more');
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    expect(xml).toMatch(/<w:sz w:val="40"\/>.*<w:t[^>]*> and more<\/w:t>/s);
});

test('letters, Backspace and Enter behind other dialogs reach the text too', async ({ page }) => {
    test.setTimeout(90_000);
    await open(page);

    await (await alignments(page)).selectOption('Center');
    await engineIsBusy(page, 1500);
    await okOf(page).click();
    await page.keyboard.type('sx');
    await page.keyboard.press('Backspace');
    await expectBackInText(page);
    await settle(page);
    expect(await documentText(page)).toBe('a lines');
    /* That selected all of it. */
    await page.keyboard.press('Control+End');

    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    await modal(page).getByLabel('Left').fill('2');
    await engineIsBusy(page, 1500);
    await modal(page).getByRole('button', { name: 'Apply' }).click();
    await page.keyboard.press('Enter');
    await page.keyboard.type('سطر');
    await expectBackInText(page);
    await settle(page);
    expect(await documentText(page)).toBe('a lines\nسطر');
});

test('a dialog that has to stay has the keys again, and the text is as it was', async ({ page }) => {
    await open(page);
    await page.keyboard.press('Control+a');
    await settle(page);
    const before = await documentState(page);
    /* No entry of this dialog is refused by the engine alone: it says so here. */
    await page.evaluate(() => {
        const client = (window as any).__engineClient;
        const dispatch = client.dispatch.bind(client);
        const no = { type: 'ERROR', kind: 'InvalidArgument', message: 'no' };
        client.dispatch = (cmd: { type: string }) =>
            cmd.type === 'SET_PAGE_SETUP'
                ? new Promise((answer) => setTimeout(answer, 1000, no))
                : dispatch(cmd);
    });
    await (await ribbonTool(page, 'Layout', 'Page setup')).click();
    const left = modal(page).getByLabel('Left');
    await left.fill('2');
    await left.press('Enter');
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('lost');
    await page.keyboard.press('Tab');
    await expect(modal(page).getByRole('alert')).not.toBeEmpty();
    await expect(left).toBeFocused();
    await expect(left).toHaveValue('2');
    await settle(page);
    expect(await documentText(page)).toBe('a line');
    expect(await documentState(page)).toEqual(before);

    /* Escape in the meantime closes the dialog, and only the dialog. */
    await left.press('Enter');
    await page.keyboard.press('Escape');
    await expectBackInText(page);
    expect(await documentState(page)).toEqual(before);
});
