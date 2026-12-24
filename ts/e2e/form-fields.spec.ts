import { expect, test, type Locator, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { drawnBox } from './helpers/check-box';
import { boot, documentText, settle } from './helpers/editor';
import { partXml, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, openDocx } from './helpers/tables';

/* Issues #275 / #448 - the form fields of Word before content controls: a
 * check box and a list are drawn and are one object, and in a document
 * protected for filling in forms a click or Space ticks the box, the list
 * opens from its button, and Tab goes from field to field.
 *
 * Every step under test is a real click, key or button; `__dispatch` only
 * measures where a character is and which pixels are dark. */

const FIXTURE = readFileSync(
    fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/form_fields.docx', import.meta.url),
    ),
);

/* As in `content-controls.spec.ts`: nothing scrolls between the measuring and
 * the click. */
test.use({ viewport: { width: 1280, height: 1400 } });

/** Paragraphs of the fixture (`test_fixtures_controls.rs`), and where the
 *  field starts in each. */
const AGREE = { line: 1, at: 7 };
const BIG = { line: 2, at: 5 };
const REGION = { line: 3, at: 8 };
const CITY = 4;
const END = 6;

const line = (page: Page, idx: number): Locator => page.locator('.a11y-mirror p').nth(idx);
const status = (page: Page): Locator => page.locator('.nge-content-controls__status').first();

async function clickOn(page: Page, idx: number, at: number): Promise<void> {
    const from = await caretRectAt(page, block(idx), at);
    const p = await client(page, from.x, from.y + from.h / 2);
    await caretRectAt(page, block(END), 0);
    await page.mouse.click(p.x + 5, p.y);
    await settle(page);
}

test.beforeEach(async ({ page }) => {
    await boot(page);
    await openDocx(page, 'form-fields.docx', FIXTURE);
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Old form');
});

test('the boxes are drawn; a click ticks one, Space clears it', async ({ page }) => {
    await expect(line(page, AGREE.line)).toHaveText('Agree: ☐ yes');
    await expect(line(page, BIG.line)).toHaveText('Big: ☒ on');
    await expect(line(page, REGION.line)).toHaveText('Region: North side');
    expect(await drawnBox(page, AGREE.line, AGREE.at)).toBe('empty');
    expect(await drawnBox(page, BIG.line, BIG.at)).toBe('crossed');

    await clickOn(page, AGREE.line, AGREE.at);
    await expect(line(page, AGREE.line)).toHaveText('Agree: ☒ yes');
    await expect(status(page)).toHaveText('Agree, check box, ticked. Space changes it.');
    expect(await drawnBox(page, AGREE.line, AGREE.at)).toBe('crossed');
    const saved = await saveThroughFileMenu(page);
    expect(partXml(saved, 'word/document.xml')).toContain('<w:default w:val="0"/><w:checked/>');

    await page.keyboard.press('Space');
    await expect(line(page, AGREE.line)).toHaveText('Agree: ☐ yes');
});

test('Tab goes from field to field; a list opens with Alt+Down, a text field fills up', async ({
    page,
}) => {
    await clickOn(page, 0, 2);
    await page.keyboard.press('Tab');
    await expect(status(page)).toHaveText('Agree, check box, not ticked. Space changes it.');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await expect(page.getByRole('button', { name: 'Choose an item: Region' })).toBeVisible();
    await page.keyboard.press('Alt+ArrowDown');
    await page.getByRole('menuitemradio', { name: 'South' }).click();
    await expect(line(page, REGION.line)).toHaveText('Region: South side');

    await page.keyboard.press('Tab');
    await page.keyboard.type('Dhahran City');
    await expect(line(page, CITY)).toHaveText('City: Dhahran  end');
    await expect(page.locator('.nge-toast')).toContainText('This field is full');
    /* The text around the fields stays as it is. */
    await clickOn(page, 0, 2);
    await page.keyboard.type('x');
    await settle(page);
    await expect(line(page, 0)).toHaveText('Old form fields.');
});
