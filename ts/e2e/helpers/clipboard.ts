/* What is on the system clipboard, and what a paste made of it (issues
 * #1038, #1042, #1002, #914). Two pages of one browser context share the
 * clipboard, like two tabs. */
import { expect, type BrowserContext, type Page } from '@playwright/test';
import { boot, settle } from './editor';
import { readZipEntry } from './docx';

/** A page of the editor holding `text`, the caret behind it; the context may
 *  use the clipboard. */
export async function editorPage(context: BrowserContext, text = ''): Promise<Page> {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const page = await context.newPage();
    await boot(page);
    await page.evaluate(() => {
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') (window as any).__revision = e.document_revision;
        });
    });
    await page.keyboard.press('Control+a');
    await page.keyboard.press('Delete');
    if (text !== '') await page.keyboard.type(text);
    await settle(page);
    return page;
}

/** The flavours on the clipboard, each as text (a picture as its size);
 *  nothing when it is written while it is read. */
export function flavours(page: Page): Promise<Record<string, string>> {
    return page.evaluate(async () => {
        const out: Record<string, string> = {};
        try {
            for (const item of await navigator.clipboard.read()) {
                for (const type of item.types) {
                    const blob = await item.getType(type);
                    out[type] = type.startsWith('text/') ? await blob.text() : `${blob.size}`;
                }
            }
        } catch (e) {
            if ((e as DOMException).name !== 'InvalidStateError') throw e;
            return {};
        }
        return out;
    });
}

/** Put `html` (and `plain`) on the clipboard as another program would. */
export async function putOnClipboard(page: Page, html: string, plain = ''): Promise<void> {
    await page.bringToFront();
    await page.evaluate(
        async ([rich, text]) => {
            const blob = (type: string, data: string): Blob => new Blob([data], { type });
            await navigator.clipboard.write([
                new ClipboardItem({
                    'text/html': blob('text/html', rich!),
                    'text/plain': blob('text/plain', text!),
                }),
            ]);
        },
        [html, plain],
    );
}

/** Ctrl+C with the keyboard; the clipboard once `marker` is in its HTML. */
export async function copyKeys(page: Page, marker: string): Promise<Record<string, string>> {
    await page.bringToFront();
    await page.keyboard.press('Control+c');
    await expect
        .poll(async () => (await flavours(page))['text/html'] ?? '', { timeout: 10_000 })
        .toContain(marker);
    return flavours(page);
}

/** Ctrl+V with the keyboard; back when the engine has answered it. */
export async function pasteKeys(page: Page): Promise<void> {
    await page.bringToFront();
    /* Moves with every change of the document. */
    const revision = (): Promise<number> => page.evaluate(() => (window as any).__revision);
    await settle(page);
    const before = await revision();
    await page.keyboard.press('Control+v');
    await expect.poll(revision, { timeout: 10_000 }).not.toBe(before);
    await settle(page);
}

/** `word/document.xml` as the document would be saved now. */
export async function savedXml(page: Page): Promise<string> {
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : evt.message;
    });
    expect(Array.isArray(saved), `SAVE_DOCX: ${JSON.stringify(saved).slice(0, 200)}`).toBe(true);
    return readZipEntry(new Uint8Array(saved as number[]), 'word/document.xml');
}

/** How often `what` is in `text`. */
export const count = (text: string, what: string | RegExp): number =>
    text.split(what).length - 1;
