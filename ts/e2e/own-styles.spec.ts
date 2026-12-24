import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, documentText, ribbonTool, settle, styleTool } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';

/* A style of one's own, made from text one has just formatted (issue #1298),
 * and a style brought to match the text (issue #1299), as in Word's gallery.
 *
 * Everything goes through the real controls: keys select and format, the style
 * menu and its dialog take the clicks, and what came of it is read off the
 * toolbar and the SAVED package. */

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:rPr><w:b/><w:bCs/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>',
);
const line = (text: string, style = ''): string =>
    `<w:p>${style && `<w:pPr><w:pStyle w:val="${style}"/></w:pPr>`}<w:r><w:t>${text}</w:t></w:r></w:p>`;
const DOCX = storedDocx(
    documentXml(
        line('First chapter', 'Heading1') +
            line('Read the small print') +
            line('Second chapter', 'Heading1') +
            line('The very last words'),
    ),
    STYLES,
);
const MIME = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const trigger = (page: Page): Locator => page.locator('.nge-styles__trigger');
const styleRow = (page: Page, id: string): Locator =>
    page.locator(`.nge-styles__item[data-nge-style="${id}"]`);
const dialog = (page: Page): Locator => page.getByRole('dialog', { name: 'Create a style' });
const pressed = async (page: Page, name: string): Promise<string | null> =>
    page.locator(`button[aria-label="${name}"]`).first().getAttribute('aria-pressed');

async function open(page: Page, docx: Uint8Array = DOCX): Promise<void> {
    const buffer = Buffer.from(docx);
    await openFile(page, { name: 'own-styles.docx', mimeType: MIME, buffer });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('last words');
}

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

/** The caret at the start of paragraph `n`. */
async function goTo(page: Page, n: number): Promise<void> {
    await press(page, 'Control+Home', ...Array<string>(n).fill('Control+ArrowDown'));
}

async function openCreate(page: Page): Promise<void> {
    await trigger(page).click();
    await page.getByRole('menuitem', { name: 'Create a style…' }).click();
    await expect(dialog(page)).toBeVisible();
}

interface Saved {
    /** The properties and the text of each paragraph. */
    paragraphs: string[];
    styles: string;
    bytes: Buffer;
}

async function save(page: Page): Promise<Saved> {
    const bytes = await saveFile(page);
    const document = readZipEntry(bytes, 'word/document.xml');
    const paragraphs = [...document.matchAll(/<w:p(?: [^>]*)?>(.*?)<\/w:p>/gs)].map((m) =>
        m[1]!.replace(/<\/?w:(?:r|t)(?: [^>]*)?>/g, ''),
    );
    return { paragraphs, styles: readZipEntry(bytes, 'word/styles.xml'), bytes };
}

const styleXml = (styles: string, id: string): string =>
    new RegExp(`<w:style [^>]*w:styleId="${id}".*?</w:style>`, 's').exec(styles)?.[0] ?? '';

test.beforeEach(async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await open(page);
});

test('a paragraph one has formatted becomes a style for the others', async ({ page }) => {
    await goTo(page, 1);
    await press(page, 'Shift+End', 'Control+i');
    await (await ribbonTool(page, 'Home', 'Align center')).click();
    await settle(page);

    await openCreate(page);
    const name = dialog(page).getByLabel('Name');
    await expect(name).toHaveValue('Style1');
    await expect(dialog(page).getByLabel('Style type')).toHaveValue('Paragraph');
    await expect(dialog(page).getByLabel('Based on')).toContainText("Normal (the text's style)");
    await name.fill('Fine print');
    await name.press('Enter');
    await expect(dialog(page)).toBeHidden();
    await settle(page);
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Fine print');
    expect(await pressed(page, 'Italic')).toBe('true');

    /* The keys are the document's again; another paragraph takes the style. */
    await page.keyboard.press('Control+End');
    await settle(page);
    expect(await pressed(page, 'Italic')).toBe('false');
    await trigger(page).click();
    await expect(styleRow(page, 'Fineprint')).toHaveText('Fine print');
    await styleRow(page, 'Fineprint').click();
    await settle(page);
    expect(await pressed(page, 'Italic')).toBe('true');
    expect(await pressed(page, 'Align center')).toBe('true');

    const saved = await save(page);
    const named = '<w:pPr><w:pStyle w:val="Fineprint"/></w:pPr>';
    expect(saved.paragraphs[1]).toBe(`${named}Read the small print`);
    expect(saved.paragraphs[3]).toBe(`${named}The very last words`);
    const style = styleXml(saved.styles, 'Fineprint');
    expect(style).toContain('w:customStyle="1"');
    expect(style).toMatch(/<w:name w:val="Fine print"\/><w:basedOn w:val="Normal"\/>/);
    expect(style).toMatch(/<w:qFormat\/>.*<w:jc w:val="center"\/>.*<w:i\/>/s);

    /* The file brings it back into the menu. */
    await open(page, saved.bytes);
    await trigger(page).click();
    await expect(styleRow(page, 'Fineprint')).toBeVisible();
});

