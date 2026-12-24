import { test, expect, type Page } from '@playwright/test';
import { inflateSync } from 'node:zlib';
import { boot, ribbonTool, settle } from './helpers/editor';
import { downloaded } from './helpers/files';
import { printedPdf, prints, recordPrints } from './helpers/print';

/* Issue #937 - the page colour is on the screen and in an exported PDF, but on
 * paper only when the user wants it there: "Print background colors" beside
 * Print, remembered by the browser. Real clicks and keys; the printed PDF is
 * the one the print frame shows. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** What the first page of `pdf` paints. */
function drawing(pdf: Buffer): string {
    const text = pdf.toString('latin1');
    for (const { index } of text.matchAll(/\nstream\n/g)) {
        const from = index + '\nstream\n'.length;
        try {
            const data = inflateSync(pdf.subarray(from, text.indexOf('endstream', from)));
            if (/\bBT\b/.test(data.toString('latin1'))) return data.toString('latin1');
        } catch {
            /* A stream that is no page. */
        }
    }
    throw new Error('no page in this PDF');
}

/** The colour that covers the whole page, and the colours of its text. */
function colours(pdf: Buffer): { page: string | undefined; text: string[] } {
    const page = drawing(pdf);
    const fill = /^([\d.]+ [\d.]+ [\d.]+) rg\n0 0 [\d.]+ [\d.]+ re\nf/m.exec(page);
    const text = [...page.matchAll(/BT\n([\s\S]*?)ET/g)].flatMap(([, block]) =>
        [...block!.matchAll(/^([\d.]+ [\d.]+ [\d.]+) rg$/gm)].map((m) => m[1]!),
    );
    return { page: fill?.[1], text: [...new Set(text)] };
}

const fileMenu = (page: Page) => page.getByRole('button', { name: 'File', exact: true });
const choice = (page: Page) =>
    page.getByRole('menuitemcheckbox', { name: 'Print background colors' });

async function blackPage(page: Page): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Text on a black page');
    await (await ribbonTool(page, 'Layout', 'Page color')).click();
    await page
        .getByRole('menu', { name: 'Page color' })
        .getByRole('menuitemradio', { name: 'Black, Text 1', exact: true })
        .click();
    await settle(page);
}

test('a print is on white paper until the user wants the page colour', async ({ page }) => {
    await recordPrints(page);
    await boot(page);
    await blackPage(page);

    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    /* The text is white on the screen; on white paper it is black. */
    expect(colours((await printedPdf(page, 0)).bytes)).toEqual({ page: undefined, text: ['0 0 0'] });

    /* The choice stands beside Print, and the menu stays open for it. */
    await fileMenu(page).click();
    await expect(choice(page)).toHaveAttribute('aria-checked', 'false');
    await choice(page).click();
    await expect(choice(page)).toHaveAttribute('aria-checked', 'true');
    await page.getByRole('menuitem', { name: /^Print/ }).click();
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 2 });
    expect(colours((await printedPdf(page, 1)).bytes)).toEqual({ page: '0 0 0', text: ['1 1 1'] });

    /* The browser keeps it for the next visit. */
    await page.reload();
    await page.waitForFunction(() => (window as any).__engineReady === true);
    await fileMenu(page).click();
    await expect(choice(page)).toHaveAttribute('aria-checked', 'true');
    await choice(page).click();
    await expect(choice(page)).toHaveAttribute('aria-checked', 'false');
});

test('an exported PDF looks like the screen, whatever a print does', async ({ page }) => {
    await boot(page);
    await blackPage(page);
    await fileMenu(page).click();
    await expect(choice(page)).toHaveAttribute('aria-checked', 'false');
    await page.getByRole('menuitem', { name: 'Export', exact: true }).click();
    await page.getByRole('menuitem', { name: 'PDF…', exact: true }).click();
    const { bytes } = await downloaded(page, () =>
        page
            .locator('.nge-fm__item[data-nge-command="EXPORT_PDF"]', { hasText: 'PDF/A-1b' })
            .click(),
    );
    expect(colours(bytes)).toEqual({ page: '0 0 0', text: ['1 1 1'] });
});
