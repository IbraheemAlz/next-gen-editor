/**
 * What the browser keeps of the user's choices: `local` for good, `session`
 * until the tab is closed. Either may be closed to the page (a private window, a
 * sandboxed frame), where merely naming it throws: then nothing is kept, and
 * nothing fails.
 */
type Where = 'local' | 'session';

function storage(where: Where): Storage {
    return where === 'local' ? globalThis.localStorage : globalThis.sessionStorage;
}

export function kept(where: Where, key: string): string | null {
    try {
        return storage(where).getItem(key);
    } catch {
        return null;
    }
}

/** `undefined` forgets it. */
export function keep(where: Where, key: string, value: string | undefined): void {
    try {
        if (value === undefined) storage(where).removeItem(key);
        else storage(where).setItem(key, value);
    } catch {
        /* It holds for this page then. */
    }
}
