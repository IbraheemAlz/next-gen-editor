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
 * While the document has a password the note is encrypted (`sealNow`). Of what does
 * not fit only the number is left.
 *
 * A pure module but for `localStorage`; vitest covers it. */
import { changesDocument, withoutContent, type LeftTail } from './log-tail';
import { pack, sealNow, unpack, unsealNow, type SealedNow } from './sealed-rows';

export interface PageNote {
    /** Whose log it belongs to. */
    session: string;
    at: number;
    /** The {@link LeftTail}. Absent: no storage would take it. */
    tail?: string | SealedText;
    /** How many changes are lost when nobody can read `tail`. */
    changes: number;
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

/** `left` without what is too large for a note. */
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
            sent.moved === true || fits(sent.cmd) ? sent : withoutContent(sent),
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

/** The note this page has left, to say nothing twice: it goes in several steps,
 *  and each would take new bytes to encrypt with. */
let standing: { db: string; packed: Uint8Array } | undefined;

/** Leaves the note of log `db`, before this call returns. `sealed`: the document
 *  has a password. */
export function leavePageNote(
    db: string,
    session: string,
    left: LeftTail,
    sealed: boolean,
): void {
    const packed = pack(fitted(left));
    if (standing?.db === db && sameBytes(standing.packed, packed)) return;
    const changes = left.lost + left.unrun.filter(changesDocument).length;
    const note: PageNote = { session, at: Date.now(), changes };
    const tail = sealed ? sealedText(sealNow(packed)) : toText(packed);
    const whole = tail !== undefined && put(db, { ...note, tail });
    if (!whole) put(db, note);
    standing = whole ? { db, packed } : undefined;
}

const sameBytes = (a: Uint8Array, b: Uint8Array): boolean =>
    a.length === b.length && a.every((byte, i) => byte === b[i]);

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

/** The page stays, or the note has been taken up. `session`: only the one of its
 *  own. An older one may still wait for a storage that does not answer. */
export function dropPageNote(db: string, session?: string): void {
    standing = undefined;
    if (session !== undefined && readPageNote(db)?.session !== session) return;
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

/** What the page left. Where nobody can read it, the number of what is lost. */
export async function openTail({ tail, changes }: Omit<PageNote, 'session'>): Promise<LeftTail> {
    const none: LeftTail = { newest: 0, rows: [], unrun: [], lost: changes, tries: 0 };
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
