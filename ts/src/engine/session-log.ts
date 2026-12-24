/**
 * Issue #1128 - the event log can fail when the page starts: the browser may
 * not keep data for this site, the disk is full, the database is damaged. The
 * editor starts all the same. What the worker writes then waits here until the
 * log takes it.
 *
 * Without IndexedDB or a clock: the worker hands in what opens and writes.
 */

/** Opens something once for all who ask; after a failure the next one who asks
 *  tries again. */
export function openedOnce(open: () => Promise<void>): () => Promise<void> {
    let opening: Promise<void> | undefined;
    return () => {
        if (opening !== undefined) return opening;
        const attempt = open();
        opening = attempt;
        attempt.catch(() => {
            opening = undefined;
        });
        return attempt;
    };
}

/** A row that holds one value, the newest. */
export interface Mark<T> {
    /** Resolves when `value`, or a newer one, is in the log. */
    write(value: T): Promise<void>;
    /** Writes what has not arrived yet, if anything. */
    again(): Promise<void>;
}

/** One write at a time: a value that changes with every key is not written with
 *  every key while the disk is busy. */
export function latestMark<T>(put: (value: T) => Promise<void>): Mark<T> {
    let newest: { readonly value: T } | undefined;
    let inLog: typeof newest;
    let writing: Promise<void> | undefined;
    const run = async (): Promise<void> => {
        while (newest !== undefined && newest !== inLog) {
            const mark = newest;
            await put(mark.value);
            inLog = mark;
        }
    };
    const again = (): Promise<void> => {
        writing ??= run().finally(() => {
            writing = undefined;
        });
        return writing;
    };
    return {
        write(value) {
            newest = { value };
            return again();
        },
        again,
    };
}
