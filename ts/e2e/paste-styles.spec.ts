import { test, expect, type BrowserContext, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { boot, documentText, settle } from './helpers/editor';
import { newDocument, openFile, saveFile } from './helpers/files';
import { replyTo } from './helpers/replies';

/* A style of one's own goes along with its text into another document (issue
 * #1301): two tabs share the clipboard, the text is copied and pasted with the
 * keys, and the style is there with its look, in the menu, for other text too.
 * A document that has a style of that name keeps its own. */

const MIME = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const INPUT = 'textarea[data-nge-hidden-input]';
const NORMAL =
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>';

const style = (id: string, name: string, more: string, type = 'paragraph'): string =>
    `<w:style w:type="${type}" w:customStyle="1" w:styleId="${id}"><w:name w:val="${name}"/>${more}</w:style>`;
const line = (id: string, text: string): string =>
    `<w:p><w:pPr><w:pStyle w:val="${id}"/></w:pPr><w:r><w:t>${text}</w:t></w:r></w:p>`;

const trigger = (page: Page) => page.locator('.nge-styles__trigger');
const rowNamed = (page: Page, name: string) =>
    page.getByRole('menuitemradio', { name, exact: true });
const pressed = (page: Page, name: string) =>
    page.locator(`button[aria-label="${name}"]`).first().getAttribute('aria-pressed');

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.bringToFront();
    await page.locator(INPUT).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

async function tab(context: BrowserContext): Promise<Page> {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const page = await context.newPage();
    await boot(page);
    return page;
}

/** A tab with the empty page of File > New. */
async function emptyTab(context: BrowserContext): Promise<Page> {
    const page = await tab(context);
    await newDocument(page);
    return page;
}

/** A tab with a document of `body` and the definitions `styles`. */
async function tabWith(context: BrowserContext, body: string, styles: string): Promise<Page> {
    const page = await tab(context);
    const docx = storedDocx(documentXml(body), stylesXml(NORMAL + styles));
    await openFile(page, { name: 'offer.docx', mimeType: MIME, buffer: Buffer.from(docx) });
    return page;
}

/** All of `from`, pasted where the caret of `to` is. */
async function carry(from: Page, to: Page): Promise<void> {
    await press(from, 'Control+a');
    await copied(from, () => from.keyboard.press('Control+c'));
    await replyTo(to, ['PASTE_HTML'], () => press(to, 'Control+v'));
    await settle(to);
}

/** The styles of a saved document: name and definition. */
function stylesIn(docx: Buffer): Array<{ name: string; xml: string }> {
    const xml = readZipEntry(docx, 'word/styles.xml');
    return [...xml.matchAll(/<w:style .*?<\/w:style>/gs)].map(([xml]) => ({
        name: /<w:name w:val="([^"]*)"/.exec(xml)?.[1] ?? '',
        xml,
    }));
}

test('a style made in one document is there in the other, for other text too', async ({
    context,
}) => {
    test.setTimeout(150_000);
    const a = await emptyTab(context);
    await a.locator(INPUT).focus();
    await a.keyboard.type('Our offer');
    await press(a, 'Control+a', 'Control+b', 'Control+i', 'Control+e');
    await trigger(a).click();
    await a.getByRole('menuitem', { name: 'Create a style…' }).click();
    const dialog = a.getByRole('dialog', { name: 'Create a style' });
    await dialog.getByLabel('Name').fill('Offer heading');
    await dialog.getByRole('button', { name: 'Create' }).click();
    await expect(dialog).toBeHidden();
    await settle(a);

    const b = await emptyTab(context);
    await carry(a, b);
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: Offer heading');
    expect(await pressed(b, 'Bold')).toBe('true');

    /* Another paragraph, in Normal: the menu has the style for it. */
    await press(b, 'Enter');
    await trigger(b).click();
    await rowNamed(b, 'Normal').click();
    await settle(b);
    await b.locator(INPUT).focus();
    await b.keyboard.type('And another one');
    expect(await pressed(b, 'Bold')).toBe('false');
    await trigger(b).click();
    await rowNamed(b, 'Offer heading').click();
    await settle(b);
    expect(await pressed(b, 'Bold')).toBe('true');
    expect(await pressed(b, 'Italic')).toBe('true');
    expect(await pressed(b, 'Align center')).toBe('true');

    /* It is in the file, once, and in the menu of the opened file. */
    const saved = await saveFile(b);
    const offers = stylesIn(saved).filter((s) => s.name === 'Offer heading');
    expect(offers).toHaveLength(1);
    expect(offers[0]!.xml).toMatch(/<w:qFormat\/>.*<w:jc w:val="center"\/>.*<w:b\/>.*<w:i\/>/s);
    await openFile(b, { name: 'b.docx', mimeType: MIME, buffer: saved });
    expect(await documentText(b)).toContain('And another one');
    await trigger(b).click();
    await expect(rowNamed(b, 'Offer heading')).toBeVisible();
    await b.keyboard.press('Escape');
});

