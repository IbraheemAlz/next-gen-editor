import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { outline, paragraphProps, savedXml } from './helpers/outline';

/* Which paragraphs, which letters and which story a command is about, as the
 * user sees it: issues #901 (a line selected with Shift+Down), #902 (Ctrl+Space
 * at a bare caret), #1037 (Undo of a Replace All made from an open text box).
 * Keys and clicks only. */

test.use({ viewport: { width: 1600, height: 1200 } });

async function lines(page: Page, ...text: string[]): Promise<void> {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    for (const [i, line] of text.entries()) {
        if (i > 0) await page.keyboard.press('Enter');
        await page.keyboard.type(line);
    }
    await settle(page);
}

test.describe('one line selected with Shift+Down (#901)', () => {
    const PROPS: ReadonlyArray<[string, (page: Page) => Promise<void>, RegExp]> = [
        ['Ctrl+E', (page) => page.keyboard.press('Control+e'), /<w:jc w:val="center"\/>/],
        [
            'the list button',
            (page) => page.getByRole('button', { name: 'Bulleted list', exact: true }).click(),
            /<w:numPr>/,
        ],
        [
            'the indent button',
            (page) => page.getByRole('button', { name: 'Increase indent' }).click(),
            /<w:ind /,
        ],
    ];
    for (const [what, use, written] of PROPS) {
        test(`${what} changes that paragraph, not the next one`, async ({ page }) => {
            await lines(page, 'one', 'two', 'three');
            await openTab(page, 'Home');
            await page.keyboard.press('Control+Home');
            await page.keyboard.press('Shift+ArrowDown');
            await use(page);
            await settle(page);
            const xml = await savedXml(page);
            expect(outline(xml)).toEqual(['one', 'two', 'three']);
            expect(paragraphProps(xml, 0)).toMatch(written);
            expect(paragraphProps(xml, 1)).not.toMatch(written);
            expect(paragraphProps(xml, 2)).not.toMatch(written);
        });
    }
});

test('Ctrl+Space at a bare caret: what is typed next holds no formatting (#902)', async ({
    page,
}) => {
    await lines(page, '');
    await page.keyboard.press('Control+b');
    await page.keyboard.type('bold');
    await page.keyboard.press('Control+Space');
    await page.keyboard.type('plain');
    await settle(page);
    const run = (text: string, xml: string) =>
        [...xml.matchAll(/<w:r(?=[\s>])[^>]*>[\s\S]*?<\/w:r>/g)].find((r) => r[0].includes(text))![0];
    const xml = await savedXml(page);
    expect(run('>bold<', xml)).toContain('<w:b/>');
    expect(run('>plain<', xml)).not.toContain('<w:rPr>');
});

test('Undo of a Replace All leaves the text box open, with the caret in it (#1037)', async ({
    page,
}) => {
    await lines(page, 'a cat and ');
    await openTab(page, 'Insert');
    await page.getByRole('button', { name: 'Insert text box' }).click();
    const close = page.getByRole('button', { name: 'Close text box editing' });
    await expect(close).toBeVisible();
    await settle(page);
    const card = page.locator('.editor-page[data-page-index="0"]');
    const from = (await card.boundingBox())!;
    const inBox = (await card.locator('.caret').boundingBox())!;
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.type('cat in the box');
    await settle(page);

    await page.keyboard.press('Control+h');
    await page.getByRole('textbox', { name: 'Replace with' }).fill('elephant');
    const search = page.getByRole('searchbox').or(page.locator('.nge-navigation__search input'));
    await search.first().fill('cat');
    /* The search has gone to the first match, in the body: back into the box. */
    await expect(close).toHaveCount(0);
    const now = (await card.boundingBox())!;
    await page.mouse.click(
        inBox.x + 60 + now.x - from.x,
        inBox.y + inBox.height / 2 + now.y - from.y,
    );
    await page.keyboard.press('Control+End');
    await expect(close).toBeVisible();
    await page.getByRole('button', { name: 'Replace All' }).click();
    await expect(page.locator('.nge-navigation__done')).toContainText('in 2 places.');
    const body = page.locator('.a11y-mirror > p').first();
    const box = page.locator('.a11y-mirror > [role="group"]');
    await expect(body).toHaveText('a elephant and ');
    await expect(box).toHaveText('elephant in the box');
    await expect(close, 'Replace All stays in the box').toBeVisible();

    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await expect(body).toHaveText('a cat and ');
    await expect(close, 'the box is still the open story').toBeVisible();
    await page.keyboard.type('!');
    await expect(box, 'the caret is where it was').toHaveText('cat in the box!');
});
