/**
 * Issue #849 - printing prints the DOCUMENT, never the web page.
 *
 * Word for the web makes a PDF of the document and opens the browser's print
 * dialog on that; so does this. `createPrintFlow` is the state machine, with
 * the export and the browser handed in, so it is unit-tested without either
 * (`printSurface.ts` is the real browser side, `FileMenu.tsx` mounts both).
 *
 *     request ─► preparing ─► opening ─► idle      the dialog is up
 *                   │            │
 *                   │            ├─► blocked       a pop-up was refused; one click opens it
 *                   │            └─► downloaded    this browser shows no PDF
 *                   ├─► idle                       the user cancelled it (issue #1025)
 *                   └─► failed                     with the reason
 *
 * - A request while one is `preparing` or `opening` does nothing: an
 *   impatient second Ctrl+P must not queue a second export.
 * - Every other state accepts a new request, which starts over.
 * - The export runs in the engine's worker, so the page keeps taking input;
 *   what is typed meanwhile is applied after it, in order.
 * - Nothing here ever calls the page's own `window.print()`.
 */
import { tEngine, type Event } from '@nge/core';
import { t } from './language';
import { stripCommandPrefix } from './openErrorCopy';

export type PrintState =
    | { phase: 'idle' }
    /** `slow`: it takes long enough to say so. */
    | { phase: 'preparing'; slow: boolean }
    | { phase: 'opening' }
    | { phase: 'blocked' }
    | { phase: 'downloaded' }
    | { phase: 'failed'; message: string };

/** The browser half (see `printSurface.ts`). */
export interface PrintSurface {
    /** Whether this browser shows a PDF at all. */
    showsPdf(): boolean;
    /** Open the print dialog on `pdf` in a hidden frame of this page.
     *  Rejects when the browser refuses. */
    printInFrame(pdf: Blob): Promise<void>;
    /** Open `pdf` in a new tab; `false` when the browser blocked it. */
    openInTab(pdf: Blob): boolean;
    /** Save `pdf` as a file. */
    download(pdf: Blob): void;
    /** Remove whatever a print left in the page. */
    dispose(): void;
}

export interface PrintFlowDeps {
    /** Export the whole document; resolves with the engine's reply, with
     *  nothing when the user cancelled it. */
    exportPdf(): Promise<Event | undefined>;
    surface: PrintSurface;
    onState(state: PrintState): void;
}

export interface PrintFlow {
    state(): PrintState;
    /** File > Print, Ctrl+P. */
    request(): Promise<void>;
    /** The click a `blocked` print waits for. */
    openBlocked(): void;
    /** Put a `blocked` / `downloaded` / `failed` notice away. */
    dismiss(): void;
    dispose(): void;
}

/** A print that takes longer than this says that it is under way. */
export const SLOW_PRINT_MS = 400;

const IDLE: PrintState = { phase: 'idle' };

export function createPrintFlow(deps: PrintFlowDeps): PrintFlow {
    let state: PrintState = IDLE;
    let blocked: Blob | undefined;
    let disposed = false;

    const set = (next: PrintState) => {
        if (disposed) return;
        state = next;
        if (next.phase !== 'blocked') blocked = undefined;
        deps.onState(next);
    };

    const busy = () => state.phase === 'preparing' || state.phase === 'opening';

    /** The tab route: a browser that will not print a frame shows the PDF. */
    const toTab = (pdf: Blob) => {
        if (deps.surface.openInTab(pdf)) {
            set(IDLE);
            return;
        }
        set({ phase: 'blocked' });
        blocked = pdf;
    };

    const request = async (): Promise<void> => {
        if (disposed || busy()) return;
        set({ phase: 'preparing', slow: false });
        const slow = setTimeout(() => {
            if (state.phase === 'preparing') set({ phase: 'preparing', slow: true });
        }, SLOW_PRINT_MS);
        let reply: Event | undefined;
        try {
            reply = await deps.exportPdf();
        } catch {
            /* The worker went away under the export. */
            set({
                phase: 'failed',
                message: t(
                    'The document could not be printed because the editor restarted. Try again.',
                ),
            });
            return;
        } finally {
            clearTimeout(slow);
        }
        if (disposed) return;
        if (reply === undefined) {
            set(IDLE);
            return;
        }
        if (reply.type !== 'PDF_EXPORTED') {
            const why = reply.type === 'ERROR' ? stripCommandPrefix(reply.message) : '';
            set({
                phase: 'failed',
                message: why
                    ? t('The document could not be printed: {why}', { why: tEngine(why) })
                    : t('The document could not be printed. Try again.'),
            });
            return;
        }
        const pdf = new Blob([reply.bytes as BlobPart], { type: 'application/pdf' });
        set({ phase: 'opening' });
        if (!deps.surface.showsPdf()) {
            deps.surface.download(pdf);
            set({ phase: 'downloaded' });
            return;
        }
        try {
            await deps.surface.printInFrame(pdf);
        } catch {
            if (!disposed) toTab(pdf);
            return;
        }
        set(IDLE);
    };

    return {
        state: () => state,
        request,
        openBlocked: () => {
            if (blocked) toTab(blocked);
        },
        dismiss: () => {
            if (!busy() && state.phase !== 'idle') set(IDLE);
        },
        dispose: () => {
            disposed = true;
            blocked = undefined;
            deps.surface.dispose();
        },
    };
}
