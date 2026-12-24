/* What is on the system clipboard, and what a paste made of it (issues
 * #1038, #1042, #1002, #914). Two pages of one browser context share the
 * clipboard, like two tabs. */
import { randomUUID } from 'node:crypto';
import { expect, type BrowserContext, type Page } from '@playwright/test';
import { readZipEntry } from './docx';
import { boot, settle } from './editor';
import { replyTo, type Reply } from './replies';

type Flavours = Record<string, string | number>;

/**
 * What is on the system clipboard: texts as they are, a picture as its size in
 * bytes. Poll it: a copy reaches the clipboard in its own time.
 *
 * Reading takes two steps, and when the copy lands between them the browser
 * refuses the second (`InvalidStateError`, issue #951). That is "not there
 * yet", an empty answer; every other refusal fails the test.
 */
export async function clipboardFlavours(page: Page): Promise<Flavours> {
    return page.evaluate(async () => {
        try {
            const out: Flavours = {};
            for (const item of await navigator.clipboard.read()) {
                for (const type of item.types) {
                    const blob = await item.getType(type);
                    out[type] = type.startsWith('text/') ? await blob.text() : blob.size;
                }
            }
            return out;
        } catch (e) {
            if (e instanceof DOMException && e.name === 'InvalidStateError') return {};
            throw e;
        }
    });
}

/** One text flavour of {@link clipboardFlavours}, '' when there is none. */
export async function clipboardText(
    page: Page,
    type: 'text/plain' | 'text/html' = 'text/plain',
): Promise<string> {
    return String((await clipboardFlavours(page))[type] ?? '');
}

/**
 * Does `act`, a copy or a cut, and answers what it puts on the clipboard.
 *
 * What the test before has copied is still there, and a check that waits for a
 * text both of them copy passes without any copy. So a mark goes on the
 * clipboard first, and the copy is what takes its place.
 */
export async function copied(page: Page, act: () => Promise<unknown>): Promise<Flavours> {
    const mark = `nothing is copied yet ${randomUUID()}`;
    await page.evaluate((mark) => navigator.clipboard.writeText(mark), mark);
    await act();
    let now: Flavours = {};
    await expect
        .poll(
            async () => {
                now = await clipboardFlavours(page);
                return Object.keys(now).length > 0 && now['text/plain'] !== mark;
            },
            { message: 'the copy reaches the clipboard', timeout: 10_000 },
        )
        .toBe(true);
    return now;
}

/**
 * Fires the hidden textarea's `paste` event, as Ctrl+V does, and waits for the
 * engine's answer to what the shell pastes. `flavours` ride on the event; with
 * none the shell reads the clipboard itself, and sends its command that much
 * later than the event (issue #962).
 */
export async function firePaste(page: Page, flavours?: Record<string, string>): Promise<Reply> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    return replyTo(page, ['PASTE_HTML', 'PASTE_PLAIN', 'INSERT_IMAGE'], () =>
        page.evaluate((flavours) => {
            const clipboardData = flavours ? new DataTransfer() : null;
            for (const [type, value] of Object.entries(flavours ?? {})) {
                clipboardData!.setData(type, value);
            }
            document
                .querySelector('textarea[data-nge-hidden-input]')!
                .dispatchEvent(
                    new ClipboardEvent('paste', { clipboardData, bubbles: true, cancelable: true }),
                );
        }, flavours),
    );
}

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

/** {@link clipboardFlavours}, a picture's size as text too. */
export async function flavours(page: Page): Promise<Record<string, string>> {
    const all = Object.entries(await clipboardFlavours(page));
    return Object.fromEntries(all.map(([type, value]) => [type, String(value)]));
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

/** Ctrl+C or Ctrl+X with the keyboard; what it puts on the clipboard, `marker`
 *  in its HTML. */
export async function copyKeys(
    page: Page,
    marker: string,
    key: 'Control+c' | 'Control+x' = 'Control+c',
): Promise<Record<string, string>> {
    await page.bringToFront();
    await copied(page, () => page.keyboard.press(key));
    const clip = await flavours(page);
    expect(clip['text/html']).toContain(marker);
    return clip;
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

/** `word/document.xml`, or another `part`, as the document would be saved now. */
export async function savedXml(page: Page, part = 'word/document.xml'): Promise<string> {
    const saved = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return evt.type === 'DOCUMENT_SAVED' ? Array.from(evt.bytes as Uint8Array) : evt.message;
    });
    expect(Array.isArray(saved), `SAVE_DOCX: ${JSON.stringify(saved).slice(0, 200)}`).toBe(true);
    return readZipEntry(new Uint8Array(saved as number[]), part);
}

/** How often `what` is in `text`. */
export const count = (text: string, what: string | RegExp): number =>
    text.split(what).length - 1;
