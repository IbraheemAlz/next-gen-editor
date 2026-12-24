import { test, expect, type Page } from '@playwright/test';
import { pageCard } from './helpers/bands';
import { boot, documentText, openTab, settle } from './helpers/editor';
import { savedMarkers } from './helpers/lists';
import { decide, partXml, reviewRows, saveThroughFileMenu, setTracking } from './helpers/review';

/* What a paragraph loses with Track Changes on (issue #867): a Backspace that
 * takes a bullet or an indent, a list that starts again at 1, and a paragraph
 * formatted inside a header. The review pane lists each as "Paragraph
 * formatted", the file keeps the record, and Reject gives the paragraph back.
 * Keys, the toolbar and the pane only. */

test.use({ viewport: { width: 1280, height: 1000 } });

/** Three typed paragraphs, all of them items of the list `button` makes. */
async function typeList(page: Page, button: 'Bulleted list' | 'Numbered list'): Promise<void> {
    await page.keyboard.press('Control+a');
    await page.keyboard.type('one');
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    await page.keyboard.press('Enter');
    await page.keyboard.type('three');
    await page.keyboard.press('Control+a');
    await openTab(page, 'Home');
    await page.getByRole('button', { name: button, exact: true }).click();
    await settle(page);
}

/** The caret in front of "two". */
async function toSecondItem(page: Page): Promise<void> {
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Home');
    await settle(page);
}

const markers = async (page: Page): Promise<(string | null)[]> =>
    (await savedMarkers(page)).map((line) => line.marker);

test('Backspace in front of a bullet is recorded; Reject brings the bullet back (#867)', async ({ page }) => {
    await boot(page);
    await typeList(page, 'Bulleted list');
    const before = await markers(page);
    expect(before.every((marker) => marker !== null)).toBe(true);
    await setTracking(page, true);
    await toSecondItem(page);
    await page.keyboard.press('Backspace');

    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Paragraph formatted');
    expect((await markers(page))[1]).toBeNull();
    const saved = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(saved).toMatch(/<w:pPrChange [^>]*><w:pPr><w:pStyle w:val="ListParagraph"\/><w:numPr>/);

    /* The indent goes with the next press: still one record. */
    await page.keyboard.press('Backspace');
    await settle(page);
    await expect(reviewRows(page)).toHaveCount(1);

    await decide(reviewRows(page), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await markers(page)).toEqual(before);
    expect(await documentText(page)).toBe('one\ntwo\nthree');
});

test('"Restart at 1" is recorded on every item it moves (#867)', async ({ page }) => {
    await boot(page);
    await typeList(page, 'Numbered list');
    expect(await markers(page)).toEqual(['1.', '2.', '3.']);
    await setTracking(page, true);
    await toSecondItem(page);
    await openTab(page, 'Home');
    await page.getByRole('button', { name: 'Numbering options' }).click();
    await page.getByRole('menuitem', { name: 'Restart at 1' }).click();

    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('List');
    expect(await markers(page)).toEqual(['1.', '1.', '2.']);
    const saved = partXml(await saveThroughFileMenu(page), 'word/document.xml');
    expect(saved.match(/<w:pPrChange /g), 'one for each item').toHaveLength(2);
    await openTab(page, 'Review');
    await page.getByRole('button', { name: 'Reject all revisions' }).click();
    await expect(reviewRows(page)).toHaveCount(0);
    expect(await markers(page)).toEqual(['1.', '2.', '3.']);
});

test('a paragraph formatted in a header is recorded there (#867)', async ({ page }) => {
    await boot(page);
    const card = await pageCard(page, 0);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 40);
    await expect(page.locator('.story-band')).toHaveCount(1);
    await page.keyboard.type('Letterhead');
    await setTracking(page, true);
    await openTab(page, 'Home');
    const centre = page.getByRole('button', { name: 'Align center' });
    await centre.click();
    await expect(centre).toHaveAttribute('aria-pressed', 'true');

    await expect(reviewRows(page)).toHaveCount(1);
    await expect(reviewRows(page)).toContainText('Paragraph formatted');
    await expect(reviewRows(page)).toContainText('Header');
    const saved = partXml(await saveThroughFileMenu(page), 'word/header1.xml');
    expect(saved).toContain('<w:pPrChange ');
    await decide(reviewRows(page), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    await openTab(page, 'Home');
    await expect(centre).toHaveAttribute('aria-pressed', 'false');
});
