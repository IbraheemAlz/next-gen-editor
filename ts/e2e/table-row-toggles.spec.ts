import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';

/* Issues #735 / #736 — a table's row flags and its style id survive a save.
 *
 * #735: `<w:cantSplit w:val="0"/>` and `<w:tblHeader w:val="false"/>` are
 * `CT_OnOff` OFF. The reader took any such element as ON, so (a) the row
 * laid out as a repeating header, and (b) the moment its `<w:trPr>`
 * regenerated — a tracked row change is enough — the save wrote them ON.
 * The saved row now keeps the source's explicit OFF spelling.
 *
 * #736: a regenerated `<w:tblPr>` wrote the style id raw, so an id holding
 * `&` or `"` made the save refuse the whole part and the File menu's Save
 * downloaded nothing. The id is now escaped.
 *
 * Everything under test goes through the REAL UI: the File menu's file
 * input opens the package built in code here, the hidden textarea takes the
 * keys (a cell edit), the toolbar's Track toggle turns review mode on, the
 * table context menu's "Delete row" and "Right-to-left table" items change
 * the row and the table's properties, and the File menu's Save downloads
 * the package. Evidence is the downloaded
 * `word/document.xml`. */

const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';

const OFF_TR_PR = '<w:trPr><w:cantSplit w:val="0"/><w:tblHeader w:val="false"/></w:trPr>';
const STYLE_SOURCE = 'Tab&amp;le&quot;Grid';

const cell = (text: string): string =>
    `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr><w:p><w:r><w:t>${text}</w:t></w:r></w:p></w:tc>`;

/** A three-row table that opens the document (so Ctrl+Home lands in its
 *  first cell) followed by one paragraph. Row 0 says "do not repeat, may
 *  split" explicitly; rows 1 and 2 say nothing. */
function body(style: string | null): string {
    const tblPr = style ? `<w:tblPr><w:tblStyle w:val="${style}"/></w:tblPr>` : '';
    return (
        `<w:tbl>${tblPr}<w:tblGrid><w:gridCol w:w="4000"/></w:tblGrid>` +
        `<w:tr>${OFF_TR_PR}${cell('R0')}</w:tr>` +
        `<w:tr>${cell('R1')}</w:tr>` +
        `<w:tr>${cell('R2')}</w:tr></w:tbl>` +
        '<w:p><w:r><w:t>after</w:t></w:r></w:p><w:sectPr/>'
    );
}

async function open(page: Page, name: string, bytes: Uint8Array): Promise<void> {
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name,
        mimeType: DOCX,
        buffer: Buffer.from(bytes),
    });
}

/** File → Save, the downloaded package's bytes. */
async function saveBytes(page: Page): Promise<Uint8Array> {
    const download = page.waitForEvent('download', { timeout: 20_000 });
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return new Uint8Array(readFileSync(await (await download).path()));
}

/** File → Save, the downloaded package's `word/document.xml`. */
async function saveXml(page: Page): Promise<string> {
    return readZipEntry(await saveBytes(page), 'word/document.xml');
}

/** The first `<w:trPr>…</w:trPr>` of a saved part. */
function firstTrPr(xml: string): string {
    const start = xml.indexOf('<w:trPr>');
    expect(start, xml).toBeGreaterThanOrEqual(0);
    return xml.slice(start, xml.indexOf('</w:trPr>', start) + '</w:trPr>'.length);
}

const rows = (page: Page) => page.locator('table[role="table"] tr[role="row"]');

/** The table context menu, for the cell the caret is in. */
async function openTableMenu(page: Page): Promise<void> {
    await page.evaluate(() => {
        document.body.dispatchEvent(
            new MouseEvent('contextmenu', { clientX: 200, clientY: 200, bubbles: true, cancelable: true }),
        );
    });
}

test('a row that says "do not repeat / may split" keeps both OFF after an edit and a tracked deletion (#735)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await open(page, 'row-toggles.docx', storedDocx(documentXml(body(null))));
    await expect(rows(page)).toHaveCount(3, { timeout: 15_000 });

    /* A cell edit through the keyboard: the row's `<w:trPr>` is untouched
       and replayed as it was written. */
    const input = page.locator('textarea[data-nge-hidden-input]');
    await input.focus();
    await page.keyboard.press('Control+Home');
    await page.keyboard.type('X');
    await expect(rows(page).nth(0)).toContainText('XR0');
    const edited = await saveXml(page);
    expect(edited).toContain('>XR0<');
    expect(firstTrPr(edited)).toBe(OFF_TR_PR);

    /* Review mode on, the caret in the first row, "Delete row" from the
       table menu: the row is recorded as deleted, which regenerates its
       `<w:trPr>` (the model said ON before #735). (A Backspace over a cell
       selection records the cells' text and leaves the rows alone, #618.) */
    const track = page.getByRole('button', { name: 'Track changes', exact: true });
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
    await input.focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    await openTableMenu(page);
    await page.getByRole('menuitem', { name: 'Delete row' }).click();
    await expect
        .poll(async () =>
            page.evaluate(async () => {
                const snap = await (window as any).__engineClient.revisionsSnapshot();
                return snap.some((r: any) => r.row === 0 && r.kind === 'delete');
            }),
        )
        .toBe(true);
    await settle(page);

    const tracked = await saveXml(page);
    const trPr = firstTrPr(tracked);
    expect(trPr).toContain('<w:del ');
    /* The explicit OFF spellings stay — never the bare (ON) elements. */
    expect(trPr).toContain('<w:cantSplit w:val="0"/>');
    expect(trPr).toContain('<w:tblHeader w:val="false"/>');
    expect(trPr).not.toContain('<w:cantSplit/>');
    expect(trPr).not.toContain('<w:tblHeader/>');
});

test('a table style id holding & and " saves when the table properties change (#736)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await open(page, 'style-id.docx', storedDocx(documentXml(body(STYLE_SOURCE))));
    await expect(rows(page)).toHaveCount(3, { timeout: 15_000 });

    /* The caret in the table, then "Right-to-left table" from its context
       menu: the table's `<w:tblPr>` regenerates around the style id. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    await openTableMenu(page);
    const rtl = page.getByRole('menuitemcheckbox', { name: 'Right-to-left table' });
    await rtl.click();

    const saved = await saveBytes(page);
    const xml = readZipEntry(saved, 'word/document.xml');
    expect(xml).toContain(`<w:tblStyle w:val="${STYLE_SOURCE}"/><w:bidiVisual/>`);

    /* The saved file opens again, still a three-row table, and saves with
       the same id. */
    await open(page, 'saved.docx', saved);
    await expect(rows(page)).toHaveCount(3, { timeout: 15_000 });
    await expect(rows(page).nth(0)).toContainText('R0');
    expect(await saveXml(page)).toContain(`<w:tblStyle w:val="${STYLE_SOURCE}"/>`);
});
