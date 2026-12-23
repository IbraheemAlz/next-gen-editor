import { test, expect, type Page } from '@playwright/test';
import { fileURLToPath } from 'node:url';
import { boot, burst, documentText, settle } from './helpers/editor';
import { pdfPagePieces } from './helpers/pdf-text';
import {
    answerWith,
    heldSent,
    holdReplies,
    printedPdf,
    prints,
    recordPrints,
    releaseReplies,
} from './helpers/print';

/* Issue #849 - File > Print and Ctrl+P print the DOCUMENT: the PDF the
 * exporter makes (every page, also those the lazy layout has not reached),
 * loaded in a hidden frame which is asked to print itself. The web page's own
 * `print()` is never called, whatever happens to the export. */

const PERF_50P = fileURLToPath(new URL('../../tests/perf/50p.docx', import.meta.url));

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const CTRL_P = { key: 'p', code: 'KeyP', ctrl: true } as const;

async function openFile(page: Page, path: string): Promise<void> {
    await page.locator('.nge-fm input[type="file"]').setInputFiles(path);
    await settle(page);
    await input(page).focus();
}

async function filePrint(page: Page): Promise<void> {
    await page.getByRole('button', { name: 'File' }).click();
    await page.getByRole('menuitem', { name: /^Print/ }).click();
}

/** Whether the browser would still act on Ctrl+P itself. */
async function watchDefault(page: Page): Promise<() => Promise<boolean[]>> {
    await page.evaluate(() => {
        const seen: boolean[] = [];
        (window as any).__ctrlP = seen;
        window.addEventListener('keydown', (e) => {
            if (e.key.toLowerCase() === 'p' && (e.ctrlKey || e.metaKey)) seen.push(e.defaultPrevented);
        });
    });
    return () => page.evaluate(() => (window as any).__ctrlP as boolean[]);
}

test('Ctrl+P prints every page of a long document from a PDF, not the web page', async ({ page }) => {
    test.setTimeout(90_000);
    await recordPrints(page);
    await boot(page);
    await openFile(page, PERF_50P);
    /* Only the top of the document is laid out: "Page 1 of 4+". */
    await expect(page.getByRole('button', { name: /^Page 1 of at least \d+\./ })).toBeVisible();
    const prevented = await watchDefault(page);

    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => prints(page), { timeout: 60_000 }).toEqual({ page: 0, frames: 1 });
    expect(await prevented(), 'the browser must not print the page itself').toEqual([true]);

    const pdf = await printedPdf(page);
    expect(pdf.type).toBe('application/pdf');
    const pages = pdfPagePieces(pdf.bytes);

    /* The editor's own count, once it had to lay everything out. */
    await page.getByRole('button', { name: /Go to page$/ }).click();
    await page.getByRole('textbox', { name: 'Page' }).fill('9999');
    await page.keyboard.press('Enter');
    const refusal = page.locator('.nge-page-box__message');
    await expect(refusal).toHaveText(/^This document has \d+ pages\.$/, { timeout: 60_000 });
    const total = Number(/\d+/.exec(await refusal.innerText())![0]);
    expect(total).toBeGreaterThan(40);
    expect(pages).toHaveLength(total);
    expect(pages.at(-1)!.join('').trim(), 'the last page has its text').not.toBe('');
});

test('File > Print does the same, and keeps the focus in the document', async ({ page }) => {
    await recordPrints(page);
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Print me');
    await filePrint(page);
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    const [first] = pdfPagePieces((await printedPdf(page)).bytes);
    expect(first!.join('')).toContain('Print me');
    /* The document still has the focus: the next key goes into it. */
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('Print me!');
    /* A quick print is not announced. */
    await expect(page.locator('.nge-fm__print')).toHaveText('');
});

test('the frame goes when the dialog is closed, and its PDF with it', async ({ page }) => {
    await recordPrints(page);
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    const frame = page.locator('iframe.nge-print-frame');
    await expect(frame).toHaveCount(1);
    await expect(frame).toHaveAttribute('aria-hidden', 'true');
    /* It takes no room and is no tab stop. */
    expect(await frame.evaluate((f: HTMLIFrameElement) => [f.tabIndex, f.inert])).toEqual([-1, true]);
    const gone = await frame.evaluate((f: HTMLIFrameElement) =>
        fetch(f.src).then(
            () => false,
            () => true,
        ),
    );
    expect(gone, 'the blob URL is revoked').toBe(true);
    /* What the browser does around its dialog. */
    await page.evaluate(() => {
        window.dispatchEvent(new Event('blur'));
        window.dispatchEvent(new Event('focus'));
    });
    await expect(frame).toHaveCount(0);
});

