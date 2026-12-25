import { expect, test, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { savedXml } from './helpers/outline';
import { openThroughFileMenu, setTracking } from './helpers/review';

/* Find and Replace with Arabic words, by the keyboard alone and in review mode:
 * a word with marks, one drawn long, one behind the article, one in a line that
 * runs left to right, one in a cell. What the pane says about it reads in the
 * direction of the interface, and Ctrl+Z, the focus still in the pane, takes the
 * replacement back and not what was typed in its boxes. */

const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const rtl = (text: string): string => `<w:p><w:pPr><w:bidi/></w:pPr>${run(text)}</w:p>`;
const cell = (text: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="4500" w:type="dxa"/></w:tcPr>${rtl(text)}</w:tc>`;
const BODY = [
    rtl('هذا كِتَابٌ جديد والكتاب القديم'),
    rtl('كـــتاب ممدود'),
    `<w:p>${run('The word كتاب means book')}</w:p>`,
    `<w:tbl><w:tblPr><w:tblW w:w="9000" w:type="dxa"/></w:tblPr><w:tblGrid><w:gridCol w:w="4500"/>
     <w:gridCol w:w="4500"/></w:tblGrid><w:tr>${cell('كتاب في خلية')}${cell('شيء آخر')}</w:tr></w:tbl>`,
    `<w:p>${run('end')}</w:p>`,
].join('');

const count = (page: Page) => page.locator('.nge-navigation__count > p');
const replacement = (page: Page) => page.getByRole('textbox', { name: 'Replace with' });

test('Arabic words are replaced all at once in review mode, and Ctrl+Z takes it back', async ({
    page,
}) => {
    await boot(page);
    await openThroughFileMenu(page, storedDocx(documentXml(BODY)));
    await expect.poll(() => documentText(page)).toContain('means book');
    const before = await savedXml(page);
    await setTracking(page, true);

    await page.keyboard.press('ControlOrMeta+h');
    await page.keyboard.type('كتاب');
    await expect(count(page)).toHaveText('Result 1 of 5');
    await replacement(page).fill('قلم');
    await page.getByRole('button', { name: 'Replace All' }).click();
    const said = page.locator('.nge-navigation__done p');
    await expect(said).toHaveText("'كتاب' was replaced with 'قلم' in 5 places.");
    await expect(said).toHaveCSS('direction', 'ltr');
    const recorded = await savedXml(page);
    expect(recorded.match(/<w:del /g)).toHaveLength(5);
    expect(recorded.match(/<w:ins /g)).toHaveLength(5);

    /* The button is off now, and the focus still in the pane. */
    await page.keyboard.press('ControlOrMeta+z');
    await expect(count(page)).toHaveText(/ of 5$|^5 results$/);
    await expect(replacement(page)).toHaveValue('قلم');
    await settle(page);
    expect(await savedXml(page)).toBe(before);
    await page.keyboard.press('ControlOrMeta+y');
    await expect(count(page)).toHaveText('No results');
    expect((await savedXml(page)).match(/<w:del /g)).toHaveLength(5);
    await page.keyboard.press('ControlOrMeta+z');
    await expect(count(page)).toHaveText(/ of 5$|^5 results$/);

    /* What is typed in a box is that box's own again. */
    await replacement(page).focus();
    await page.keyboard.press('End');
    await page.keyboard.type('ان');
    await expect(replacement(page)).toHaveValue('قلمان');
    await page.keyboard.press('ControlOrMeta+z');
    await expect(replacement(page)).not.toHaveValue('قلمان');
    expect(await savedXml(page)).toBe(before);
});
