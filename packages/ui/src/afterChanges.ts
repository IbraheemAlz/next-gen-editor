/**
 * When the status bar asks for the number of words again.
 *
 * The engine reads the whole text to answer: nothing in a letter, a good part
 * of a key's time in a book of 300 pages. So a clock alone never asks. A change
 * does, once the typing rests, and after a while when it does not.
 */
export interface AfterChanges {
    /** The document has changed. */
    changed(): void;
    /** Ask now, if a change waits for its answer. */
    now(): void;
    /** Nobody wants to know any more. */
    stop(): void;
}

/** Calls `ask` when `rest` ms have passed since the last change, and at most
 *  `limit` ms after the first one it has not asked about. */
export function afterChanges(ask: () => void, rest: number, limit: number): AfterChanges {
    let timer: ReturnType<typeof setTimeout> | undefined;
    let latest = 0;
    const stop = (): void => {
        clearTimeout(timer);
        timer = undefined;
    };
    const go = (): void => {
        stop();
        ask();
    };
    return {
        changed() {
            const now = performance.now();
            if (timer === undefined) latest = now + limit;
            clearTimeout(timer);
            timer = setTimeout(go, Math.min(rest, Math.max(0, latest - now)));
        },
        now() {
            if (timer !== undefined) go();
        },
        stop,
    };
}