test('typing goes on while the PDF is made; a second Ctrl+P meanwhile does nothing', async ({
    page,
}) => {
    await recordPrints(page);
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('Before');
    await settle(page);
    await holdReplies(page, 'EXPORT_PDF');

    /* One synchronous burst: the text is typed before any reply can land. */
    await burst(page, [CTRL_P, CTRL_P, ' and after']);
    await settle(page);
    await expect(page.locator('.a11y-mirror')).toContainText('Before and after');
    await expect(page.locator('.nge-fm__print')).toHaveText('Preparing the document for printing…');
    await page.keyboard.press('ControlOrMeta+p');
    await page.keyboard.type('!');
    expect(await documentText(page)).toBe('Before and after!');
    expect(await prints(page)).toEqual({ page: 0, frames: 0 });

    await releaseReplies(page);
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    expect(await heldSent(page), 'one export for three presses').toBe(1);
    await expect(page.locator('.nge-fm__print')).toHaveText('');
    /* What was on the page when Print was asked for. */
    const [first] = pdfPagePieces((await printedPdf(page)).bytes);
    expect(first!.join('').trim()).toBe('Before');

    /* The next one prints again. */
    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => heldSent(page)).toBe(2);
    await releaseReplies(page);
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 2 });
});

test('a failed export says why, once, and never prints the page', async ({ page }) => {
    await recordPrints(page);
    await boot(page);
    await input(page).focus();
    const prevented = await watchDefault(page);
    await answerWith(page, 'EXPORT_PDF', {
        type: 'ERROR',
        message: 'ExportPdf: there is no room for the fonts',
        kind: 'Internal',
        command: 'EXPORT_PDF',
    });
    await page.keyboard.press('ControlOrMeta+p');
    await expect(page.getByRole('alert').filter({ hasText: 'printed' })).toHaveText(
        'The document could not be printed: there is no room for the fonts',
    );
    await expect(page.getByText('there is no room for the fonts')).toHaveCount(1);
    expect(await prevented()).toEqual([true]);
    expect(await prints(page)).toEqual({ page: 0, frames: 0 });
    await expect(page.locator('iframe')).toHaveCount(0);
});

test('Ctrl+P from a toolbar field prints the document too', async ({ page }) => {
    await recordPrints(page);
    await boot(page);
    await page.getByLabel('Font size (pt)').focus();
    const prevented = await watchDefault(page);
    await page.keyboard.press('ControlOrMeta+p');
    await expect.poll(() => prints(page)).toEqual({ page: 0, frames: 1 });
    expect(await prevented()).toEqual([true]);
});

test('a browser that will not print a frame gets the PDF in a tab, or a button for it', async ({
    page,
    context,
}) => {
    await recordPrints(page);
    await boot(page);
    await input(page).focus();
    await page.evaluate(() => {
        window.__prints.frame = 'throw';
    });
    const opened = context.waitForEvent('page');
    await page.keyboard.press('ControlOrMeta+p');
    const tab = await opened;
    expect(tab.url()).toMatch(/^blob:http/);
    await expect(page.locator('iframe')).toHaveCount(0);
    await tab.close();

    /* A blocked tab waits for a click, which the browser lets through. */
    await page.evaluate(() => {
        const open = window.open.bind(window);
        window.open = () => {
            window.open = open;
            return null;
        };
    });
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+p');
    const notice = page.locator('.nge-fm__print');
    await expect(notice).toContainText('The browser blocked the tab');
    const second = context.waitForEvent('page');
    await notice.getByRole('button', { name: 'Open it' }).click();
    expect((await second).url()).toMatch(/^blob:http/);
    await expect(notice).toHaveText('');
    expect((await prints(page)).page).toBe(0);
});

test('the browser\'s own "print this page" says where Print is', async ({ page }) => {
    await boot(page);
    await page.emulateMedia({ media: 'print' });
    await expect(page.locator('#root')).toBeHidden();
    const text = await page.evaluate(() => getComputedStyle(document.body, '::before').content);
    expect(text).toContain('File > Print');
});
