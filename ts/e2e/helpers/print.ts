import type { Page } from '@playwright/test';

/* Issue #849 - what a print printed.
 *
 * A real print dialog cannot be read from a test (and headless Chrome opens
 * none), so the two `print()`s a page could call are replaced by recorders
 * before the app starts: the page's own, which must never be called, and the
 * one of every frame, which records the very PDF that frame shows. Everything
 * before that call - the shortcut, the export, the blob, the frame and its
 * PDF viewer under our COOP / COEP headers - is the real thing. */

interface Recorder {
    /** Calls of the page's own `window.print()`. */
    page: number;
    /** The PDF of each frame that was asked to print itself. */
    frames: Blob[];
    /** What a frame's `print()` does instead: `'throw'` is a browser that
     *  keeps its PDF viewer out of reach (Firefox). */
    frame: 'record' | 'throw';
}

declare global {
    interface Window {
        __prints: Recorder;
    }
}

/** Install the recorders; call before `boot`. */
export async function recordPrints(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const prints: Recorder = { page: 0, frames: [], frame: 'record' };
        window.__prints = prints;
        window.print = () => {
            prints.page += 1;
        };
        const blobs = new Map<string, Blob>();
        const createUrl = URL.createObjectURL.bind(URL);
        URL.createObjectURL = (object) => {
            const url = createUrl(object);
            if (object instanceof Blob) blobs.set(url, object);
            return url;
        };
        /* Capture: before the frame's own `load` listener. */
        document.addEventListener(
            'load',
            (e) => {
                const frame = e.target;
                if (!(frame instanceof HTMLIFrameElement) || !frame.contentWindow) return;
                const shown = blobs.get(frame.src);
                frame.contentWindow.print = () => {
                    if (prints.frame === 'throw') throw new DOMException('denied', 'SecurityError');
                    if (shown) prints.frames.push(shown);
                };
            },
            true,
        );
    });
}

export interface Prints {
    page: number;
    frames: number;
}

export async function prints(page: Page): Promise<Prints> {
    return page.evaluate(() => ({
        page: window.__prints.page,
        frames: window.__prints.frames.length,
    }));
}

/** The PDF of the `n`th print (0-based). */
export async function printedPdf(page: Page, n = 0): Promise<{ type: string; bytes: Buffer }> {
    const pdf = await page.evaluate(async (n) => {
        const blob = window.__prints.frames[n];
        if (!blob) throw new Error(`print ${n} never happened`);
        const bytes = new Uint8Array(await blob.arrayBuffer());
        let binary = '';
        for (let i = 0; i < bytes.length; i += 0x8000) {
            binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
        }
        return { type: blob.type, base64: btoa(binary) };
    }, n);
    return { type: pdf.type, bytes: Buffer.from(pdf.base64, 'base64') };
}

/** Answer `command` with `reply` from now on instead of the engine, the way
 *  the engine's own reply would arrive (every listener hears it too). */
export async function answerWith(
    page: Page,
    command: string,
    reply: Record<string, unknown>,
): Promise<void> {
    await page.evaluate(
        ({ command, reply }) => {
            const client = (window as any).__engineClient;
            const dispatch = client.dispatch.bind(client);
            client.dispatch = async (cmd: { type: string }, transfer?: Transferable[]) => {
                if (cmd.type !== command) return dispatch(cmd, transfer);
                for (const fn of [...client.subscribers]) fn(reply);
                return reply;
            };
        },
        { command, reply },
    );
}

/** Hold every reply to `command` back until {@link releaseReplies}. */
export async function holdReplies(page: Page, command: string): Promise<void> {
    await page.evaluate((command) => {
        const client = (window as any).__engineClient;
        const dispatch = client.dispatch.bind(client);
        const held = ((window as any).__held = {
            sent: 0,
            open: false,
            release: [] as Array<() => void>,
        });
        client.dispatch = async (cmd: { type: string }, transfer?: Transferable[]) => {
            if (cmd.type !== command) return dispatch(cmd, transfer);
            held.sent += 1;
            const reply = await dispatch(cmd, transfer);
            if (!held.open) await new Promise<void>((resolve) => held.release.push(resolve));
            return reply;
        };
    }, command);
}

/** How often the held command was sent. */
export async function heldSent(page: Page): Promise<number> {
    return page.evaluate(() => (window as any).__held.sent as number);
}

/** Let the held replies through, once the engine has answered, and hold no
 *  more of them. */
export async function releaseReplies(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__held.release.length > 0);
    await page.evaluate(() => {
        const held = (window as any).__held;
        held.open = true;
        for (const resolve of held.release.splice(0)) resolve();
    });
}
