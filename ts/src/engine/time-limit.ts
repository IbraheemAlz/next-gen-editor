/**
 * Issue #1128 - the browser's storage may fail, and it may say nothing at all:
 * another window keeps a database busy, the profile is damaged, a known fault
 * of the browser. The start waits for an answer only so long.
 */

/** Something small: opening a database, reading a row. */
export const ANSWER_MS = 5_000;
/** The rows of a whole session, on a slow disk. */
export const SESSION_MS = 30_000;

/** `work`, or an error after `ms` without an answer. The work itself goes on. */
export function within<T>(ms: number, what: string, work: Promise<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
        const limit = setTimeout(
            () => reject(new Error(`${what}: no answer within ${ms / 1000} s`)),
            ms,
        );
        void work.then(resolve, reject).finally(() => clearTimeout(limit));
    });
}
