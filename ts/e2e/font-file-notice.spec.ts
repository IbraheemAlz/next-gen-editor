import { expect, test, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { crash, snapshotted } from './helpers/event-log';
import { openFile, pdfFonts } from './helpers/files';
import { caretBox } from './helpers/images';
import { ar, Walk } from './helpers/interface-walk';
import { collectionOf, documentOf, madeFont } from './helpers/made-font';

/* Issue #907 - Chinese, Japanese, Korean, Thai or Hindi text in a browser that
 * cannot be asked for the fonts of the computer (`playwright.config.ts` leaves
 * the API out): the bar that says there is no font takes a font file. */

const INPUT = 'textarea[data-nge-hidden-input]';
const fontList = (page: Page) => page.getByRole('combobox', { name: 'Font family' });
const bar = (page: Page) => page.locator('[data-kind="missing-font"]');
const answer = (page: Page) => page.locator('[data-kind="font-files"]');
const CHINESE = { 中: 'M', 文: 'W', 字: 'H' };

const line = (text: string, looks = '') =>
    `<w:p><w:r><w:rPr><w:rFonts w:ascii="SimSun" w:hAnsi="SimSun" w:eastAsia="SimSun"/>${looks}` +
    `<w:sz w:val="28"/></w:rPr><w:t>${text}</w:t></w:r></w:p>`;
const file = (name: string, buffer: Buffer) => ({ name, mimeType: 'font/ttf', buffer });

/** The button in the bar, and the file the user picks behind it. */
async function choose(
    page: Page,
    files: ReturnType<typeof file>[],
    press = () => bar(page).getByRole('button', { name: 'Choose a font file…' }).click(),
): Promise<void> {
    const [chooser] = await Promise.all([page.waitForEvent('filechooser'), press()]);
    await chooser.setFiles(files);
}

async function lineWidth(page: Page): Promise<number> {
    await settle(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Home');
    await settle(page);
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    await settle(page);
    return (await caretBox(page))!.x - from;
}

test('a font file chosen in the bar draws the text at once, in the PDF and the next time', async ({
    page,
    context,
}) => {
    await boot(page);
    await openFile(page, documentOf(line('中文字中文字')));
    await expect(bar(page)).toContainText('No font for the Chinese text');
    await expect(bar(page)).toContainText('“Noto Sans SC”');
    const boxes = await lineWidth(page);

    const han = file('han.ttf', madeFont({ family: 'Han House', letters: CHINESE }));
    await choose(page, [han]);
    await expect(bar(page)).toHaveCount(0);
    await expect(answer(page), 'nothing to say').toHaveCount(0);
    await expect(page.locator(INPUT), 'typing goes on').toBeFocused();
    const drawn = await lineWidth(page);
    /* M, W and H of 14 pt, 1.4 times as wide, twice. */
    expect(drawn).not.toBeCloseTo(boxes, 0);
    await page.keyboard.type('x');
    await settle(page);
    expect(await documentText(page)).toBe('中文字中文字x');
    await page.keyboard.press('ControlOrMeta+z');

    expect(await pdfFonts(page)).toContain('HanHouse');
    await expect(page.locator('[data-kind="export-notes"]')).toHaveCount(0);

    await snapshotted(page);
    await crash(page);
    expect(await lineWidth(page), 'after a crash').toBeCloseTo(drawn, 1);
    await expect(bar(page)).toHaveCount(0);

    const later = await context.newPage();
    await boot(later);
    await openFile(later, documentOf(line('中文字中文字')));
    expect(await lineWidth(later), 'the next time').toBeCloseTo(drawn, 1);
    await expect(bar(later)).toHaveCount(0);
});

test('a file that does not help is said, until one does', async ({ page }) => {
    await boot(page);
    await openFile(page, documentOf(line('中文字')));
    /* With the keyboard: the button keeps the focus for the next file. (Chrome
     * asks the test, not the desktop, only while somebody listens.) */
    page.on('filechooser', () => undefined);
    const button = bar(page).getByRole('button', { name: 'Choose a font file…' });
    await button.focus();
    const enter = () => page.keyboard.press('Enter');
    await choose(page, [file('yard.ttf', madeFont({ family: 'Yard' }))], enter);
    await expect(answer(page)).toContainText('The font “Yard” was added');
    await expect(answer(page)).toContainText('It does not have the letters');
    await expect(button).toBeFocused();

    await choose(page, [file('notes.ttf', Buffer.from('no font at all'))], enter);
    await expect(answer(page)).toContainText('No font was added');
    await expect(answer(page)).toContainText('“notes.ttf” is not a font file');
    await expect(button).toBeFocused();

    /* As Windows and Linux keep the Chinese ones: several fonts in one file. */
    const both = collectionOf([
        madeFont({ family: 'Han House', letters: CHINESE }),
        madeFont({ family: 'Han House UI', letters: CHINESE, wide: 1.1 }),
    ]);
    await choose(page, [file('han.ttc', both)], enter);
    await expect(bar(page)).toHaveCount(0);
    await expect(answer(page)).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    const own = fontList(page).locator('optgroup[label="Your fonts"] option');
    await expect(own).toHaveText(['Han House', 'Han House UI', 'Yard']);
});

test('one script after the other, and what somebody types', async ({ page }) => {
    await boot(page);
    const cells = ['日本かな', '한국어'].map((text) => `<w:tc>${line(text)}</w:tc>`).join('');
    await openFile(
        page,
        documentOf(line('ไทย') + `<w:tbl><w:tr>${cells}</w:tr></w:tbl>` + line('नमक')),
    );
    await expect(bar(page)).toContainText('Devanagari (Hindi)');
    for (const script of ['Japanese', 'Korean', 'Thai']) {
        await expect(bar(page)).toContainText(script);
    }
    const like = (text: string) => Object.fromEntries([...text].map((c) => [c, 'M']));
    const font = (family: string, text: string) =>
        file(`${family}.ttf`, madeFont({ family, letters: like(text) }));
    await choose(page, [font('Thai', 'ไทย'), font('Kana', '日本かな')]);
    await expect(answer(page)).toContainText('The fonts “Thai” and “Kana” were added');
    await expect(bar(page)).toContainText('No font for the Devanagari (Hindi) and Korean text');
    await choose(page, [font('Hangul', '한국어'), font('Hindi', 'नमक')]);
    await expect(bar(page)).toHaveCount(0);
    await expect(answer(page)).toHaveCount(0);

    /* The caret is in the Thai line. */
    await page.keyboard.insertText('中');
    await expect(bar(page)).toContainText('No font for the Chinese text');
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(bar(page)).toHaveCount(0);
});

test('the bar with a font file speaks Arabic too', async ({ page }) => {
    await page.setViewportSize({ width: 1280, height: 900 });
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await boot(page);
    const walk = new Walk(page);
    await openFile(page, documentOf(line('中文字')));
    await expect(bar(page)).toBeVisible();
    await walk.look('no font for the text');
    const press = () =>
        bar(page)
            .getByRole('button', { name: ar('Choose a font file…') })
            .click();
    await choose(page, [file('yard.ttf', madeFont({ family: 'Yard' }))], press);
    await expect(answer(page)).toBeVisible();
    await walk.look('a font without the letters');
    await choose(page, [file('notes.ttf', Buffer.from('no font'))], press);
    await expect(answer(page)).toContainText(ar('No font was added'));
    await walk.look('no font at all');
    expect(walk.found).toEqual([]);
});