test('some words become a character style, and one undo takes it all back', async ({ page }) => {
    const before = (await save(page)).paragraphs;
    await goTo(page, 1);
    await press(page, 'Control+Shift+ArrowRight', 'Control+b');
    await openCreate(page);
    await expect(dialog(page).getByLabel('Style type')).toHaveValue('Character');
    await expect(dialog(page).getByLabel('Next paragraph')).toHaveCount(0);
    await dialog(page).getByLabel('Name').fill('Key word');
    await dialog(page).getByRole('button', { name: 'Create' }).click();
    await expect(dialog(page)).toBeHidden();
    await settle(page);
    await expect(trigger(page)).toHaveAccessibleName('Character style: Key word');
    const saved = await save(page);
    expect(saved.paragraphs[1]).toBe('<w:rPr><w:rStyle w:val="Keyword"/></w:rPr>Read the small print');

    await press(page, 'Control+z', 'Control+z');
    expect((await save(page)).paragraphs).toEqual(before);
});

test('what one types before the engine has answered counts', async ({ page }) => {
    await goTo(page, 1);
    await press(page, 'Control+Shift+ArrowRight', 'Control+b');
    await page.evaluate(() => {
        const client = (window as any).__engineClient;
        const send = client.dispatch.bind(client);
        client.dispatch = async (cmd: { type: string }, ...rest: unknown[]) => {
            const evt = await send(cmd, ...rest);
            const late = cmd.type === 'GET_STYLE_GALLERY' ? 1_000 : 0;
            await new Promise((done) => setTimeout(done, late));
            return evt;
        };
    });
    await openCreate(page);
    await page.keyboard.type('Key word');
    await page.keyboard.press('Enter');
    await expect(dialog(page)).toBeHidden();
    await settle(page);
    await expect(trigger(page)).toHaveAccessibleName('Character style: Key word');
});

test('a name no style can have is refused in the dialog', async ({ page }) => {
    await goTo(page, 1);
    await openCreate(page);
    const name = dialog(page).getByLabel('Name');
    const create = dialog(page).getByRole('button', { name: 'Create' });
    await name.fill('HEADING 1');
    await create.click();
    await expect(dialog(page).getByRole('alert')).toHaveText(/style with this name already/);
    await expect(name).toBeFocused();
    await name.fill('one, two');
    await expect(dialog(page).getByRole('alert')).toHaveText('');
    await create.click();
    await expect(dialog(page).getByRole('alert')).toHaveText(/without a comma/);
    await name.fill(' ');
    await expect(create).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(dialog(page)).toBeHidden();
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Normal');
});

test('"Update to match selection" brings every paragraph of the style along', async ({ page }) => {
    await goTo(page, 2);
    await press(page, 'Shift+End', 'Control+i', 'Control+u');
    await goTo(page, 0);
    expect(await pressed(page, 'Italic')).toBe('false');

    await goTo(page, 2);
    await press(page, 'Shift+End');
    await (await styleTool(page, 'Heading 1', 'Update Heading 1 to match selection')).click();
    await expect(page.locator('.nge-styles__menu')).toHaveCount(0);
    await settle(page);
    await goTo(page, 0);
    expect(await pressed(page, 'Italic')).toBe('true');
    expect(await pressed(page, 'Bold')).toBe('true');
    await goTo(page, 1);
    expect(await pressed(page, 'Italic')).toBe('false');

    const saved = await save(page);
    const named = '<w:pPr><w:pStyle w:val="Heading1"/></w:pPr>';
    expect(saved.paragraphs[0]).toBe(`${named}First chapter`);
    expect(saved.paragraphs[2]).toBe(`${named}Second chapter`);
    expect(styleXml(saved.styles, 'Heading1')).toMatch(/<w:b\/>.*<w:i\/>.*<w:u w:val="single"\/>/s);

    await press(page, 'Control+z');
    await goTo(page, 0);
    expect(await pressed(page, 'Italic')).toBe('false');
    await goTo(page, 2);
    expect(await pressed(page, 'Italic')).toBe('true');
});

test('the menu of a row opens with a right click and with the keys', async ({ page }) => {
    await goTo(page, 0);
    await trigger(page).click();
    const more = page.getByRole('menuitem', { name: 'More for Heading 1', exact: true });
    const update = page.getByRole('menuitem', { name: 'Update Heading 1 to match selection' });
    await styleRow(page, 'Heading1').click({ button: 'right' });
    await expect(update).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(update).toHaveCount(0);
    await expect(more).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(styleRow(page, 'Heading1')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(update).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: 'Edit style…' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(more).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(page.locator('.nge-styles__menu')).toHaveCount(0);
});
