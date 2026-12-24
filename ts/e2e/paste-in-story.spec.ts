import { test, expect, type Locator, type Page } from '@playwright/test';
import { bandBox, pageCard } from './helpers/bands';
import { editorPage, pasteKeys, putOnClipboard } from './helpers/clipboard';
import { readZipEntry } from './helpers/docx';
import { ribbonTool, settle } from './helpers/editor';
import { saveFile } from './helpers/files';

/* Issue #1084 — Ctrl+V of formatted text, and a picture, in a header, a
 * footnote and a text box. The engine refused both there: "isn't available
 * while editing a header, footer or note". */

const PNG =
    'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==';
const RICH =
    '<p>one <b>bold</b> two</p><ol><li>first</li><li>second</li></ol>' +
    '<table><tr><td>left</td><td>right</td></tr></table>' +
    `<p>see <img src="data:image/png;base64,${PNG}" width="20" height="10"> it</p>`;

interface Story {
    name: string;
    part: string;
    enter: (page: Page) => Promise<void>;
    /** The story in the accessibility mirror. */
    region: (page: Page) => Locator;
}

const mirror = (page: Page, sel: string): Locator => page.locator(`.a11y-mirror ${sel}`).first();
const press = (name: string) => async (page: Page) =>
    (await ribbonTool(page, name === 'Insert text box' ? 'Insert' : 'References', name)).click();

const STORIES: Story[] = [
    {
        name: 'header',
        part: 'word/header1.xml',
        enter: async (page) => {
            const card = await pageCard(page, 0);
            await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
            await bandBox(page, 0, false);
        },
        region: (page) => mirror(page, '[role="banner"]'),
    },
    {
        name: 'footnote',
        part: 'word/footnotes.xml',
        enter: press('Insert footnote'),
        region: (page) => mirror(page, '[role="doc-footnote"]'),
    },
    {
        name: 'text box',
        part: 'word/document.xml',
        enter: press('Insert text box'),
        region: (page) => mirror(page, '[role="group"]'),
    },
];

for (const { name, part, enter, region } of STORIES) {
    test(`formatted text is pasted into a ${name}`, async ({ context }) => {
        const page = await editorPage(context, 'the text');
        await putOnClipboard(page, RICH, 'plain text');
        await enter(page);
        await page.keyboard.type('Here ');
        await pasteKeys(page);

        const story = region(page);
        await expect(story).toContainText('Here one bold two');
        await expect(story.locator('[role="listitem"]')).toHaveCount(2);
        await expect(story.locator('td')).toHaveText(['left', 'right']);
        await expect(story.locator('img, [role="img"]')).toHaveCount(1);
        /* The text of the document is as it was. */
        await expect(page.locator('.a11y-mirror > p').first()).toContainText('the text');
        await expect(page.locator('.nge-toast')).not.toContainText('available');

        const xml = readZipEntry(new Uint8Array(await saveFile(page)), part);
        expect(xml).toMatch(/<w:b\/>(?:(?!<\/w:r>).)*bold/);
        expect(xml).toMatch(/<w:numPr>/);
        expect(xml).toMatch(/<w:tbl>.*left.*right.*<\/w:tbl>/);
        expect(xml).toMatch(/r:embed="/);

        /* One step takes it out again, and typing goes on in the story. */
        await page.locator('textarea[data-nge-hidden-input]').focus();
        await page.keyboard.press('Control+z');
        await settle(page);
        await expect(story).not.toContainText('bold');
        await page.keyboard.type('again');
        await expect(story).toContainText('Here again');
    });
}

test('Insert > Picture puts a logo into the header', async ({ context }) => {
    const page = await editorPage(context, 'the text');
    await STORIES[0]!.enter(page);
    const button = await ribbonTool(page, 'Insert', 'Insert image');
    await expect(button).toBeEnabled();
    const chooser = page.waitForEvent('filechooser');
    await button.click();
    await (
        await chooser
    ).setFiles({ name: 'logo.png', mimeType: 'image/png', buffer: Buffer.from(PNG, 'base64') });
    const banner = STORIES[0]!.region(page);
    await expect(banner.locator('img, [role="img"]')).toHaveCount(1);
    /* It is selected as a click selects it; typing goes on behind it. */
    await expect(page.locator('.image-handles')).toBeVisible();
    await page.keyboard.type('Company');
    await expect(banner).toContainText('Company');
    const xml = readZipEntry(new Uint8Array(await saveFile(page)), 'word/header1.xml');
    expect(xml).toMatch(/r:embed="[^"]+".*Company/);
});
