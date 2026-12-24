/**
 * Issue #1025 - a PDF waits for the fonts its document still needs, and says so.
 *
 * A face on its way belongs in the file and on the paper (issues #763 / #858):
 * without it both would hold boxes, or formulas set in the text face. Such a
 * face can be 10 MB, so the wait can take a minute: `onWait` tells the reader
 * after a short while, who may take the PDF as it is now or none.
 *
 *     make ─► a face on its way? ─► wait ─┬─► arrived, or "now" ─► the engine makes it
 *                 └─ no: in this very task ┘      └─► cancelled: nothing
 *
 * With no face on its way the command goes out in this very task: the PDF is of
 * the document as it was when it was asked for (#849), and a command sent a
 * moment later would take the next keystrokes along. The export lays out every
 * page, so it may itself find that a face is missing: then it waits, and makes
 * the file again.
 *
 * Without a DOM or an engine, so that it is unit-tested.
 */
import type { Event, FontRegistry, PdfConformance } from '@nge/core';

export interface PdfMakerDeps {
    exportPdf(conformance: PdfConformance): Promise<Event>;
    fonts: Pick<FontRegistry, 'loading' | 'settled'>;
    /** It waits for a font, long enough to say so. */
    onWait(waiting: boolean): void;
}

export interface PdfMaker {
    /** The engine's reply; nothing when the user cancelled it. */
    make(conformance: PdfConformance): Promise<Event | undefined>;
    /** Do not wait: with the fonts that are here. */
    now(): void;
    cancel(): void;
}

/** A wait shorter than this is not mentioned. */
export const SLOW_FONT_MS = 400;

/** How a wait ended: the user's answer, else whether a font arrived. */
type Waited = 'now' | 'cancel' | boolean;

export function createPdfMaker(deps: PdfMakerDeps): PdfMaker {
    /* Two PDFs can wait at once (one per profile): one message, one answer. */
    const waiting = new Set<(answer: 'now' | 'cancel') => void>();
    let slow: ReturnType<typeof setTimeout> | undefined;

    const wait = async (): Promise<Waited> => {
        let answer: (how: 'now' | 'cancel') => void = () => {};
        const answered = new Promise<Waited>((resolve) => (answer = resolve));
        waiting.add(answer);
        if (waiting.size === 1) slow = setTimeout(() => deps.onWait(true), SLOW_FONT_MS);
        const how = await Promise.race([deps.fonts.settled(), answered]);
        waiting.delete(answer);
        if (waiting.size === 0) {
            clearTimeout(slow);
            deps.onWait(false);
        }
        return how;
    };
    const answerAll = (how: 'now' | 'cancel') => {
        for (const answer of [...waiting]) answer(how);
    };

    return {
        async make(conformance) {
            if (deps.fonts.loading()) {
                const how = await wait();
                if (how === 'cancel') return undefined;
                if (how === 'now') return deps.exportPdf(conformance);
            }
            const reply = await deps.exportPdf(conformance);
            if (!deps.fonts.loading()) return reply;
            const how = await wait();
            if (how === 'cancel') return undefined;
            return how === true ? deps.exportPdf(conformance) : reply;
        },
        now: () => answerAll('now'),
        cancel: () => answerAll('cancel'),
    };
}
