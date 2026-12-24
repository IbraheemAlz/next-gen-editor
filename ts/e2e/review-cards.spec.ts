import { test, expect, type Page } from '@playwright/test';
import { para, run } from './helpers/combo';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { decide, reviewRows, setTracking } from './helpers/review';
import { openDocx, openTableMenu } from './helpers/tables';

/* Issue #1101 — the review pane has one card per change and the card says what
 * was changed, as in Word for the web: "Inserted hello world", "Replaced old
 * words with new words", "Formatted Bold". Real keys and clicks. */

test.use({ viewport: { width: 1280, height: 1000 } });

const typing = (page: Page) => page.locator('textarea[data-nge-hidden-input]').focus();

/** `text` in an empty document, tracking on behind it. */
async function tracked(page: Page, text: string): Promise<void> {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    await page.keyboard.type(text);
    await setTracking(page, true);
    await typing(page);
}

/** What the cards say, one line each. */
const cards = (page: Page) =>
    reviewRows(page).evaluateAll((rows) =>
        rows.map((row) => {
            const said = (part: string) => row.querySelector(`.nge-tc__${part}`)?.textContent ?? '';
            return `${said('kind')}: ${said('words')}`;
        }),
    );
const expectCards = (page: Page, expected: string[]) =>
    expect.poll(() => cards(page)).toEqual(expected);

/** Select the `n` characters behind the caret. */
async function selectAhead(page: Page, n: number): Promise<void> {
    for (let i = 0; i < n; i++) await page.keyboard.press('Shift+ArrowRight');
}

test('typing over words is one card, and one decision', async ({ page }) => {
    await tracked(page, 'keep old words here');
    await page.keyboard.press('Home');
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowRight');
    await selectAhead(page, 9);
    await page.keyboard.type('new text');
    await expectCards(page, ['Replaced: old words with new text']);

    await decide(reviewRows(page).first(), 'Reject');
    await expectCards(page, []);
    expect(await documentText(page)).toBe('keep old words here');
    /* The decision is one step back. */
    await typing(page);
    await page.keyboard.press('Control+z');
    await expectCards(page, ['Replaced: old words with new text']);
    await decide(reviewRows(page).first(), 'Accept');
    await expectCards(page, []);
    expect(await documentText(page)).toBe('keep new text here');
});

test('so are words taken away with Backspace and the ones typed then', async ({ page }) => {
    await tracked(page, 'keep old');
    for (let i = 0; i < 3; i++) await page.keyboard.press('Backspace');
    await expectCards(page, ['Deleted: old']);
    await page.keyboard.type('new');
    await expectCards(page, ['Replaced: old with new']);
    await decide(reviewRows(page).first(), 'Accept');
    await expectCards(page, []);
    expect(await documentText(page)).toBe('keep new');
});

test('text with an Enter in it is one card; an Enter alone says so', async ({ page }) => {
    await tracked(page, 'one');
    await page.keyboard.type(' two');
    await page.keyboard.press('Enter');
    await page.keyboard.type('three');
    await expectCards(page, ['Inserted: two three']);
    await page.keyboard.press('Control+z');
    await settle(page);
    await page.keyboard.press('Control+Home');
    await page.keyboard.press('Enter');
    await expect.poll(async () => (await cards(page))[0]).toBe('Paragraph split: ');
});

test('formatting is named, and an Arabic text reads from its own side', async ({ page }) => {
    await tracked(page, 'plain words');
    await page.keyboard.press('Shift+Home');
    await page.keyboard.press('Control+b');
    await page.keyboard.press('Control+i');
    await expectCards(page, ['Formatted: Bold, Italic']);
    await page.keyboard.press('End');
    await page.keyboard.type(' نص عربي');
    await expectCards(page, ['Formatted: Bold, Italic', 'Inserted: نص عربي']);
    const words = reviewRows(page).nth(1).locator('.nge-tc__words');
    await expect(words).toHaveCSS('direction', 'rtl');
});

test('a deleted table row says the text of its cells', async ({ page }) => {
    await boot(page);
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    await page.evaluate(async () => {
        await (window as any).__dispatch({ type: 'INSERT_TABLE_AT_CARET', rows: 2, cols: 2 });
    });
    await typing(page);
    await page.keyboard.type('old row');
    await page.keyboard.press('Tab');
    await page.keyboard.type('gone');
    await setTracking(page, true);
    await typing(page);
    await openTableMenu(page);
    await page.getByRole('menuitem', { name: 'Delete row' }).click();
    await expectCards(page, ['Table row deleted: old row gone']);
    await decide(reviewRows(page).first(), 'Accept');
    await expectCards(page, []);
    expect(await documentText(page)).not.toContain('gone');
});

/* Issue #1206 - "block 12 · 340–352" told a writer nothing. */
test('a card says the page of its change, and the row in a table', async ({ page }) => {
    const by = 'w:author="Reviewer" w:date="2026-12-24T07:00:00Z"';
    let id = 0;
    const added = (text: string) => `<w:ins w:id="${++id}" ${by}>${run(text)}</w:ins>`;
    const next = '<w:pageBreakBefore/>';
    const row = (inner: string) =>
        `<w:tr><w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>${para(inner)}</w:tc></w:tr>`;
    const grid = '<w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>';
    const body = [
        para(added('at the start')),
        para(run('a table'), next),
        `<w:tbl>${grid}${row(run('one'))}${row(added('in a cell'))}</w:tbl>`,
        ...Array.from({ length: 60 }, (_, i) => para(run(`page ${i + 3}`), next)),
        para(added('at the end'), next),
    ];
    await boot(page);
    await openDocx(page, 'changed.docx', storedDocx(documentXml(body.join(''))));
    const places = () =>
        reviewRows(page).evaluateAll((rows) =>
            rows.map((row) => row.querySelector('.nge-tc__place')?.textContent ?? ''),
        );
    await expect
        .poll(places, { message: 'the last page is not laid out yet' })
        .toEqual(['Page 1', 'Page 2, table row 2', '']);
    await typing(page);
    await page.keyboard.press('Control+End');
    await expect.poll(places).toEqual(['Page 1', 'Page 2, table row 2', 'Page 63']);
});
