import type { Page } from '@playwright/test';
import { replyTo, type Reply } from './replies';

/**
 * What is on the system clipboard: texts as they are, a picture as its size in
 * bytes. Poll it: a copy reaches the clipboard in its own time.
 *
 * Reading takes two steps, and when the copy lands between them the browser
 * refuses the second (`InvalidStateError`, issue #951). That is "not there
 * yet", an empty answer; every other refusal fails the test.
 */
export async function clipboardFlavours(page: Page): Promise<Record<string, string | number>> {
    return page.evaluate(async () => {
        try {
            const out: Record<string, string | number> = {};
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
