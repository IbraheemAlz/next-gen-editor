import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, burst, ribbonTool, settle, styleTool } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';

/* Issue #430 — the Font dialog over words that do not agree, a style changed
 * for one script, and the font list after a save and reopen. All of it with
 * the mouse and the keyboard; what the document holds is read from the saved
 * file. */

const run = (rpr: string, text: string) =>
    `<w:r><w:rPr>${rpr}</w:rPr><w:t xml:space="preserve">${text}</w:t></w:r>`;
const BODY =
    `<w:p>${run('<w:sz w:val="24"/><w:szCs w:val="32"/>', 'small ')}` +
    `${run('<w:b/><w:sz w:val="40"/><w:szCs w:val="32"/>', 'large')}</w:p>`;
const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:uiPriority w:val="9"/><w:qFormat/><w:rPr><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>',
);
const MIME = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const INPUT = 'textarea[data-nge-hidden-input]';

async function open(page: Page, body = BODY): Promise<void> {
    await boot(page);
    const buffer = Buffer.from(storedDocx(documentXml(body), STYLES));
    await openFile(page, { name: 'two-words.docx', mimeType: MIME, buffer });
}

async function press(page: Page, ...keys: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
}

const field = (page: Page, slot: 'Latin' | 'ComplexScript', name: string): Locator =>
    page.locator(`.nge-font-dialog [data-nge-font-slot="${slot}"][data-nge-field="${name}"]`);
const undecided = (box: Locator) =>
    box.evaluate((el) => (el as HTMLInputElement).indeterminate);

async function fontDialog(page: Page): Promise<void> {
    await (await ribbonTool(page, 'Home', /^Font dialog/)).click();
    await expect(page.locator('.nge-font-dialog')).toBeVisible();
}

async function applyDialog(page: Page): Promise<void> {
    await page.locator('.nge-dialog__footer button', { hasText: 'Apply' }).click();
    await expect(page.locator('.nge-dialog__footer')).toHaveCount(0);
    await settle(page);
}

const documentPart = async (page: Page) => readZipEntry(await saveFile(page), 'word/document.xml');
/** The run properties of `text` in the saved document. */
const formatOf = (xml: string, text: string) =>
    new RegExp(`<w:rPr>((?:(?!</w:rPr>).)*)</w:rPr><w:t[^>]*>${text}`).exec(xml)?.[1] ?? '';

test('the Font dialog shows what the selected words agree on and leaves the rest alone', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await open(page);
    const opened = await documentPart(page);
    await press(page, 'Control+a');
    await fontDialog(page);

    /* The sizes and the weight of the Latin text differ, nothing else does. */
    await expect(field(page, 'Latin', 'size')).toHaveValue('');
    expect(await undecided(field(page, 'Latin', 'bold'))).toBe(true);
    expect(await undecided(field(page, 'Latin', 'italic'))).toBe(false);
    await expect(field(page, 'Latin', 'family')).not.toHaveValue('');
    await expect(field(page, 'ComplexScript', 'size')).toHaveValue('16');
    expect(await undecided(field(page, 'ComplexScript', 'bold'))).toBe(false);

    /* Applied as it is, it changes nothing. */
    await applyDialog(page);
    expect(await documentPart(page)).toBe(opened);

    /* A click on the undecided mark makes all of it bold, no size changes. */
    await press(page, 'Control+a');
    await fontDialog(page);
    await field(page, 'Latin', 'bold').click();
    await expect(field(page, 'Latin', 'bold')).toBeChecked();
    await applyDialog(page);
    let xml = await documentPart(page);
    expect(formatOf(xml, 'small ')).toBe('<w:b/><w:sz w:val="24"/><w:szCs w:val="32"/>');
    expect(formatOf(xml, 'large')).toBe('<w:b/><w:sz w:val="40"/><w:szCs w:val="32"/>');

    /* The first word's own size is a choice like any other. */
    await press(page, 'Control+a');
    await fontDialog(page);
    expect(await undecided(field(page, 'Latin', 'bold'))).toBe(false);
    await field(page, 'Latin', 'size').fill('12');
    await applyDialog(page);
    xml = await documentPart(page);
    expect(formatOf(xml, 'small ')).toBe('<w:b/><w:sz w:val="24"/><w:szCs w:val="32"/>');
    expect(formatOf(xml, 'large')).toBe('<w:b/><w:sz w:val="24"/><w:szCs w:val="32"/>');

    /* One step each. */
    await press(page, 'Control+z', 'Control+z');
    expect(await documentPart(page)).toBe(opened);
});

