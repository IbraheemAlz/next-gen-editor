import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool } from './helpers/editor';
import { pickTableSize } from './helpers/tables';

/* Issue #1487 — the total of the words leaves out headers, footers and text
 * boxes. While text of one of them is selected the status bar says how many
 * words that is and not out of how many ("31 of 4 words"); in the body, in a
 * cell and in a note it says both. */

const words = (page: Page): Locator => page.locator('.nge-statusbar__stat').last();

/** Two words in the body, and from now on everything the bar says. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+A');
    await page.keyboard.type('one two');
    await expect(words(page)).toHaveText(/^(2 words|كلمتان)$/);
    await words(page).evaluate((bar) => {
        const said: string[] = ((window as any).__said = []);
        const hear = (): unknown => said.push(bar.textContent ?? '');
        new MutationObserver(hear).observe(bar, {
            childList: true,
            characterData: true,
            subtree: true,
        });
    });
}

/** Everything it said of a selection; no part of it is larger than its whole. */
async function heard(page: Page): Promise<string[]> {
    const said: string[] = await page.evaluate(() => (window as any).__said.splice(0));
    for (const text of said) {
        const [, part, whole] = /^(\d+) of (\d+)/.exec(text) ?? [];
        expect(Number(part ?? 0), text).toBeLessThanOrEqual(Number(whole ?? 0));
    }
    return said.filter((text) => /selected| of /.test(text));
}

/** Type `text` at the caret and select it, then its last word. */
async function select(page: Page, text: string, says: [all: string, one: string]): Promise<void> {
    await page.keyboard.type(text);
    await page.keyboard.press('Shift+Home');
    await expect(words(page)).toHaveText(says[0]);
    await page.keyboard.press('End');
    await expect(words(page)).not.toHaveText(/selected| of /);
    await page.keyboard.press('Control+Shift+ArrowLeft');
    await expect(words(page)).toHaveText(says[1]);
    await page.keyboard.press('End');
}

test('of a text box, a header and a footer it says only how many are selected', async ({ page }) => {
    await start(page);
    await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
    await expect(page.getByRole('button', { name: 'Close text box editing' })).toBeVisible();
    await select(page, 'a b c d', ['4 words selected', '1 word selected']);
    await expect(words(page)).toHaveText('2 words');
    await page.getByRole('button', { name: 'Close text box editing' }).click();

    for (const band of ['Edit header', 'Edit footer']) {
        await (await ribbonTool(page, 'Insert', band)).click();
        await select(page, 'a letter from the school', ['5 words selected', '1 word selected']);
        await (await ribbonTool(page, 'Header & Footer', 'Close header/footer editing')).click();
    }
    expect((await heard(page)).filter((text) => text.includes(' of '))).toEqual([]);

    /* Back in the body: out of how many. */
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Shift+End');
    await expect(words(page)).toHaveText('2 of 2 words');
    await heard(page);
});

test('of a cell and a footnote it says out of how many', async ({ page }) => {
    await start(page);
    await (await ribbonTool(page, 'References', 'Insert footnote')).click();
    await expect(page.getByRole('button', { name: 'Close footnote editing' })).toBeVisible();
    await select(page, 'three more words', ['3 of 5 words', '1 of 5 words']);
    await page.getByRole('button', { name: 'Close footnote editing' }).click();

    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await pickTableSize(page, 2, 2);
    await select(page, 'in a cell', ['3 of 8 words', '1 of 8 words']);
    await heard(page);
});

test('in the Arabic interface', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await start(page);
    await page.getByRole('tab', { name: 'إدراج', exact: true }).click();
    await page.getByRole('button', { name: 'إدراج مربع نص', exact: true }).click();
    await page.keyboard.type('a b c d');
    await page.keyboard.press('Shift+Home');
    await expect(words(page)).toHaveText('4 كلمات محددة');
});
