import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, documentText, ribbonTool, settle } from './helpers/editor';
import { caretBox, pixels } from './helpers/images';
import { readZipEntry } from './helpers/docx';

/* Issues #630 and #432, through the REAL UI.
 *
 * #630 — a paragraph style that carries a `<w:numPr>` (here `Heading1`,
 * numbered "1." through `numId` 1) makes the paragraph a list item the
 * moment it is applied from the styles dropdown. Before the fix the
 * engine re-cascaded the style's properties but never the list binding:
 * no marker until the document was saved and re-opened. The evidence:
 * the caret (a DOM overlay, valid under headless Chrome) at the start of
 * the paragraph moves to the numbering level's text position (0.5 in),
 * and the worker-side pixel read-back finds the marker's ink in the
 * hanging gap in front of it; the saved `document.xml` names the style
 * only (no direct `<w:numPr>`); File -> Save, File -> Open of the very
 * bytes, and the same caret x and marker come back.
 *
 * #432 — a bottom border set through the paragraph border dialog is the
 * paragraph's own direct formatting: applying a style from the dropdown
 * afterwards keeps it (it used to rebuild the borders from the style chain
 * and drop them), File -> Save writes it, and the re-opened document shows
 * it. The evidence: the toolbar's Borders button state (the engine's
 * read-back) and the page's opaque ink (`probePageInk`, worker-side).
 *
 * Fixture: `crates/format-docx/tests/fixtures/list_style_numbering.docx`
 * (`format_docx::test_fixtures::list_style_numbering_docx`): "Introduction",
 * a `Heading1` "Chapter one", a bullet with its own `<w:numPr>`, a
 * `ListBullet` paragraph, "Plain body text", a `Boxed` paragraph. */

const FIXTURE = fileURLToPath(
    new URL('../../crates/format-docx/tests/fixtures/list_style_numbering.docx', import.meta.url),
);
const DOCX = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
const INPUT = 'textarea[data-nge-hidden-input]';

type Probe = { __engineClient: { probePageInk(): Promise<Record<number, number>> } };

async function open(page: Page, name: string, buffer: Buffer): Promise<void> {
    await page.locator('.nge-fm input[type="file"]').setInputFiles({ name, mimeType: DOCX, buffer });
    await expect.poll(() => documentText(page), { timeout: 15_000 }).toContain('Boxed paragraph');
    await expect(page.locator('.a11y-mirror p')).toHaveCount(6);
}

/** File -> Save; resolves with the downloaded bytes. */
async function save(page: Page): Promise<Buffer> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    return readFileSync(await (await download).path());
}

/** The caret to the start of the document, through the hidden textarea. */
async function home(page: Page): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
}

async function applyStyle(page: Page, label: string): Promise<void> {
    await page.locator('.nge-styles__trigger').click();
    await page.getByRole('menuitemradio', { name: label }).click();
    await settle(page);
}

/** The caret's box in page-0 CSS px. */
async function caret(page: Page): Promise<{ x: number; y: number; h: number }> {
    const box = await caretBox(page);
    if (!box) throw new Error('no caret on page 0');
    return box;
}

/** Whether page 0 holds ink (a dark pixel) in the CSS-px strip
 *  `[x0, x1) x [y, y + h)` — sampled every 1.5 CSS px. */
async function inkIn(page: Page, x0: number, x1: number, y: number, h: number): Promise<boolean> {
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const points: Array<{ x: number; y: number }> = [];
    for (let x = x0; x < x1; x += 1.5) {
        for (let yy = y; yy < y + h; yy += 1.5) {
            points.push({ x: Math.round(x * dpr), y: Math.round(yy * dpr) });
        }
    }
    const px = await pixels(page, points);
    return px.some((p) => p !== null && p[3] > 0 && p[0] + p[1] + p[2] < 3 * 160);
}

async function ink(page: Page): Promise<number> {
    await settle(page);
    return (await page.evaluate(() => (window as unknown as Probe).__engineClient.probePageInk()))[0] ?? 0;
}

test('a list style applied from the styles dropdown shows its marker at once (#630)', async ({
    page,
}) => {
    test.setTimeout(90_000);
    await boot(page);
    await open(page, 'list_style_numbering.docx', readFileSync(FIXTURE));

    await home(page);
    const before = await caret(page);
    /* Nothing in front of "Introduction" yet. */
    expect(await inkIn(page, before.x - 30, before.x - 2, before.y, before.h)).toBe(false);

    await applyStyle(page, 'Heading 1');
    await expect(page.locator('.nge-styles__trigger')).toContainText('Heading 1');
    await home(page);
    const after = await caret(page);
    const shift = after.x - before.x;
    expect(shift, 'the text moved to the numbering level (0.5 in)').toBeGreaterThan(20);
    expect(
        await inkIn(page, before.x, after.x - 3, after.y, after.h),
        'the "1." marker is painted in the hanging gap',
    ).toBe(true);

    const saved = await save(page);
    const xml = readZipEntry(saved, 'word/document.xml');
    const intro = xml.slice(0, xml.indexOf('Introduction'));
    const para = intro.slice(intro.lastIndexOf('<w:p'));
    expect(para, 'the paragraph names the style').toContain('<w:pStyle w:val="Heading1"/>');
    expect(para, 'the list stays the style\'s (no direct numPr)').not.toContain('<w:numPr>');

    await open(page, 'reopened.docx', saved);
    await home(page);
    const reopened = await caret(page);
    expect(Math.abs(reopened.x - after.x), `caret x ${after.x} vs ${reopened.x}`).toBeLessThan(0.5);
    expect(await inkIn(page, before.x, reopened.x - 3, reopened.y, reopened.h)).toBe(true);
});

test('a border set in the border dialog survives a restyle and a save (#432)', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await open(page, 'list_style_numbering.docx', readFileSync(FIXTURE));
    const borders = await ribbonTool(page, 'Home', 'Paragraph borders');

    /* Into "Plain body text": the last paragraph, then one line up. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('ArrowUp');
    await settle(page);
    await expect(borders).toHaveAttribute('aria-pressed', 'false');
    const plain = await ink(page);

    await borders.click();
    const dialog = page.getByRole('dialog', { name: 'Paragraph Borders' });
    await dialog.getByRole('button', { name: 'Bottom border' }).click();
    await dialog.getByRole('button', { name: 'Apply' }).click();
    await expect(dialog).toHaveCount(0);
    await expect(borders).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(() => ink(page)).toBeGreaterThan(plain);
    const bordered = await ink(page);

    /* A restyle from the dropdown re-cascades the paragraph: the border
       is its own, so it stays (it used to vanish here). */
    await applyStyle(page, 'Normal');
    await expect(borders).toHaveAttribute('aria-pressed', 'true');
    expect(await ink(page)).toBe(bordered);

    const saved = await save(page);
    expect(readZipEntry(saved, 'word/document.xml')).toContain('<w:pBdr><w:bottom w:val="single"');

    await open(page, 'reopened.docx', saved);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('ArrowUp');
    await settle(page);
    await expect(borders).toHaveAttribute('aria-pressed', 'true');
    await expect.poll(() => ink(page), { timeout: 10_000 }).toBe(bordered);
});