test('one undo takes the text and its style away', async ({ context }) => {
    test.setTimeout(150_000);
    const own = style('Style1', 'Offer heading', '<w:qFormat/><w:rPr><w:b/></w:rPr>');
    const a = await tabWith(context, line('Style1', 'Our offer'), own);
    const b = await emptyTab(context);
    await carry(a, b);
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: Offer heading');
    await press(b, 'Control+z');
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: Normal');
    await trigger(b).click();
    await expect(rowNamed(b, 'Normal')).toBeVisible();
    await expect(rowNamed(b, 'Offer heading')).toHaveCount(0);
    await b.keyboard.press('Escape');
    await press(b, 'Control+y');
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: Offer heading');
});

test('the name decides: a document keeps its own style, and an id alone means nothing', async ({
    context,
}) => {
    test.setTimeout(150_000);
    const a = await tabWith(
        context,
        line('Style1', 'Our offer') + line('Style2', 'Our terms'),
        style('Style1', 'Offer heading', '<w:qFormat/><w:rPr><w:b/><w:sz w:val="40"/></w:rPr>') +
            style('Style2', 'Offer terms', '<w:qFormat/><w:rPr><w:i/></w:rPr>'),
    );
    const b = await tabWith(
        context,
        line('Heading', 'Theirs') + line('Style2', 'Minutes') + '<w:p/>',
        style('Heading', 'offer heading', '<w:qFormat/><w:rPr><w:u w:val="single"/></w:rPr>') +
            style('Style2', 'Minutes', '<w:qFormat/><w:rPr><w:strike/></w:rPr>'),
    );
    await press(b, 'Control+End');
    await carry(a, b);
    /* The last pasted line has a style of its own here … */
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: Offer terms');
    expect(await pressed(b, 'Italic')).toBe('true');
    expect(await pressed(b, 'Strikethrough')).toBe('false');
    /* … the one above it the look this document gives the name. */
    await press(b, 'ArrowUp');
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: offer heading');
    expect(await pressed(b, 'Underline')).toBe('true');
    expect(await pressed(b, 'Bold')).toBe('false');
    await press(b, 'ArrowUp');
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: Minutes');
    const names = stylesIn(await saveFile(b)).map((s) => s.name.toLowerCase());
    expect(names.sort()).toEqual(['minutes', 'normal', 'offer heading', 'offer terms']);
});

test('a heading in Arabic and a style of a few words go along as well', async ({ context }) => {
    test.setTimeout(150_000);
    const a = await tabWith(
        context,
        line('Style1', 'عرضنا') +
            '<w:p><w:r><w:t xml:space="preserve">It costs </w:t></w:r>' +
            '<w:r><w:rPr><w:rStyle w:val="Style2"/></w:rPr><w:t>900</w:t></w:r></w:p>',
        style(
            'Style1',
            'عنوان العرض',
            '<w:qFormat/><w:pPr><w:bidi/></w:pPr><w:rPr><w:bCs/><w:szCs w:val="44"/><w:rtl/></w:rPr>',
        ) + style('Style2', 'Offer price', '<w:qFormat/><w:rPr><w:b/></w:rPr>', 'character'),
    );
    const b = await emptyTab(context);
    await carry(a, b);
    await expect(trigger(b)).toHaveAccessibleName('Character style: Offer price');
    await press(b, 'Control+Home');
    await expect(trigger(b)).toHaveAccessibleName('Paragraph style: عنوان العرض');
    await expect(b.locator('.a11y-mirror [dir="rtl"]').first()).toContainText('عرضنا');
    expect(await pressed(b, 'Bold')).toBe('true');
    const names = stylesIn(await saveFile(b)).map((s) => s.name);
    expect(names).toContain('عنوان العرض');
    expect(names).toContain('Offer price');
});
