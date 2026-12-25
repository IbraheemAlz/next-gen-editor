import { test, expect, type Page } from '@playwright/test';
import { copied } from './helpers/clipboard';
import { boot, burst, documentText, settle, styleTool } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';

/* Issue #801 — character styles (Emphasis, Strong, a document's own ones) in
 * the style menu, as in Word: a row puts the SELECTED TEXT in the style, or
 * what is typed next when there is only a caret.
 *
 * Everything under test goes through the real UI: the File menu opens and
 * saves the package, the keyboard selects and types, the style menu takes the
 * clicks and keys. What the text is in is read off the SAVED package. The
 * document defines one character style of its own (`Code`, bold, red) and a
 * `Heading 1` with its linked character half. */

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:link w:val="Heading1Char"/><w:uiPriority w:val="9"/><w:qFormat/><w:rPr><w:b/><w:bCs/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>' +
        '<w:style w:type="character" w:customStyle="1" w:styleId="Heading1Char"><w:name w:val="Heading 1 Char"/><w:basedOn w:val="DefaultParagraphFont"/><w:link w:val="Heading1"/><w:uiPriority w:val="9"/><w:rPr><w:b/><w:bCs/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>' +
        '<w:style w:type="character" w:customStyle="1" w:styleId="Code"><w:name w:val="Code"/><w:basedOn w:val="DefaultParagraphFont"/><w:rPr><w:b/><w:bCs/><w:color w:val="C00000"/></w:rPr></w:style>',
);

const DOCX = storedDocx(
    documentXml(
        '<w:p><w:r><w:t xml:space="preserve">Read the small print</w:t></w:r></w:p>' +
            '<w:p><w:r><w:t xml:space="preserve">Call </w:t></w:r>' +
            '<w:r><w:rPr><w:rStyle w:val="Code"/></w:rPr><w:t>main</w:t></w:r></w:p>',
    ),
    STYLES,
);
const MIME = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const INPUT = 'textarea[data-nge-hidden-input]';

const trigger = (page: Page) => page.locator('.nge-styles__trigger');
const row = (page: Page, id: string) => page.locator(`[data-nge-character-style="${id}"]`);
const pressed = (page: Page, name: string) =>
    page.locator(`button[aria-label="${name}"]`).first().getAttribute('aria-pressed');

async function openText(page: Page, docx: Uint8Array, text: string): Promise<void> {
    await openFile(page, { name: 'character-styles.docx', mimeType: MIME, buffer: Buffer.from(docx) });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain(text);
}

async function open(page: Page): Promise<void> {
    await boot(page);
    await openText(page, DOCX, 'small print');
}

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

/** Choose the character style `id` in the style menu. */
async function choose(page: Page, id: string): Promise<void> {
    await trigger(page).click();
    await row(page, id).click();
    await settle(page);
}

interface Saved {
    /** `[character style, text, other run properties]` of every run. */
    runs: Array<[string | null, string, string]>;
    document: string;
    styles: string;
}

/** File -> Save, and the runs of the saved package. */
async function save(page: Page): Promise<Saved> {
    const bytes = await saveFile(page);
    const document = readZipEntry(bytes, 'word/document.xml');
    const runs = [...document.matchAll(/<w:r(?: [^>]*)?>(.*?)<\/w:r>/gs)].map(
        ([, run = '']): [string | null, string, string] => [
            /<w:rStyle w:val="([^"]*)"/.exec(run)?.[1] ?? null,
            [...run.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((m) => m[1]).join(''),
            (/<w:rPr>(.*?)<\/w:rPr>/s.exec(run)?.[1] ?? '').replace(/<w:rStyle [^>]*>/, ''),
        ],
    );
    return { runs, document, styles: readZipEntry(bytes, 'word/styles.xml') };
}