/* Issue #1344 */
test('words with a scale, a spacing and a position of their own are made normal with the rest', async ({
    page,
}) => {
    test.setTimeout(60_000);
    const spaced = run('<w:spacing w:val="60"/><w:w w:val="150"/><w:position w:val="6"/>', 'spaced');
    await open(page, `<w:p>${run('', 'plain ')}${spaced}</w:p>`);
    const opened = await documentPart(page);
    const box = (name: string) => page.locator(`.nge-font-dialog [data-nge-field="${name}"]`);

    await press(page, 'Control+a');
    await fontDialog(page);
    for (const name of ['scale', 'spacing', 'position']) {
        await expect(box(name), name).toHaveValue('');
    }
    await applyDialog(page);
    expect(await documentPart(page), 'nothing was said').toBe(opened);

    /* What the first word shows already is a choice for all of them. */
    await press(page, 'Control+a');
    await fontDialog(page);
    await box('scale').fill('100');
    await box('spacing').selectOption('Normal');
    await box('position').selectOption('Normal');
    await applyDialog(page);
    const xml = await documentPart(page);
    expect(xml).toContain('spaced');
    expect(xml).not.toMatch(/<w:(?:spacing|w|position) /);

    await press(page, 'Control+z');
    expect(await documentPart(page)).toBe(opened);
});

/* Issue #1345 */
test('a size for Latin text and one for complex scripts are one step to undo', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page);
    const opened = await documentPart(page);
    await press(page, 'Control+a');
    await fontDialog(page);
    await field(page, 'Latin', 'size').fill('20');
    await field(page, 'ComplexScript', 'size').fill('22');
    await applyDialog(page);
    const xml = await documentPart(page);
    expect(formatOf(xml, 'small ')).toBe('<w:sz w:val="40"/><w:szCs w:val="44"/>');
    expect(formatOf(xml, 'large')).toBe('<w:b/><w:sz w:val="40"/><w:szCs w:val="44"/>');

    await press(page, 'Control+z');
    expect(await documentPart(page)).toBe(opened);
});

test('a style gets another size for the complex scripts alone', async ({ page }) => {
    test.setTimeout(60_000);
    await open(page);
    await (await styleTool(page, 'Heading 1', 'Edit style…')).click();
    const complex = (name: string) =>
        page.locator(`.nge-dialog [data-nge-font-slot="ComplexScript"][data-nge-field="${name}"]`);
    await expect(complex('size')).toHaveValue('16');
    await complex('size').fill('22');
    await complex('italic').click();
    await applyDialog(page);

    const heading = /<w:style [^>]*w:styleId="Heading1".*?<\/w:style>/s;
    const styles = readZipEntry(await saveFile(page), 'word/styles.xml');
    const rpr = /<w:rPr>(.*)<\/w:rPr>/s.exec(heading.exec(styles)?.[0] ?? '')?.[1];
    expect(rpr).toBe('<w:iCs/><w:sz w:val="32"/><w:szCs w:val="44"/>');
});

test('every font of the list is the same entry after a save and reopen', async ({ page }) => {
    test.setTimeout(120_000);
    await boot(page);
    const list = page.locator('select.nge-font__family');
    /* The last row is no font: it opens the box for one's own (#1307). */
    const fonts = await list
        .locator('option:not([disabled], [value="+"])')
        .evaluateAll((all) => all.map((el) => (el as HTMLOptionElement).value));
    expect(fonts.length).toBeGreaterThan(8);

    await press(page, 'Control+a', 'Delete');
    for (const id of fonts) {
        await list.selectOption(id);
        await expect(list).toBeEnabled();
        await burst(page, [`${id.replaceAll('-', '')} `]);
        await settle(page);
    }
    const shown = async () => {
        await press(page, 'Control+Home', 'ArrowRight');
        const seen = [await list.inputValue()];
        for (const _ of fonts.slice(1)) {
            await press(page, 'Control+ArrowRight', 'ArrowRight');
            seen.push(await list.inputValue());
        }
        return seen;
    };
    expect(await shown()).toEqual(fonts);

    const buffer = await saveFile(page);
    await boot(page);
    await openFile(page, { name: 'fonts.docx', mimeType: MIME, buffer });
    expect(await shown()).toEqual(fonts);
});
