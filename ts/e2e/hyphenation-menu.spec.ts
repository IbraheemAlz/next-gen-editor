import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { boot, ribbonTool, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { saveFile } from './helpers/files';
import { setTracking } from './helpers/review';
import { block, caretRectAt, caretRectsAt, client, openDocx } from './helpers/tables';

/* Issue #1215 — Layout > Hyphenation switches a document's own setting
 * (`<w:autoHyphenation>`), which was only ever read from a file.
 *
 * The file has five justified paragraphs: English; English that is never
 * hyphenated; capitals; Arabic; French, which we have no patterns for. Real UI:
 * File > Open, the menu by mouse and by keyboard, Undo, File > Save. Evidence:
 * the lines of each paragraph, and the saved `settings.xml`. */

test.use({ viewport: { width: 1280, height: 1000 } });

const fixture = (name: string): Uint8Array =>
    new Uint8Array(
        readFileSync(new URL(`../../crates/format-docx/tests/fixtures/${name}`, import.meta.url)),
    );

/** How wide every line of every paragraph is, in whole px: what a selection of
 *  the whole document lays over them. */
async function lineWidths(page: Page): Promise<number[][]> {
    const paragraphs = await page.locator('.a11y-mirror > p').count();
    const starts = await caretRectsAt(
        page,
        Array.from({ length: paragraphs }, (_, i) => ({ steps: block(i) })),
    );
    const tops = await Promise.all(starts.map(async (r) => (await client(page, r.x, r.y)).y));
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await settle(page);
    const lines = await page.locator('.selection-rect').evaluateAll((els) =>
        els.map((el) => el.getBoundingClientRect()).map((r) => ({ y: r.top, h: r.height, w: r.width })),
    );
    return tops.map((top, i) => {
        const end = tops[i + 1] ?? Infinity;
        const own = lines.filter(({ y, h }) => y + h / 2 > top && y + h / 2 < end);
        return own.sort((a, b) => a.y - b.y).map(({ w }) => Math.round(w));
    });
}

const entry = (page: Page, name: 'None' | 'Automatic') =>
    page.getByRole('menuitemradio', { name, exact: true });

async function chosen(page: Page): Promise<string | null> {
    await (await ribbonTool(page, 'Layout', 'Hyphenation')).click();
    const name = await page.locator('[role="menuitemradio"][aria-checked="true"]').textContent();
    await page.keyboard.press('Escape');
    return name;
}

async function clickFirst(page: Page): Promise<void> {
    const at = await caretRectAt(page, block(0), 3);
    const { x, y } = await client(page, at.x, at.y + at.h / 2);
    await page.mouse.click(x, y);
    await settle(page);
}

const settingsXml = async (page: Page): Promise<string> =>
    readZipEntry(new Uint8Array(await saveFile(page)), 'word/settings.xml');

test('Automatic divides the English words, None and Undo take it back (#1215)', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'hyphenation_on.docx', fixture('hyphenation_on.docx'));
    const automatic = await lineWidths(page);
    await openDocx(page, 'hyphenation_off.docx', fixture('hyphenation_off.docx'));
    const whole = await lineWidths(page);
    expect(whole[0]).toEqual(whole[1]);
    expect(whole[0]).not.toEqual(automatic[0]);
    await clickFirst(page);
    expect(await chosen(page)).toBe('None');

    await (await ribbonTool(page, 'Layout', 'Hyphenation')).click();
    await entry(page, 'Automatic').click();
    await settle(page);
    const now = await lineWidths(page);
    expect(now).toEqual(automatic);
    /* The paragraph that says no, the capitals, the Arabic and the French. */
    expect(now.slice(1)).toEqual(whole.slice(1));
    expect(await chosen(page)).toBe('Automatic');
    expect(await settingsXml(page)).toContain('<w:autoHyphenation/>');

    await page.getByRole('button', { name: 'Undo', exact: true }).click();
    await settle(page);
    expect(await lineWidths(page)).toEqual(whole);
    expect(await chosen(page)).toBe('None');
    expect(await settingsXml(page)).not.toContain('autoHyphenation');
});

test('by the keyboard, saved, opened again, and one paragraph left out (#1215)', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'hyphenation_off.docx', fixture('hyphenation_off.docx'));
    const whole = await lineWidths(page);
    await clickFirst(page);
    /* It is no change of the text: Track Changes leaves it alone. */
    await setTracking(page, true);
    await (await ribbonTool(page, 'Layout', 'Hyphenation')).focus();
    await page.keyboard.press('Enter');
    await expect(entry(page, 'None')).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    await expect(page.getByRole('menu')).toHaveCount(0);
    /* The box behind "…" goes a moment later: until then Escape closes that. */
    await expect(page.locator('.nge-ribbon__group[data-open]')).toHaveCount(0);
    await page.keyboard.press('Escape');
    await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    await settle(page);
    await setTracking(page, false);

    const saved = new Uint8Array(await saveFile(page));
    await openDocx(page, 'again.docx', saved);
    expect(await chosen(page)).toBe('Automatic');
    expect((await lineWidths(page))[0]).not.toEqual(whole[0]);

    await clickFirst(page);
    await (await ribbonTool(page, 'Home', 'Paragraph options…')).click();
    const dialog = page.getByRole('dialog', { name: 'Paragraph', exact: true });
    await dialog.getByLabel("Don't hyphenate").check();
    await dialog.getByRole('button', { name: 'OK' }).click();
    await expect(dialog).toHaveCount(0);
    await settle(page);
    expect(await lineWidths(page)).toEqual(whole);
});
