import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { downloaded, openFile } from './helpers/files';
import { caretBox } from './helpers/images';

/* Issue #474 - bold and italic text is set in the family's own bold and italic
 * letters. Their files (`fonts.json` `styles`) come when the text needs them
 * and never at boot; the page and an export are set with them, whichever came
 * first. What a face is and that it fits its family is checked natively
 * (`tools/harness-fonts/tests/style_faces.rs`). */

const INPUT = 'textarea[data-nge-hidden-input]';
const BOLD = 'LiberationSans-Bold.ttf';

/** The bold and italic font files fetched so far. */
function styleFiles(page: Page): string[] {
    const files: string[] = [];
    page.on('request', (r) => {
        const name = /fonts\/([^/?]+-(?:Bold|Italic|BoldItalic)\.ttf)/.exec(r.url())?.[1];
        if (name) files.push(name);
    });
    return files;
}

/** The fonts a PDF embeds, by the id their face has in the engine. */
function embedded(pdf: Buffer): string[] {
    const names = pdf.toString('latin1').matchAll(/\/BaseFont\s*\/[A-Z]{6}\+([^\s/>]+)/g);
    return [...new Set([...names].map((m) => m[1]!))].sort();
}

/** File > Export > PDF. */
async function exportPdf(page: Page): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.getByRole('menuitem', { name: /^Export/ }).click();
    await page.getByRole('menuitem', { name: /^PDF…/ }).click();
    await page.getByRole('menuitem', { name: /PDF\/A-2u/ }).click();
}

/** Setup: an emptied page with the caret in it. */
async function emptyPage(page: Page): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await settle(page);
}

const caretX = async (page: Page): Promise<number> => (await caretBox(page))!.x;

test('Ctrl+B and Ctrl+I bring the letters of the font, each file once and none at boot', async ({
    page,
}) => {
    const files = styleFiles(page);
    await boot(page);
    await emptyPage(page);
    const left = await caretX(page);
    await page.keyboard.type('minimum');
    await settle(page);
    const plain = (await caretX(page)) - left;
    expect(files, 'plain text needs none').toEqual([]);

    await page.keyboard.press('Shift+Home');
    await page.keyboard.press('ControlOrMeta+b');
    await settle(page);
    expect(files).toEqual([BOLD]);
    await page.keyboard.press('End');
    await settle(page);
    /* Bold letters are wider ones: a thickened face kept the old widths. */
    expect((await caretX(page)) - left).toBeGreaterThan(plain + 2);
    /* The tool names the font, not the file that draws it. */
    const family = page.getByRole('combobox', { name: 'Font family' });
    await expect(family).toHaveValue('liberation');

    await page.keyboard.press('Shift+Home');
    await page.keyboard.press('ControlOrMeta+i');
    await settle(page);
    expect(files).toEqual([BOLD, 'LiberationSans-BoldItalic.ttf']);
    await page.keyboard.press('ControlOrMeta+b');
    await settle(page);
    await page.keyboard.press('ControlOrMeta+i');
    await page.keyboard.press('ControlOrMeta+b');
    await settle(page);
    expect(files, 'each file once').toEqual([
        BOLD,
        'LiberationSans-BoldItalic.ttf',
        'LiberationSans-Italic.ttf',
    ]);
    expect(await documentText(page)).toBe('minimum');
});

test('a document brings the files its own fonts need, and no others', async ({ page }) => {
    const files = styleFiles(page);
    await boot(page);
    const run = (fonts: string, looks: string, text: string) =>
        `<w:p><w:r><w:rPr><w:rFonts ${fonts}/>${looks}</w:rPr><w:t>${text}</w:t></w:r></w:p>`;
    await openFile(page, {
        name: 'styles.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(
            storedDocx(
                documentXml(
                    run('w:ascii="Times New Roman" w:hAnsi="Times New Roman"', '<w:b/>', 'Bold') +
                        run('w:ascii="Courier New" w:hAnsi="Courier New"', '<w:i/>', 'Italic') +
                        run('w:cs="Arial"', '<w:bCs/><w:rtl/>', 'مرحبا') +
                        run('w:ascii="Arial" w:hAnsi="Arial"', '', 'Plain'),
                ),
            ),
        ),
    });
    expect([...files].sort()).toEqual([
        'LiberationMono-Italic.ttf',
        'LiberationSerif-Bold.ttf',
        'NotoNaskhArabic-Bold.ttf',
    ]);
    const pdf = await downloaded(page, () => exportPdf(page));
    expect(embedded(pdf.bytes)).toEqual([
        'liberation',
        'liberation-mono:italic',
        'liberation-serif:bold',
        'noto-naskh:bold',
    ]);
});

test('an export waits for the bold letters', async ({ page }) => {
    let send = () => {};
    const held = new Promise<void>((resolve) => (send = resolve));
    await page.route(`**/${BOLD}`, async (route) => {
        await held;
        await route.continue();
    });
    const asked = page.waitForRequest(`**/${BOLD}`);
    await boot(page);
    await emptyPage(page);
    await page.keyboard.press('ControlOrMeta+b');
    await page.keyboard.type('Contract');
    await asked;
    const files: string[] = [];
    page.on('download', (d) => files.push(d.suggestedFilename()));
    await exportPdf(page);
    await expect(
        page.locator('.nge-fm__export').getByText('Waiting for a font this document uses.'),
    ).toBeVisible();
    expect(files).toEqual([]);
    const pdf = await downloaded(page, async () => send());
    expect(embedded(pdf.bytes)).toEqual(['liberation:bold']);
});

test('bold text stays readable when its file cannot be fetched', async ({ page }) => {
    await page.route(`**/${BOLD}`, (route) => route.abort());
    await boot(page);
    await emptyPage(page);
    await page.keyboard.press('ControlOrMeta+b');
    await page.keyboard.type('Contract');
    await settle(page);
    expect(await documentText(page)).toBe('Contract');
    const pdf = await downloaded(page, () => exportPdf(page));
    expect(embedded(pdf.bytes)).toEqual(['liberation']);
});
