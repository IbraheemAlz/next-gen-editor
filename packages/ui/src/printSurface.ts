/**
 * Issue #849 - the browser half of a print (`printFlow.ts` decides, this
 * file touches the page).
 *
 * The PDF the engine made is loaded into a hidden frame and that frame is
 * asked to print ITSELF, so the browser's print dialog shows the document's
 * pages, never this web page. Measured in Chrome with our COOP / COEP
 * headers: a same-origin `blob:` frame loads there, prints all pages, and
 * keeps printing after its URL was revoked. (The project's "no iframe" rule
 * is about building the EDITOR in one; this frame lives for one print and
 * never takes part in editing.)
 *
 * When does the frame go? `print()` returns before the dialog is closed, and
 * Chrome fires no `afterprint` for a frame that shows a PDF. What does happen
 * is that this window loses focus to the dialog and gets it back when the
 * dialog closes. So: `afterprint` where the browser sends it, else the return
 * of the focus, else, when no dialog was ever seen, a minute; and the next
 * print always starts clean. Never while a dialog is up, however long that
 * is: the dialog makes its pages from the frame, and Chrome closes one whose
 * frame is gone as soon as a setting is changed.
 */
import type { PrintSurface } from './printFlow';

/** A frame that has not loaded its PDF after this is not going to. */
export const FRAME_LOAD_TIMEOUT_MS = 10_000;
/** Between the focus coming back and the frame going: the browser may still
 *  hand the pages to the printer. */
const AFTER_DIALOG_MS = 1_000;
/** The frame's longest life when no dialog was ever seen. */
const NO_DIALOG_MS = 60_000;

export interface PrintSurfaceOptions {
    /** Save the PDF as a file (the caller knows the document's name). */
    download(pdf: Blob): void;
}

/** How long the frame of one print stays; `end` takes it away. */
export function frameLife(end: () => void) {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let dialogSeen = false;
    const stop = () => clearTimeout(timer);
    const endIn = (ms: number) => {
        stop();
        timer = setTimeout(end, ms);
    };
    return {
        /** The frame's `print()` returned. */
        printed: () => {
            if (!dialogSeen) endIn(NO_DIALOG_MS);
        },
        /** This window lost the focus: to the dialog, or to the system's own
         *  dialog that can follow it. */
        blurred: () => {
            dialogSeen = true;
            stop();
        },
        focused: () => {
            if (dialogSeen) endIn(AFTER_DIALOG_MS);
        },
        afterPrint: () => endIn(AFTER_DIALOG_MS),
        stop,
    };
}

/** A frame that takes no room, no focus, no pointer and no reader's time. */
function hiddenFrame(): HTMLIFrameElement {
    const frame = document.createElement('iframe');
    frame.className = 'nge-print-frame';
    frame.tabIndex = -1;
    frame.inert = true;
    frame.setAttribute('aria-hidden', 'true');
    Object.assign(frame.style, {
        position: 'fixed',
        top: '0',
        left: '0',
        width: '1px',
        height: '1px',
        border: '0',
        visibility: 'hidden',
        pointerEvents: 'none',
    });
    return frame;
}

export function createPrintSurface(options: PrintSurfaceOptions): PrintSurface {
    /** Take the last print's frame (and its listeners) away. */
    let endPrint: (() => void) | undefined;
    /** The PDF an open tab shows: kept, so that its reload and its Save
     *  button work, until the next one replaces it. */
    let tabUrl: string | undefined;

    const releaseTab = () => {
        if (tabUrl !== undefined) URL.revokeObjectURL(tabUrl);
        tabUrl = undefined;
    };

    const printInFrame = (pdf: Blob): Promise<void> => {
        endPrint?.();
        const url = URL.createObjectURL(pdf);
        const frame = hiddenFrame();
        const listeners = new AbortController();
        let loading: ReturnType<typeof setTimeout> | undefined;
        const end = () => {
            clearTimeout(loading);
            life.stop();
            listeners.abort();
            frame.remove();
            URL.revokeObjectURL(url);
            if (endPrint === end) endPrint = undefined;
        };
        const life = frameLife(end);
        endPrint = end;

        return new Promise<void>((resolve, reject) => {
            const refuse = (why: unknown) => {
                end();
                reject(why instanceof Error ? why : new Error(String(why)));
            };
            loading = setTimeout(
                () => refuse(new Error('the print frame did not load')),
                FRAME_LOAD_TIMEOUT_MS,
            );
            const { signal } = listeners;
            frame.addEventListener(
                'load',
                () => {
                    clearTimeout(loading);
                    try {
                        const view = frame.contentWindow;
                        if (!view) throw new Error('the print frame has no window');
                        window.addEventListener('blur', life.blurred, { signal });
                        window.addEventListener('focus', life.focused, { signal });
                        view.addEventListener('afterprint', life.afterPrint, { signal });
                        view.print();
                    } catch (why) {
                        /* Firefox keeps its PDF viewer out of reach. */
                        refuse(why);
                        return;
                    }
                    URL.revokeObjectURL(url);
                    life.printed();
                    resolve();
                },
                { once: true, signal },
            );
            frame.src = url;
            document.body.appendChild(frame);
        });
    };

    const openInTab = (pdf: Blob): boolean => {
        const url = URL.createObjectURL(pdf);
        const tab = window.open(url, '_blank');
        if (!tab) {
            URL.revokeObjectURL(url);
            return false;
        }
        releaseTab();
        tabUrl = url;
        try {
            tab.addEventListener(
                'load',
                () => {
                    try {
                        tab.print();
                    } catch {
                        /* The PDF is on screen; its viewer has a Print button. */
                    }
                },
                { once: true },
            );
        } catch {
            /* As above. */
        }
        return true;
    };

    return {
        /* `false` only where the browser says so (a viewer that is switched
         * off, or a phone); a browser without the property has one. */
        showsPdf: () => navigator.pdfViewerEnabled !== false,
        printInFrame,
        openInTab,
        download: options.download,
        dispose: () => {
            endPrint?.();
            releaseTab();
        },
    };
}
