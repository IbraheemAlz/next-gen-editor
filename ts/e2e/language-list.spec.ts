/* Issue #1154 - the language list of the status bar: it says what the text at
 * the caret is in, and what one chooses is in the file. */
import { expect, test, type Page } from '@playwright/test';
import { keys, openBody, para, run } from './helpers/combo';
import { boot, settle } from './helpers/editor';
import { decideAll, partXml, saveThroughFileMenu, setTracking } from './helpers/review';

const INPUT = 'textarea[data-nge-hidden-input]';
const ARABIC = 'مرحبا';
const list = (page: Page) => page.getByRole('combobox', { name: 'Language' });

/** What the list shows, in words. */
const shown = (page: Page) =>
    list(page).evaluate((el: HTMLSelectElement) => el.selectedOptions[0]?.label ?? '');

const written = async (page: Page): Promise<string[]> =>
    (await partXml(await saveThroughFileMenu(page), 'word/document.xml')).match(/<w:lang [^>]*>/g) ??
    [];

const LINES = [
    para(run('Bonjour ', '<w:lang w:val="fr-FR"/>') + run(ARABIC, '<w:rtl/><w:lang w:bidi="ar-EG"/>')),
    para(run('Bom dia', '<w:lang w:val="pt-BR"/>')),
    para('one two three'),
].join('');

test('the list says the language of the text at the caret', async ({ page }) => {
    await boot(page);
    await openBody(page, LINES);
    await keys('Control+Home', 'ArrowRight')(page);
    await expect.poll(() => shown(page)).toBe('French');
    await page.keyboard.press('End');
    await expect.poll(() => shown(page)).toBe('Arabic (Egypt)');
    /* One that the list does not offer. */
    await page.keyboard.press('ArrowDown');
    await expect.poll(() => shown(page)).toBe('Brazilian Portuguese');
    await page.keyboard.press('ArrowDown');
    await expect.poll(() => shown(page)).toBe('English (US)');
    /* Two languages selected: blank. */
    await page.keyboard.press('Control+a');
    await expect.poll(() => shown(page)).toBe('');
    /* Nothing was changed by looking. */
    await expect(page.getByRole('button', { name: /^Undo/ }).first()).toBeDisabled();
});

test('a word is given a language: in the file, in one step, recorded in review mode', async ({ page }) => {
    await boot(page);
    await openBody(page, para('one two three'));
    await keys('Control+Home', 'Control+ArrowRight', 'Control+Shift+ArrowRight')(page);
    await list(page).selectOption('de-DE');
    await expect(page.locator(INPUT)).toBeFocused();
    await expect.poll(() => shown(page)).toBe('German');
    expect(await written(page)).toEqual(['<w:lang w:val="de-DE"/>']);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+z');
    await expect.poll(() => shown(page)).toBe('English (US)');
    expect(await written(page)).toEqual([]);

    await setTracking(page, true);
    await list(page).selectOption('ar-SA');
    await expect.poll(() => shown(page)).toBe('Arabic (Saudi Arabia)');
    await decideAll(page, 'Reject');
    await settle(page);
    expect(await written(page)).toEqual([]);
});
