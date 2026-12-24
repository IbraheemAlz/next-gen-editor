/* Issue #1322 — screen reader support: what the caret meets is said. The words
 * are the engine's, every case of them is in `caret_reading_tests.rs`; here the
 * keys go through the page and the live region is read. */
import { expect, test, type Page } from '@playwright/test';
import { para, run } from './helpers/combo';
import { answered, boot, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { crash } from './helpers/event-log';
import { openDocx, p, tbl } from './helpers/tables';

const region = (page: Page) => page.locator('[data-nge-caret-reading]');

/** What a key makes the region say; a message is new elements, so the same
 *  words twice are heard twice. */
async function says(page: Page, key: string): Promise<string> {
    await region(page).evaluate((el) => {
        for (const old of el.querySelectorAll('span')) old.dataset['old'] = '';
    });
    await page.keyboard.press(key);
    await answered(page);
    return region(page).evaluate((el) =>
        el.querySelector('[data-old]') ? '' : (el.textContent ?? ''),
    );
}

/** The commands the page sends, by name, but for the clock's. */
async function watchCommands(page: Page): Promise<() => Promise<string[]>> {
    await page.addInitScript(() => {
        const sent: string[] = [];
        Object.assign(window, { __sent: sent });
        const post = Worker.prototype.postMessage;
        Worker.prototype.postMessage = function (this: Worker, ...args: unknown[]) {
            const { cmd } = args[0] as { cmd?: { type: string } };
            if (cmd && cmd.type !== 'REQUEST_STATS') sent.push(cmd.type);
            return (post as (...all: unknown[]) => void).apply(this, args);
        } as typeof post;
    });
    return () =>
        page.evaluate(() => (window as unknown as { __sent: string[] }).__sent.splice(0));
}

const BODY =
    p('Hello مرحبا') +
    p('Plan', '<w:pStyle w:val="Heading2"/>') +
    tbl([4000, 4000], [
        [p('Name'), p('Price')],
        [p('Tea'), p('3')],
    ]) +
    p('End');

test('the switch: off costs nothing, on is remembered and survives a crash', async ({ page }) => {
    const sent = await watchCommands(page);
    await boot(page);
    await page.keyboard.type('ab');
    await answered(page);
    expect(await sent()).not.toContain('SET_CARET_READING');
    expect(await says(page, 'ArrowLeft')).toBe('');
    /* The arrow and what `answered` asks. */
    expect(await sent()).toEqual(['MOVE_CARET', 'GET_SELECTION_AS_CLIPBOARD']);

    await page.keyboard.press('Control+Alt+KeyZ');
    await expect(page.getByRole('status').filter({ hasText: 'Screen reader' })).toHaveText(
        'Screen reader support is on',
    );
    expect(await says(page, 'ArrowLeft')).toBe('a');
    expect(await says(page, 'ArrowRight')).toBe('b');
    await sent();
    expect(await says(page, 'ArrowLeft')).toBe('a');
    expect(await sent()).toEqual(['MOVE_CARET', 'GET_SELECTION_AS_CLIPBOARD']);
    await expect(region(page)).toHaveAttribute('aria-live', 'assertive');
    await expect(region(page)).toHaveAttribute('aria-atomic', 'true');

    await crash(page);
    await settle(page);
    expect(await says(page, 'ArrowRight')).toBe('b');

    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true);
    await page.getByRole('button', { name: 'Settings' }).click();
    const item = page.getByRole('menuitemcheckbox', { name: 'Screen reader support' });
    await expect(item).toHaveAttribute('aria-checked', 'true');
    await expect(item).toHaveAccessibleDescription(/^Says the letter, word or line/);
    await item.click();
    await expect(item).toHaveAttribute('aria-checked', 'false');
    await page.keyboard.press('Escape');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('xy');
    expect(await says(page, 'ArrowLeft')).toBe('');
});

test('letters, words, lines, a selection, a heading and a table are said', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.screen-reader', 'on'));
    await boot(page);
    await openDocx(page, 'read.docx', storedDocx(documentXml(BODY)));
    await expect(page.locator('.a11y-mirror')).toContainText('Price');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');

    expect(await says(page, 'ArrowRight')).toBe('e');
    expect(await says(page, 'Control+ArrowRight')).toBe('مرحبا');
    await expect(region(page).locator('span')).toHaveAttribute('lang', 'ar');
    expect(await says(page, 'Home')).toBe('start of line, Hello مرحبا');
    /* Two voices for two languages. */
    expect(
        await region(page)
            .locator('span')
            .evaluateAll((all) => all.map((el) => [el.getAttribute('lang'), el.textContent])),
    ).toEqual([
        [null, 'start of line'],
        ['en', 'Hello '],
        ['ar', 'مرحبا'],
    ]);
    expect(await says(page, 'Shift+ArrowRight')).toBe('capital H, selected');
    expect(await says(page, 'Shift+ArrowLeft')).toBe('unselected, capital H');
    expect(await says(page, 'ArrowDown')).toBe('heading 2, Plan');
    expect(await says(page, 'ArrowDown')).toBe(
        'table with 2 rows and 2 columns, row 1, column 1, Name',
    );
    expect(await says(page, 'Tab')).toBe('row 1, column 2, Price, selected');
    expect(await says(page, 'ArrowDown')).toBe('row 2, column 2, unselected, 3');
    expect(await says(page, 'ArrowDown')).toBe('out of the table, End');
    expect(await says(page, 'ArrowDown')).toBe('end of the document, End');
    /* Held down: the last message stands alone. */
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowUp');
    await answered(page);
    await expect(region(page)).toHaveText('Hello مرحبا');
});

/* Issue #1362 */
test('a line in two languages is said in two voices, without a pause', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.screen-reader', 'on'));
    await boot(page);
    const said = (text: string, tag: string): string => run(text, `<w:lang w:val="${tag}"/>`);
    const body =
        para('First') + para(said('Il dit ', 'fr-FR') + said('hello', 'en-GB') + said(' à Paris', 'fr-FR'));
    await openDocx(page, 'french.docx', storedDocx(documentXml(body)));
    await expect(page.locator('.a11y-mirror')).toContainText('Paris');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    expect(await says(page, 'ArrowDown')).toBe('Il dit hello à Paris');
    const voices = () =>
        region(page)
            .locator('span')
            .evaluateAll((all) => all.map((el) => [el.getAttribute('lang'), el.textContent]));
    expect(await voices()).toEqual([
        ['fr', 'Il dit '],
        ['en', 'hello'],
        ['fr', ' à Paris'],
    ]);
    expect(await says(page, 'Control+ArrowRight')).toBe('dit');
    expect(await voices()).toEqual([['fr', 'dit']]);
});

test('an Arabic interface says it in Arabic, the text stays as it is', async ({ page }) => {
    await page.addInitScript(() => {
        localStorage.setItem('nge.screen-reader', 'on');
        localStorage.setItem('nge.language', 'ar');
    });
    await boot(page);
    await openDocx(page, 'read.docx', storedDocx(documentXml(BODY)));
    await expect(page.locator('.a11y-mirror')).toContainText('Price');
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    expect(await says(page, 'ArrowDown')).toBe('عنوان 2، Plan');
    expect(await says(page, 'ArrowDown')).toBe('جدول من صفين وعمودين، الصف 1، العمود 1، Name');
    expect(await says(page, 'ArrowRight')).toBe('a');
    expect(await says(page, 'Shift+ArrowRight')).toBe('a، محدد');
});
