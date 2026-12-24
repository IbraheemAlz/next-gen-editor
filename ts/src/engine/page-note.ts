/* Issue #1370 - what only the page has when it goes away.
 *
 * What one types while the engine is behind waits in the page: the worker writes
 * its rows when it has carried the commands out. A page that is loaded anew, or
 * closed, takes them along. So it leaves a note first, its whole tail (`LeftTail`).
 *
 * In `localStorage`, which has the note when the call returns: of an IndexedDB
 * write begun by a page that goes nobody knows whether it arrives. Under the name
 * of the log it belongs to (one tab, one log, one note), and never in the log
 * itself: the engine may still run the same commands, and its own rows are the
 * better ones. The next page that looks into that log moves the note there
 * (`takeUpPageNote`), and brings the document back as after a crash: the log says
 * which of the commands have run, so none is run twice.
 *
 * While the document has a password the note is encrypted (`sealNow`). What does
 * not fit is left out, and `missing` says how much is gone for good.
 *
 * A pure module but for `localStorage`; vitest covers it. */
import { changesDocument, missingIn, type LeftTail } from './log-tail';
import { pack, sealNow, unpack, unsealNow, type SealedNow } from './sealed-rows';

export interface PageNote {
    /** Whose log it belongs to. */
    session: string;
    at: number;
    /** Changes that nobody can bring back: the offer says so. */
    missing: number;
    /** The {@link LeftTail}. Absent: no storage would take it. */
    tail?: string | SealedText;
}

/** {@link SealedNow}, for a storage that holds text. */
interface SealedText {
    sealedBy: string;
    iv: string;
    from: number;
    box: string;
}

const PREFIX = 'nge.page-tail.';

/** A browser keeps 5 MB of text for all pages of a site together. */
const NOTE_BYTES_MAX = 1024 * 1024;

/** What one command may add to a note: a sentence, a pasted page, a small
 *  picture. The others leave their place only. */
const COMMAND_BYTES_MAX = 256 * 1024;

function toText(bytes: Uint8Array): string {
    let text = '';
    for (let i = 0; i < bytes.length; i += 0x8000) {
        text += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    }
    return btoa(text);
}

const toBytes = (text: string): Uint8Array => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));

/** `left` without what is too large for a note, and how many changes nobody can
 *  bring back then. */
function fitted(left: LeftTail): LeftTail {
    let room = NOTE_BYTES_MAX;
    const fits = (content: object): boolean => {
        const { length } = pack(content);
        if (length > COMMAND_BYTES_MAX || length > room) return false;
        room -= length;
        return true;
    };
    return {
        ...left,
        rows: left.rows.map((row) => (row.cmd && !fits(row.cmd) ? { seq: row.seq } : row)),
        unrun: left.unrun.map((sent) =>
            sent.moved === true || fits(sent.cmd)
                ? sent
                : { cmd: { type: sent.cmd.type } as typeof sent.cmd, moved: true },
        ),
    };
}

/** Whether there are changes in `left` that a log may not have. */
export function hasChanges({ rows, unrun, lost }: LeftTail): boolean {
    return (
        lost > 0 ||
        unrun.some(changesDocument) ||
        rows.some(({ cmd }) => cmd !== undefined && changesDocument({ cmd }))
    );
}

/** Leaves the note of log `db`, before this call returns. `sealed`: the document
 *  has a password. */
export function leavePageNote(
    db: string,
    session: string,
    left: LeftTail,
    sealed: boolean,
): void {
    const at = Date.now();
    const head = { session, at };
    const small = fitted(left);
    const note = (tail: PageNote['tail'] | undefined): PageNote =>
        tail === undefined
            ? { ...head, missing: left.lost + left.unrun.filter(changesDocument).length }
            : { ...head, missing: missingIn(small), tail };
    const packed = pack(small);
    const tail = sealed ? sealedText(sealNow(packed)) : toText(packed);
    if (!put(db, note(tail))) put(db, note(undefined));
}

function sealedText(sealed: SealedNow | undefined): SealedText | undefined {
    return sealed && { ...sealed, iv: toText(sealed.iv), box: toText(sealed.box) };
}

function put(db: string, note: PageNote): boolean {
    try {
        globalThis.localStorage.setItem(PREFIX + db, JSON.stringify(note));
        return true;
    } catch {
        return false; // Full, or blocked.
    }
}

/** The page stays, or the note has been taken up. */
export function dropPageNote(db: string): void {
    try {
        globalThis.localStorage?.removeItem(PREFIX + db);
    } catch {
        /* storage blocked: there is none */
    }
}

export function readPageNote(db: string): PageNote | undefined {
    try {
        const note = JSON.parse(globalThis.localStorage?.getItem(PREFIX + db) ?? '{}') as PageNote;
        return typeof note.session === 'string' ? note : undefined;
    } catch {
        return undefined;
    }
}

/** What the page left; with nothing but the number of what is missing where the
 *  note cannot be read. */
export async function openTail({ tail, missing }: Omit<PageNote, 'session'>): Promise<LeftTail> {
    const none: LeftTail = { newest: 0, rows: [], unrun: [], lost: missing, tries: 0 };
    if (tail === undefined) return none;
    try {
        const bytes =
            typeof tail === 'string'
                ? toBytes(tail)
                : await unsealNow({ ...tail, iv: toBytes(tail.iv), box: toBytes(tail.box) });
        return bytes === undefined ? none : unpack<LeftTail>(bytes);
    } catch {
        return none;
    }
}

/** How often a page nobody sees looks whether its note still holds. */
const HIDDEN_MS = 2000;

/**
 * Calls `leave` when the page may be about to go, and `stay` when it did not.
 *
 * `pagehide` comes last, and always on a computer. A phone ends a page that is not
 * on the screen without a word, so its note is made when it goes out of sight, and
 * again as long as there is something to note (`leave` says so). `beforeunload`
 * comes before the browser asks whether to leave; what is timed there runs only
 * once somebody has said no, or while the next page is still on its way.
 */
export function whenPageGoes(leave: () => boolean, stay: () => void): void {
    const page = globalThis.document as Document | undefined;
    if (page === undefined || typeof globalThis.addEventListener !== 'function') return;
    const hidden = (): boolean => page.visibilityState === 'hidden';
    let timer: ReturnType<typeof setTimeout> | undefined;
    const outOfSight = (): void => {
        clearTimeout(timer);
        if (leave()) timer = setTimeout(() => hidden() && outOfSight(), HIDDEN_MS);
    };
    page.addEventListener('visibilitychange', () => {
        if (hidden()) return outOfSight();
        clearTimeout(timer);
        stay();
    });
    globalThis.addEventListener('beforeunload', () => {
        if (leave()) setTimeout(() => hidden() || stay(), HIDDEN_MS);
    });
    globalThis.addEventListener('pagehide', () => {
        clearTimeout(timer);
        leave();
    });
    globalThis.addEventListener('pageshow', (e) => {
        if ((e as PageTransitionEvent).persisted) stay();
    });
}