test('the style menu puts the selected words in a character style and takes them out again', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await open(page);
    await press(page, 'Control+Home', 'Control+Shift+ArrowRight');
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Normal');

    await trigger(page).click();
    const group = page.getByRole('group', { name: 'Character styles' });
    /* Word's names in Word's order; the document's own style after them; the
       half of the linked heading is not a row of its own. */
    await expect(group.getByRole('menuitemradio')).toHaveText([
        'Default Paragraph Font',
        'Subtle Emphasis',
        'Emphasis',
        'Intense Emphasis',
        'Strong',
        'Subtle Reference',
        'Intense Reference',
        'Book Title',
        'Code',
    ]);
    const look = (id: string, property: string) =>
        row(page, id)
            .locator('.nge-styles__preview')
            .evaluate((el, p) => getComputedStyle(el).getPropertyValue(p), property);
    expect(await look('Emphasis', 'font-style')).toBe('italic');
    expect(await look('SubtleReference', 'font-variant-caps')).toBe('small-caps');
    expect(await look('Code', 'color')).toBe('rgb(192, 0, 0)');
    await row(page, 'Emphasis').click();
    await settle(page);

    /* The caret and the toolbar show the style and what it gives. */
    await expect(trigger(page)).toHaveAccessibleName('Character style: Emphasis');
    expect(await pressed(page, 'Italic')).toBe('true');
    await page.locator('button[aria-label="Bold"]').first().click();
    await settle(page);

    let saved = await save(page);
    expect(saved.runs[0]).toEqual(['Emphasis', 'Read ', expect.stringContaining('<w:b/>')]);
    expect(saved.runs[0]![2], 'the italic is the style\'s').not.toContain('<w:i');
    expect(saved.runs[1]).toEqual([null, 'the small print', '']);
    expect(saved.styles).toContain('w:styleId="Emphasis"');

    /* Taken out again: the bold set by hand stays. */
    await press(page, 'Control+Home', 'Control+Shift+ArrowRight');
    await choose(page, 'DefaultParagraphFont');
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Normal');
    expect(await pressed(page, 'Italic')).toBe('false');
    saved = await save(page);
    expect(saved.runs[0]).toEqual([null, 'Read ', expect.stringContaining('<w:b/>')]);

    /* One step each. */
    await press(page, 'Control+z');
    expect((await save(page)).runs[0]![0]).toBe('Emphasis');
    await press(page, 'Control+z', 'Control+z');
    expect((await save(page)).runs[0]).toEqual([null, 'Read the small print', '']);
});

test('a caret types in the chosen style; the keyboard reaches it', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page);
    await press(page, 'Control+Home', 'End');
    await trigger(page).focus();
    await page.keyboard.press('Enter');
    /* From the paragraph style in force down to the character styles. */
    for (let i = 0; i < 30; i++) {
        if (await row(page, 'Strong').evaluate((el) => el === document.activeElement)) break;
        await page.keyboard.press('ArrowDown');
    }
    await expect(row(page, 'Strong')).toBeFocused();
    await page.keyboard.press('Enter');
    await expect(page.locator('.nge-styles__menu')).toHaveCount(0);
    await expect(trigger(page)).toHaveAccessibleName('Character style: Strong');

    /* The click on the menu row and the typing in one burst: the style is
       armed by the time the letters reach the engine. */
    await page.locator(INPUT).focus();
    await burst(page, ['!', '!']);
    await trigger(page).click();
    await burst(page, [{ click: '[data-nge-character-style="DefaultParagraphFont"]' }, ' ', 'o', 'k']);
    await settle(page);
    const { runs } = await save(page);
    expect(runs.slice(0, 3)).toEqual([
        [null, 'Read the small print', ''],
        ['Strong', '!!', ''],
        [null, ' ok', ''],
    ]);
});

test('Heading 1 on a few words formats those words through its character half', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page);
    await press(page, 'Control+Home', 'Control+Shift+ArrowRight');
    await trigger(page).click();
    await page.locator('[data-nge-style="Heading1"]').click();
    await settle(page);
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Heading 1');
    expect(await pressed(page, 'Bold')).toBe('true');
    const { runs, document } = await save(page);
    expect(runs.slice(0, 2)).toEqual([
        ['Heading1Char', 'Read ', ''],
        [null, 'the small print', ''],
    ]);
    expect(document, 'the paragraph keeps its style').not.toContain('<w:pStyle');

    /* And back: Normal on the same words. */
    await press(page, 'Control+Shift+KeyN');
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Normal');
    expect(await pressed(page, 'Bold')).toBe('false');
    expect((await save(page)).document).not.toContain('Heading1Char');
});

