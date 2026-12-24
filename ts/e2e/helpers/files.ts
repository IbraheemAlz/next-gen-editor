import { readFileSync } from 'node:fs';
import type { Locator, Page } from '@playwright/test';
import { settle } from './editor';
import { replyTo } from './replies';

/* File > New, Open and Save, for every spec: a path or `{ name, mimeType,
 * buffer }` in, the saved package out. */

export type PickedFile = Parameters<Locator['setInputFiles']>[0];

/**
 * File > Open: picks `file` in the menu's own file input and returns when the
 * document on the page is that one, its caret, its mirror and its pages
 * included. A file the engine refuses throws the engine's words.
 *
 * The shell answers a pick in its own time. A spec that went on at once, or
 * that waited for something the old document showed too, acted on the old
 * document whenever the machine was busy (issue #961).
 */
export async function openFile(page: Page, file: PickedFile): Promise<void> {
    const reply = await replyTo(page, ['OPEN_DOCUMENT'], () =>
        page.locator('.nge-fm input[type="file"]').setInputFiles(file),
    );
    if (reply.type === 'ERROR') throw new Error(`File > Open was refused: ${reply.message}`);
    /* The worker sends the caret, the mirror and the paint of the new document
       right behind the answer, before it takes another command. */
    await settle(page);
}

/** File > New: the empty page a user starts on (the tests boot on the demo
 *  line). The document that is open has no unsaved changes. */
export async function newDocument(page: Page): Promise<void> {
    await replyTo(page, ['CLOSE_DOCUMENT'], async () => {
        await page.locator('.nge-fm__trigger').click();
        await page.getByRole('menuitem', { name: /^New/ }).click();
    });
    await settle(page);
}

/** The file `act` makes the browser download, complete. */
export async function downloaded(
    page: Page,
    act: () => Promise<unknown>,
): Promise<{ name: string; bytes: Buffer }> {
    const [file] = await Promise.all([page.waitForEvent('download'), act()]);
    return { name: file.suggestedFilename(), bytes: readFileSync(await file.path()) };
}

/** File > Save: the saved package. */
export async function saveFile(page: Page): Promise<Buffer> {
    const { bytes } = await downloaded(page, async () => {
        await page.locator('.nge-fm__trigger').click();
        await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    });
    return bytes;
}

/** File > Export > `kind` ("Plain Text", "HTML"): the file. */
export async function exportAs(page: Page, kind: string): Promise<Buffer> {
    const { bytes } = await downloaded(page, async () => {
        await page.locator('.nge-fm__trigger').click();
        await page.getByRole('menuitem', { name: 'Export', exact: true }).click();
        await page.getByRole('menuitem', { name: new RegExp(`^${kind}`) }).click();
    });
    return bytes;
}

/** File > Export > PDF, and the names of the fonts in the file. */
export async function pdfFonts(page: Page): Promise<string[]> {
    const { bytes } = await downloaded(page, async () => {
        await page.locator('.nge-fm__trigger').click();
        await page.getByRole('menuitem', { name: 'Export', exact: true }).click();
        await page.getByRole('menuitem', { name: /^PDF…/ }).click();
        await page.getByRole('menuitem', { name: /PDF\/A-2u/ }).click();
    });
    const names = bytes.toString('latin1').matchAll(/\/BaseFont\s*\/(?:[A-Z]{6}\+)?([^\s/>]+)/g);
    return [...new Set([...names].map((m) => m[1]!))];
}
