import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';
import { DOCX_MIME } from './helpers/tables';

/* Issue #1480 — a file without a styles part (other programs make them) is shown
 * in Calibri, Arabic in Arial, 12 pt; nothing in the file says so. What somebody
 * chooses for its text is written into it, these fonts and this size too, or
 * another program shows its own. */

const CAIRO = '<w:rFonts w:ascii="Cairo" w:hAnsi="Cairo" w:cs="Cairo"/><w:sz w:val="40"/>';
const BODY =
    `<w:p><w:r><w:t xml:space="preserve">Hello </w:t></w:r>` +
    `<w:r><w:rPr>${CAIRO}</w:rPr><w:t>world</w:t></w:r></w:p>` +
    `<w:p><w:pPr><w:bidi/></w:pPr><w:r><w:rPr>${CAIRO}<w:rtl/></w:rPr><w:t>مرحبا</w:t></w:r></w:p>`;

const fonts = (page: Page) => page.getByRole('combobox', { name: 'Font family' });

async function open(page: Page, styles?: string): Promise<void> {
    await boot(page);
    await openFile(page, {
        name: 'plain.docx',
        mimeType: DOCX_MIME,
        buffer: Buffer.from(storedDocx(documentXml(BODY), styles)),
    });
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
}

/** The runs of the file that is saved now: their text and formatting. */
async function savedRuns(page: Page): Promise<Array<[text: string, rpr: string]>> {
    const xml = readZipEntry(await saveFile(page), 'word/document.xml');
    const runs = [...xml.matchAll(/<w:r>(?:<w:rPr>(.*?)<\/w:rPr>)?<w:t[^>]*>([^<]*)<\/w:t><\/w:r>/g)];
    return runs.map(([, rpr, text]) => [text!, rpr ?? '']);
}

test('Calibri, Arial and 12 points chosen in it are in the file', async ({ page }) => {
    await open(page);
    await fonts(page).selectOption({ label: 'Calibri' });
    await settle(page);
    const size = page.getByLabel('Font size (pt)');
    await size.fill('12');
    await size.press('Enter');
    await settle(page);
    const runs = await savedRuns(page);
    expect(runs.map(([text]) => text).join('|')).toBe('Hello |world|مرحبا');
    for (const [text, rpr] of runs) {
        for (const half of ['ascii', 'hAnsi', 'cs']) {
            expect(rpr, `${half} of ${text}`).toContain(`w:${half}="Calibri"`);
        }
        expect(rpr, text).toContain('<w:sz w:val="24"/>');
    }

    await page.keyboard.press('ControlOrMeta+a');
    await fonts(page).selectOption({ label: 'Arial' });
    await settle(page);
    for (const [text, rpr] of await savedRuns(page)) {
        expect(rpr, text).toMatch(/w:ascii="Arial".*w:cs="Arial"|w:cs="Arial".*w:ascii="Arial"/);
    }
});

test('a file whose styles say Calibri is not told again', async ({ page }) => {
    const calibri = '<w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:cs="Calibri"/>';
    await open(
        page,
        stylesXml(`<w:docDefaults><w:rPrDefault><w:rPr>${calibri}</w:rPr></w:rPrDefault></w:docDefaults>`),
    );
    await fonts(page).selectOption({ label: 'Calibri' });
    await settle(page);
    for (const [text, rpr] of await savedRuns(page)) expect(rpr, text).not.toContain('rFonts');
});