test('editing a character style restyles the text in it', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page);
    await press(page, 'Control+End');
    await expect(trigger(page)).toHaveAccessibleName('Character style: Code');
    expect(await pressed(page, 'Italic')).toBe('false');
    await trigger(page).click();
    await expect(row(page, 'Code')).toHaveAttribute('aria-checked', 'true');
    /* The default style is not one to edit. */
    await expect(
        page.getByRole('menuitem', { name: 'More for Default Paragraph Font' }),
    ).toHaveCount(0);
    await (await styleTool(page, 'Code', 'Edit style…')).click();
    const dialog = page.getByRole('dialog', { name: /Edit style — Code/ });
    const latin = (name: string) =>
        dialog.locator(`[data-nge-font-slot="Latin"][data-nge-field="${name}"]`);
    await expect(latin('bold')).toBeChecked();
    /* What the style leaves to the paragraph: an empty box, an undecided mark. */
    await expect(latin('size')).toHaveValue('');
    expect(await latin('italic').evaluate((el: HTMLInputElement) => el.indeterminate)).toBe(true);
    await expect(dialog.getByLabel('Alignment'), 'text has no alignment').toHaveCount(0);
    await latin('italic').click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await press(page, 'Control+End');
    expect(await pressed(page, 'Italic')).toBe('true');

    const saved = await save(page);
    expect(saved.runs.at(-1)).toEqual(['Code', 'main', '']);
    const code = saved.styles.slice(saved.styles.indexOf('w:styleId="Code"'));
    expect(code.slice(0, code.indexOf('</w:style>'))).toMatch(/<w:b\/>.*<w:i\/>.*C00000/s);
});

test('clearing the formatting takes the style too; the Format Painter carries it', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await open(page);
    const inCode = async (): Promise<string[]> =>
        (await save(page)).runs.filter(([id]) => id === 'Code').map(([, text]) => text);

    /* From the word in `Code` onto the first word: by name, nothing direct. */
    await press(page, 'Control+End', 'Control+Shift+ArrowLeft', 'Control+Alt+c');
    await press(page, 'Control+Home', 'Control+Shift+ArrowRight', 'Control+Alt+v');
    await expect(trigger(page)).toHaveAccessibleName('Character style: Code');
    expect((await save(page)).runs[0]).toEqual(['Code', 'Read ', '']);

    await press(page, 'Control+Space');
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Normal');
    expect(await inCode()).toEqual(['main']);

    /* At a caret inside the styled word: only what is typed next. */
    await press(page, 'Control+End', 'ArrowLeft', 'ArrowLeft');
    await expect(trigger(page)).toHaveAccessibleName('Character style: Code');
    await press(page, 'Control+Space');
    await expect(trigger(page)).toHaveAccessibleName('Paragraph style: Normal');
    await burst(page, ['-']);
    expect(await inCode()).toEqual(['ma', 'in']);

    /* The toolbar's button at a caret: the word it stands in (issue #905). The
       style itself stays in the document. */
    const clear = page.locator('button[aria-label="Clear all formatting"]');
    await clear.click();
    await settle(page);
    expect(await inCode()).toEqual(['ma']);
    await press(page, 'Control+a');
    await clear.click();
    await settle(page);
    expect(await inCode()).toEqual([]);
    expect((await save(page)).styles).toContain('w:styleId="Code"');
});

test('a copy keeps its character styles, in another document too', async ({
    page,
    context,
}) => {
    test.setTimeout(60_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await open(page);
    await press(page, 'Control+Home', 'Control+Shift+ArrowRight');
    await choose(page, 'Emphasis');
    await press(page, 'Control+a');
    const clip = await copied(page, () => press(page, 'Control+c'));
    expect(clip['text/html']).toContain('small print');
    const texts = async () => (await documentText(page)).match(/main/g)?.length ?? 0;

    await press(page, 'Control+End', 'Enter', 'Control+v');
    await expect.poll(texts).toBe(2);
    const runs: Saved['runs'] = [
        ['Emphasis', 'Read ', ''],
        [null, 'the small print', ''],
        [null, 'Call ', ''],
        ['Code', 'main', ''],
    ];
    expect((await save(page)).runs).toEqual([...runs, ...runs]);

    /* Another document has Word's Emphasis, not the first one's Code: the style
       comes along with its text (issue #1301). */
    await openText(
        page,
        storedDocx(documentXml('<w:p><w:r><w:t xml:space="preserve">Other </w:t></w:r></w:p>')),
        'Other',
    );
    await press(page, 'Control+End', 'Control+v');
    await expect.poll(texts).toBe(1);
    const other = await save(page);
    expect(other.runs).toEqual([[null, 'Other ', ''], ...runs]);
    expect(other.styles).toContain('w:styleId="Emphasis"');
    const code = other.styles.slice(other.styles.indexOf('w:styleId="Code"'));
    expect(code.slice(0, code.indexOf('</w:style>'))).toMatch(/<w:b\/>.*C00000/s);
});
