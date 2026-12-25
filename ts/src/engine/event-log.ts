/* Phase 2 D2.6 — event log + crash-recovery storage (PHASE_2_BRIDGE_MEMORY.md
 * §10). Native IndexedDB; no external dependency.
 *
 * One origin-scoped database `engine-log` with four object stores:
 *   - commands  (keyPath "seq") — replay-relevant commands, in order; rows
 *                 at/before a pruned snapshot are dropped with it
 *   - snapshots (keyPath "seq") — periodic engine snapshots; pruned to 3
 *   - meta      (keyPath "id")  — bookkeeping (which document is logged,
 *                 how far the command log has been pruned)
 *   - packages  (keyPath "hash") — issue #212: the opened `.docx`'s retained
 *                 source package (#134), stored ONCE per document under its
 *                 content key. Snapshots are taken detached
 *                 (`Command::Snapshot.detach_package`) and name the package
 *                 by `packageHash`, so a 2–7 MB package of embedded fonts /
 *                 OLE parts is not re-written with every snapshot. A package
 *                 no retained snapshot names is dropped with the pruning.
 *
 * Issue #241 — pruning invariant: a command row is only ever deleted in
 * the same transaction that persists a snapshot, and only when it is at
 * or before a PRUNED snapshot's seq — i.e. strictly before every
 * retained snapshot. So (a) the log is never pruned while no snapshot is
 * present, and (b) EVERY retained snapshot still has its complete tail,
 * which is what lets recovery fall back to an older snapshot when the
 * newest one turns out unreadable (`loadRecoveryLog` → candidates).
 *
 * Issue #268 — the PINNED base: the first snapshot persisted for a
 * document (`persistSnapshot(…, { pin: true })`, requested by the worker
 * after the log opens and after every document-replacing command) is
 * recorded in the `meta` row `pinned` and never pruned while it stays
 * pinned; pinning a newer one hands the old row back to ordinary pruning.
 * Its command tail IS pruned (the log stays bounded), so once pruning has
 * passed it the pinned base restores ALONE — the document as of that
 * snapshot, a last resort that beats losing the document when every
 * other snapshot is unreadable. It is persisted detached like every
 * snapshot, so its size is bounded by the #212 detachment, and the
 * package it names is kept by the same reference count.
 *
 * Issue #314 — a snapshot row never names a package the store does not
 * hold. `persistSnapshot` checks the `packages` store INSIDE the
 * transaction that writes the row: bytes supplied → written if absent;
 * no bytes (the caller believes the store already holds them) → the
 * package must be there, or the whole transaction aborts with
 * `PackageMissingError`. Either the row lands with its package, or
 * nothing lands — no snapshot depends on another transaction's success
 * (the worker marks a hash as stored only once a transaction holding it
 * COMMITTED, see `engine.worker.ts` `takeSnapshot`).
 *
 * Issue #1150 — the pictures of a document and the larger parts of its source
 * package are rows of `packages` too, each once and under its own content key
 * (Chrome takes no value over 127 MiB, and every undo step used to hold every
 * picture). Which ones each retained snapshot names stands in the `meta` row
 * `parts`; what none of them names goes with the pruning, like a package.
 *
 * Issue #446 — while the document has a password, the rows that hold any of
 * it (commands, snapshots, packages, its first words) are written so that only
 * this tab can read them (`sealed-rows.ts`). The first snapshot after a
 * document got its password, or lost it, is ALONE in the log
 * (`persistSnapshot(…, { alone })`): nothing written before stays. Where that
 * snapshot cannot be stored `sealStored` encrypts what is there. A row nobody
 * here can read counts as one that is not there. */
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { cutWords } from './first-words';
import { missingIn, type LeftTail } from './log-tail';
import { dropPageNote, openTail, readPageNote, type PageNote } from './page-note';
import { ANSWER_MS, within } from './time-limit';
import {
    isSealed,
    opensHere,
    seal,
    sealCommand,
    sealText,
    unseal,
    unsealCommand,
    unsealText,
    type Sealed,
} from './sealed-rows';

/** The primary database: the first tab's active log, the `archive` ring,
 *  the origin-wide renderer streak. */
export const PRIMARY_DB = 'engine-log';
/** Issue #426 - a tab that does not own the primary log keeps its own
 *  (`engine-log-<tab token>`, same schema); see `tab-session.ts`. */
export const SECONDARY_DB_PREFIX = 'engine-log-';
/* v2 (issue #212): the `packages` store + the snapshots `packageHash` index.
   v3 (issue #388): the `archive` store (the previous session's log, set
   aside at boot until the user recovers or discards it). Issue #426 keeps
   v3: the store is keyed by entry id, so the single `previous` row of #388
   is simply the oldest legacy entry of the new ring. */
const DB_VERSION = 3;
/** The database `getDb()` returns by default - THIS context's active log.
 *  Both the page and the worker call `setActiveLogDb` with the name the
 *  page chose (`tab-session.ts`) before touching the log. */
let activeDbName = PRIMARY_DB;

export function setActiveLogDb(name: string): void {
    activeDbName = name;
}

export function activeLogDb(): string {
    return activeDbName;
}
/** Snapshots retained by `persistSnapshot`; older ones are pruned (§10.2). */
const SNAPSHOTS_KEPT = 3;

interface CommandRow {
    seq: number;
    cmd: Command | Sealed;
    at: number;
    /** See {@link RowKeeping.passwordId}. */
    passwordId?: string;
    /** Issue #1387 - who wrote it ({@link isOfSession}); absent on an older row. */
    session?: string;
}
interface SnapshotRow {
    seq: number;
    bytes: Uint8Array | Sealed;
    /** See {@link RowKeeping.passwordId}. */
    passwordId?: string;
    /** Issue #212 — the detached source package this snapshot names. */
    packageHash?: string;
    /** Issue #315 — wall-clock time (ms since the epoch) the row was
     *  persisted; absent on rows written before it existed. */
    at?: number;
}
interface PackageRow {
    hash: string;
    bytes: Uint8Array | Sealed;
}
/** Issue #212 — the detached package a snapshot is persisted with (issue
 *  #1150: or a picture, or a part of the package): its content key, plus the
 *  bytes when the store does not hold them yet.
 *  Issue #314 — with `bytes` the package is written in the snapshot's
 *  own transaction unless the store already holds it; without, the
 *  store MUST already hold it (else `PackageMissingError`). */
export interface SnapshotPackage {
    hash: string;
    bytes?: Uint8Array;
}

/** Issue #314 — `persistSnapshot` was asked to persist a row naming a
 *  package without its bytes, and the `packages` store does not hold that
 *  package (never committed, garbage-collected, or deleted): the
 *  transaction aborted and NOTHING was written. The caller must forget
 *  that it believed the package stored, so the next snapshot ships the
 *  bytes again. */
export class PackageMissingError extends Error {
    readonly hash: string;
    constructor(hash: string) {
        super(`event log: snapshot names package ${hash}, which the store does not hold`);
        this.name = 'PackageMissingError';
        this.hash = hash;
    }
}
/** Issue #241 — `meta` row: highest command seq deleted by pruning (0 =
 *  the log is complete from the session's first command). */
interface PrunedRow {
    id: 'pruned';
    through: number;
}
const PRUNED_ID = 'pruned';
/** Issue #268 — `meta` row: the seq of the document's pinned base
 *  snapshot (exempt from pruning). */
interface PinnedRow {
    id: 'pinned';
    seq: number;
}
const PINNED_ID = 'pinned';
/** Issue #1150 — `meta` row: the pictures and package parts each retained
 *  snapshot names, by its seq. */
interface PartsRow {
    id: 'parts';
    of: Record<number, string[]>;
}
const PARTS_ID = 'parts';
/** Issue #390 - `meta` row: seqs of commands whose row failed to write. */
interface JournalGapRow {
    id: 'journal-gap';
    seqs: number[];
}
const JOURNAL_GAP_ID = 'journal-gap';
/** Issue #446 — what a row says about the document's password. */
export interface RowKeeping {
    /** A command that brought one, or a snapshot of a document that has one:
     *  the id the page keeps it under (`file-passwords.ts`). */
    passwordId?: string;
    /** The document has one: only this tab can read the row. */
    sealed?: true;
}

/** Issue #1156 - `meta` row: the first words of the document in the log
 *  (`first-words.ts`), by which the recovery bar names it once it is set aside. */
const FIRST_WORDS_ID = 'first-words';
/** Issue #1258 - `meta` row: what the document in the log is called. */
const DOCUMENT_NAME_ID = 'document-name';
/** Issue #1370 - `meta` row: what the page that wrote the log still had when it
 *  went away. */
interface PageTailRow extends Omit<PageNote, 'session'> {
    id: 'page-tail';
}
const PAGE_TAIL_ID = 'page-tail';
/** A row that says something of the document's own. */
interface TextRow {
    id: string;
    text: string | Sealed;
}
/** Issue #268 — options of `persistSnapshot`. */
export interface PersistSnapshotOptions extends RowKeeping {
    /** Make this snapshot the document's pinned base (see the header). */
    pin?: boolean;
    /** Issue #446 — drop every row written before it, in its transaction. */
    alone?: boolean;
    /** Issue #1150 — what the snapshot and its package name. */
    parts?: readonly SnapshotPackage[];
}
/** Issue #212 — snapshots index over `packageHash` (package GC). */
const PACKAGE_INDEX = 'packageHash';

/** One logged command with its log position. */
export interface LoggedCommand extends RowKeeping {
    seq: number;
    cmd: Command;
}

/** Issue #241 — one base a recovery can start from: a persisted snapshot
 *  (replayed with every logged command after `seq`), or — the last
 *  candidate, `seq` 0 with empty bytes — the bare command log. */
export interface RecoveryCandidate extends RowKeeping {
    seq: number;
    snapshot: Uint8Array;
    /** Issue #212 — the detached package the snapshot names, and its
     *  bytes when the `packages` store still holds them (absent → the
     *  engine restores the document and saves through the minimal
     *  writer). */
    packageHash?: string;
    package?: Uint8Array;
    /** Issue #1150 — the pictures and package parts it names, by the keys of
     *  `RecoveryLog.parts`. */
    parts?: string[];
    /** One of them is not there any more. */
    partsMissing?: true;
    /** Issue #268 — every logged command after `seq` is still in the log
     *  (always, except for a pinned base that pruning has passed, and for
     *  the snapshot-less base of a pruned log). A candidate without it is
     *  restored WITHOUT a replay — its gapped tail would replay edits out
     *  of context. Absent = `true`. */
    tailComplete?: boolean;
    /** Issue #268 — this is the document's pinned base snapshot. */
    pinned?: boolean;
    /** Issue #315 — when the snapshot was persisted (ms since the epoch),
     *  so a recovery that loses the edits after it can say since when. */
    takenAt?: number;
}

/** Everything `EngineClient.recover()` hands the respawned worker. */
export interface RecoveryLog {
    /** Newest snapshot first; always ends with the snapshot-less base. */
    candidates: RecoveryCandidate[];
    /** Issue #1150 — the bytes of all `parts` of the candidates. */
    parts?: Map<string, Uint8Array>;
    /** Every retained command row, ascending. Candidate `c` replays the
     *  rows with `seq > c.seq`. */
    commands: LoggedCommand[];
    /** Highest seq already consumed — the recovered worker resumes its
     *  `logSequence` past it, never restarting at 0. */
    lastSeq: number;
    /** Issue #241 — `false` once pruning dropped the session's first
     *  commands (the boot `RENDER_PAGE` among them): the snapshot-less
     *  candidate can then no longer rebuild the document. */
    logComplete: boolean;
    /** Issue #390 — seqs of commands whose row could not be written (the
     *  worker's best-effort `journal-gap` record); the worker counts the
     *  ones that are still missing after the base it restores. */
    journalGapSeqs: number[];
    /** Issue #1128 - the session that wrote it. A log that could not be opened
     *  for a new session still holds the one before. */
    session: string | undefined;
    /** Issue #1258 - what its document is called. */
    documentName?: string;
    /** Issue #1370 - what the page that wrote it had besides. */
    pageTail?: LeftTail;
    /** Issue #446 - some of it is encrypted: its document has a password, or had
     *  one. */
    secret?: true;
}

/** Nothing to recover from. */
export function emptyRecoveryLog(): RecoveryLog {
    return {
        candidates: [{ seq: 0, snapshot: new Uint8Array(0) }],
        commands: [],
        lastSeq: 0,
        logComplete: false,
        journalGapSeqs: [],
        session: undefined,
    };
}

/** Resolve when an `IDBRequest` succeeds; reject on error. */
function reqToPromise<T>(req: IDBRequest<T>): Promise<T> {
    return new Promise<T>((resolve, reject) => {
        req.onsuccess = () => resolve(req.result);
        req.onerror = () => reject(req.error ?? new Error('IndexedDB request failed'));
    });
}

/** Resolve when a transaction commits; reject on error/abort. */
function txDone(tx: IDBTransaction): Promise<void> {
    return new Promise<void>((resolve, reject) => {
        tx.oncomplete = () => resolve();
        tx.onerror = () => reject(tx.error ?? new Error('IndexedDB transaction failed'));
        tx.onabort = () => reject(tx.error ?? new Error('IndexedDB transaction aborted'));
    });
}

function openDb(name: string): Promise<IDBDatabase> {
    return new Promise<IDBDatabase>((resolve, reject) => {
        const open = indexedDB.open(name, DB_VERSION);
        open.onupgradeneeded = () => {
            const db = open.result;
            if (!db.objectStoreNames.contains('commands')) {
                db.createObjectStore('commands', { keyPath: 'seq' });
            }
            const snapshots = db.objectStoreNames.contains('snapshots')
                ? open.transaction!.objectStore('snapshots')
                : db.createObjectStore('snapshots', { keyPath: 'seq' });
            if (!snapshots.indexNames.contains(PACKAGE_INDEX)) {
                snapshots.createIndex(PACKAGE_INDEX, 'packageHash');
            }
            if (!db.objectStoreNames.contains('meta')) {
                db.createObjectStore('meta', { keyPath: 'id' });
            }
            if (!db.objectStoreNames.contains('packages')) {
                db.createObjectStore('packages', { keyPath: 'hash' });
            }
            if (!db.objectStoreNames.contains(ARCHIVE_STORE)) {
                db.createObjectStore(ARCHIVE_STORE, { keyPath: 'id' });
            }
        };
        open.onsuccess = () => {
            const db = open.result;
            /* A newer tab upgrading the schema must not be blocked by this
               connection: let go, the next call re-opens. */
            db.onversionchange = () => {
                db.close();
                dbPromises.delete(name);
            };
            resolve(db);
        };
        open.onerror = () => reject(open.error ?? new Error('IndexedDB open failed'));
        open.onblocked = () => reject(new Error('IndexedDB open blocked by another connection'));
    });
}

/** Lazily opened, cached connections - shared by every export below. */
const dbPromises = new Map<string, Promise<IDBDatabase>>();

function getDb(name: string = activeDbName): Promise<IDBDatabase> {
    const existing = dbPromises.get(name);
    if (existing) return existing;
    const opening = openDb(name);
    const answer = within(ANSWER_MS, `opening ${name}`, opening);
    dbPromises.set(name, answer);
    /* A failed open must not poison later calls. One that says nothing (#1128)
       does until it answers: nobody waits for it a second time. */
    const settle = (db?: Promise<IDBDatabase>): void => {
        if (dbPromises.get(name) !== answer) return;
        if (db) dbPromises.set(name, db);
        else dbPromises.delete(name);
    };
    opening.then(
        () => settle(opening),
        () => settle(),
    );
    return answer;
}

/** Open the event log for a fresh session: record which document it belongs
 *  to and drop every row a previous session left behind. `logSequence`
 *  restarts at 0 per worker boot, so surviving stale rows would be upserted
 *  over piecemeal and leak another session's commands into the next recovery
 *  tail. Crash recovery WITHIN a session never re-opens the log (the RECOVER
 *  path resumes the sequence past what is persisted), so this clear cannot
 *  eat a live session's history. */
export async function openEventLog(documentId: string, session: string = newId()): Promise<void> {
    const db = await getDb();
    const tx = db.transaction(['commands', 'snapshots', 'meta', 'packages'], 'readwrite');
    tx.objectStore('commands').clear();
    tx.objectStore('snapshots').clear();
    tx.objectStore('packages').clear();
    tx.objectStore('meta').put({ id: 'document', documentId, openedAt: Date.now(), session });
    tx.objectStore('meta').put({ id: PRUNED_ID, through: 0 } satisfies PrunedRow);
    tx.objectStore('meta').delete(PINNED_ID);
    tx.objectStore('meta').delete(PARTS_ID);
    tx.objectStore('meta').delete(JOURNAL_GAP_ID);
    tx.objectStore('meta').delete(FIRST_WORDS_ID);
    tx.objectStore('meta').delete(DOCUMENT_NAME_ID);
    tx.objectStore('meta').delete(PAGE_TAIL_ID);
    tx.objectStore('meta').delete(RESTORED_ID);
    /* Issue #388 - a freshly opened log describes a document that equals
       what is on screen (nothing to lose yet). */
    tx.objectStore('meta').put({ id: CLEAN_ID, clean: true, at: Date.now() } satisfies CleanRow);
    await txDone(tx);
    writesFor = session;
}

/** Issue #1128 - how the log becomes a session's own. */
export interface LogStart {
    session: string;
    /** It could not be looked into when the page started, so nobody knows what
     *  it holds. */
    unread: boolean;
    /** Issue #1370 - then: what the page before this one left (a worker cannot
     *  read it). */
    note?: PageNote;
}

/** Make the log `start.session`'s. Opening it clears it: unsaved edits nobody
 *  could look at are set aside first. */
export async function startLog(documentId: string, start: LogStart): Promise<void> {
    if (start.unread) {
        const { note } = start;
        const left = await inspectActiveLog(activeDbName, note);
        if (left.clean === false && left.hasContent) await archiveLog(activeDbName, { note });
    }
    await openEventLog(documentId, start.session);
}

/* The session this worker writes for. One that was stopped runs on for a while
   (Chrome: two seconds), when the log may be another session's already: a
   snapshot of this one would take the place of its document, a letter typed here
   would stand in it. */
let writesFor: string | undefined;

/** The log goes on with `session`, which a recovery has read from it. */
export function continueLog(session: string | undefined): void {
    writesFor = session;
}

/** The session that the `document` row of a log names. */
const sessionOf = (document: unknown): string | undefined =>
    (document as { session?: string } | undefined)?.session;

/** Aborts `tx` when the log is another session's by now; `why` says so then. */
function onlyForThisSession(tx: IDBTransaction): { why?: Error } {
    const aborted: { why?: Error } = {};
    const whose = tx.objectStore('meta').get('document');
    whose.onsuccess = () => {
        if (writesFor === undefined || sessionOf(whose.result) === writesFor) return;
        aborted.why = new Error('the event log is another session’s by now');
        tx.abort();
    };
    return aborted;
}

/** Issue #1387 - whether a command belongs to the log whose `document` row this is. Its
 *  writer does not ask, as a snapshot does: the row would not be stored before the next
 *  command runs, and a crash would take it along. So whoever reads the log asks. */
const isOfSession = ({ session }: CommandRow, document: unknown): boolean =>
    session === undefined || session === sessionOf(document);

/** Changes what the log says about its session. */
async function mark(change: (meta: IDBObjectStore) => void): Promise<void> {
    const db = await getDb();
    const tx = db.transaction('meta', 'readwrite');
    const aborted = onlyForThisSession(tx);
    change(tx.objectStore('meta'));
    await stands(tx, aborted);
}

/** `txDone`, which says why {@link onlyForThisSession} or the caller took `tx` back. */
async function stands(tx: IDBTransaction, aborted: { why?: Error }): Promise<void> {
    try {
        await txDone(tx);
    } catch (e: unknown) {
        throw aborted.why ?? e;
    }
}

/* ===================================================================
   Issue #388 - the `clean` marker and the archived previous session.

   A plain reload starts a new session, and `openEventLog` clears the log
   - so a user who edited, never saved and reloaded lost the edits. The
   `meta` row `clean` records whether the document in the log equals
   what the user last saved (or opened / seeded): the worker flips it to
   `false` on the first document edit and back to `true` on a
   successful `SaveDocx`, an opened / closed / seeded document and an
   empty log. At boot, a log whose marker says "not clean" is not simply
   cleared: it is copied into the `archive` ring first (`archiveLog`)
   and offered back to the user (`restoreArchive` / `discardArchive`).
   Issue #426: the ring keeps the newest 3 entries, each with a decision
   state, and lives in the primary database; every tab's ACTIVE log is its
   own database (`tab-session.ts`).
   Rows from before this marker have none, which reads as "unknown" =
   nothing to offer.
   =================================================================== */

interface CleanRow {
    id: 'clean';
    clean: boolean;
    at: number;
}
const CLEAN_ID = 'clean';
const ARCHIVE_STORE = 'archive';
/** Issue #426 - sessions kept aside, newest N. */
export const ARCHIVE_RING_SIZE = 3;

/** The `meta` rows an archived session carries back with it. */
const ARCHIVED_META_IDS = [
    'document',
    PRUNED_ID,
    PINNED_ID,
    PARTS_ID,
    CLEAN_ID,
    JOURNAL_GAP_ID,
    FIRST_WORDS_ID,
    DOCUMENT_NAME_ID,
    PAGE_TAIL_ID,
];

/** Issue #443 - in a log brought back from the archive: the entry it came from,
 *  which this log therefore stands for. The two may lie in two databases, so no
 *  transaction takes both. */
interface RestoredRow {
    id: 'restored-from';
    entry: string;
}
const RESTORED_ID = 'restored-from';

/** The stores of the live session. */
const ACTIVE_STORES = ['commands', 'snapshots', 'packages', 'meta'] as const;

/** Issue #426 - whether the user has seen the offer and moved on:
 *  `undecided` = never offered, or offered and still open; `seen` = the
 *  banner was dismissed without a decision. A full ring evicts `seen`
 *  entries (oldest first) before it touches an `undecided` one. */
export type ArchiveDecision = 'undecided' | 'seen';

/** The rows of a log that hold the document. */
interface LogRows {
    commands: CommandRow[];
    snapshots: SnapshotRow[];
    packages: PackageRow[];
}
const LOG_STORES = ['commands', 'snapshots', 'packages'] as const;

/** What the ring has to know of the log of an entry. */
interface LogSummary {
    commandCount: number;
    /** The number of the last command. */
    lastSeq: number | undefined;
    /** Issue #446 - whoever has one of these keys can bring the session back;
     *  absent: everybody. */
    keys?: string[];
}

/** An entry of the ring. Its log is beside it, each row under a key of its own
 *  ({@link ArchivedLogRow}): Chrome takes no value over 127 MiB, and a log with many
 *  pictures is larger than that (issue #1404). */
interface ArchiveRow extends LogSummary {
    id: string;
    /** When the session was set aside (ms since the epoch). */
    archivedAt: number;
    /** Issue #443 - see {@link ArchiveInfo.closedAt}. */
    closedAt?: number;
    /** When the archived log's last document edit was logged. */
    lastEditAt: number | undefined;
    /** Issue #426 - per-entry decision state. Absent on a #388 row. */
    decision?: ArchiveDecision;
    /** Issue #1022 - see {@link ArchiveInfo.replaced}. */
    replaced?: boolean;
    /** Issue #653 - see {@link ArchiveInfo.gaveWay}. */
    gaveWay?: number;
    meta: Array<Record<string, unknown>>;
}

/** An entry that was set aside before #1404: one value, its log in it. */
type WholeEntry = Omit<ArchiveRow, keyof LogSummary> & LogRows;

/** A row of the log of `entry`, in the same store. */
interface ArchivedLogRow {
    id: [entry: string, store: (typeof LOG_STORES)[number], key: number | string];
    row: CommandRow | SnapshotRow | PackageRow;
}

/** The entries of the ring without their logs: an array sorts behind any string. */
const getEntries = (store: IDBObjectStore): IDBRequest<Array<ArchiveRow | WholeEntry>> =>
    store.getAll(IDBKeyRange.upperBound([], true));

const logOf = (entry: string): IDBKeyRange => IDBKeyRange.bound([entry], [entry, []]);

const inOneValue = (entry: ArchiveRow | WholeEntry): entry is WholeEntry => 'commands' in entry;

/** Written again, an entry in one value keeps its log. */
const withSummary = (entry: ArchiveRow | WholeEntry): ArchiveRow =>
    inOneValue(entry) ? { ...entry, ...summaryOf(entry) } : entry;

function summaryOf(log: LogRows): LogSummary {
    const { commands } = log;
    const keys = keysOf(log);
    return {
        commandCount: commands.length,
        lastSeq: commands.at(-1)?.seq,
        ...(keys === undefined ? {} : { keys }),
    };
}

/** See {@link LogSummary.keys}: one snapshot is enough, of the commands alone none
 *  may be missing. */
function keysOf({ commands, snapshots }: LogRows): string[] | undefined {
    const whole = snapshots.length > 0;
    const rows: object[] = whole ? snapshots.map((s) => s.bytes) : commands.map((c) => c.cmd);
    const sealed = rows.filter(isSealed);
    const keys = [...new Set(sealed.map(({ sealedBy }) => sealedBy))];
    if (whole) return sealed.length < rows.length ? undefined : keys;
    return keys.length === 0 ? undefined : keys.length === 1 ? keys : [];
}

/** Issue #446 - whether this tab can bring the session back. One with a password
 *  belongs to the tab it was open in, which the browser may reopen. */
const isReadable = ({ keys }: ArchiveRow): boolean =>
    keys === undefined || keys.some((sealedBy) => opensHere({ sealedBy }));

/** All or nothing (issue #1404): where `put` throws, for want of memory to copy the
 *  row, the browser does what the transaction was asked for before, a deletion too.
 *  (A row that is too large is found out later, and aborts the transaction.) */
function putOrAbort(store: IDBObjectStore, row: object): void {
    try {
        store.put(row);
    } catch (e: unknown) {
        store.transaction.abort();
        throw e;
    }
}

function putEntry(store: IDBObjectStore, entry: ArchiveRow, log: LogRows): void {
    putOrAbort(store, entry);
    for (const name of LOG_STORES) {
        for (const row of log[name]) {
            const key = 'hash' in row ? row.hash : row.seq;
            putOrAbort(store, { id: [entry.id, name, key], row } satisfies ArchivedLogRow);
        }
    }
}

function deleteEntry(store: IDBObjectStore, id: string): void {
    store.delete(id);
    store.delete(logOf(id));
}

/** What `inspectActiveLog` reports about the log a previous page
 *  generation left behind. */
export interface ActiveLogStatus {
    /** `false` = the marker says the log holds unsaved edits; `undefined`
     *  = no marker (a log from before #388, or no log at all). */
    clean: boolean | undefined;
    /** The log holds at least one command row or snapshot. */
    hasContent: boolean;
    /** When the marker last changed. */
    at: number | undefined;
}

/** A previous session held back for the user's decision. */
export interface ArchiveInfo {
    /** Issue #426 - the ring entry's id (`recoverPreviousSession(id)`). */
    id: string;
    /** When it became an offer. */
    archivedAt: number;
    /** Issue #443 - when its page was last there: the order of the offers. */
    closedAt: number;
    lastEditAt: number | undefined;
    commandCount: number;
    decision: ArchiveDecision;
    /** Issue #1022 - no unsaved edits: a document that New, Close or Open
     *  replaced after it was saved as a download. */
    replaced?: true;
    /** Issue #1156 - the first words of the document; '' = it has no text.
     *  Absent on a session logged before they were noted. */
    firstWords?: string;
    /** Issue #1258 - what the document is called, when it has a name. */
    documentName?: string;
    /** Issue #1370 - its page went away with changes nobody can bring back. */
    lastWordsMissing?: true;
    /** Issue #653 - how many sessions with unsaved edits nobody had decided on
     *  the full ring gave up for this one. */
    gaveWay?: number;
    /** Issue #443 - on the first offer: how many older sessions wait until one of
     *  these is decided on. */
    waiting?: number;
}

/** Persist the clean marker (the worker's off-critical-path write). */
export const writeCleanMarker = (clean: boolean): Promise<void> =>
    mark((meta) => meta.put({ id: CLEAN_ID, clean, at: Date.now() } satisfies CleanRow));

type Secret = Pick<RowKeeping, 'sealed'>;

async function writeText(id: string, value: string | undefined, by: Secret): Promise<void> {
    const text = by.sealed && value !== undefined ? await sealText(value) : value;
    await mark((meta) =>
        text === undefined ? meta.delete(id) : meta.put({ id, text } satisfies TextRow),
    );
}

/** Issue #1156 - note the first words of the document in the log. */
export const writeFirstWords = (words: string, by: Secret = {}): Promise<void> =>
    writeText(FIRST_WORDS_ID, words, by);

/** Issue #1258 - note what the document is called; `undefined`: nothing yet. */
export const writeDocumentName = (name: string | undefined, by: Secret = {}): Promise<void> =>
    writeText(DOCUMENT_NAME_ID, name, by);

/** Issue #1128 - the session whose log this is. */
export async function loadLogSession(): Promise<string | undefined> {
    const db = await getDb();
    const req = db.transaction('meta', 'readonly').objectStore('meta').get('document');
    return sessionOf(await reqToPromise(req));
}

/** The persisted clean marker (`undefined` = none). */
export async function loadCleanMarker(): Promise<boolean | undefined> {
    const db = await getDb();
    const tx = db.transaction('meta', 'readonly');
    const req = tx.objectStore('meta').get(CLEAN_ID);
    await txDone(tx);
    const row = req.result as Partial<CleanRow> | undefined;
    return typeof row?.clean === 'boolean' ? row.clean : undefined;
}

/** Issue #1370 - what the page of log `name` noted when it went (`page-note.ts`),
 *  if the log, whose `document` row this is, is still that page's. Whoever reads a
 *  log asks for it: the log may say that all is saved, and hold nothing of what was
 *  typed. */
function notedBeside(
    name: string,
    document: unknown,
    note: PageNote | undefined = readPageNote(name),
): PageTailRow | undefined {
    if (note === undefined) return undefined;
    const { session, ...tail } = note;
    if (sessionOf(document) === session) return { id: PAGE_TAIL_ID, ...tail };
    dropPageNote(name);
    return undefined;
}

/** It has been taken into a recovery, which may not come to its end: the next one
 *  goes without, or with what the page of this one leaves. */
export async function dropPageTail(): Promise<void> {
    dropPageNote(activeDbName);
    const db = await getDb();
    const tx = db.transaction('meta', 'readwrite');
    tx.objectStore('meta').delete(PAGE_TAIL_ID);
    await txDone(tx);
}

/** Look at the active log WITHOUT touching it (boot, before `INIT`). */
export async function inspectActiveLog(
    name: string = activeDbName,
    note?: PageNote,
): Promise<ActiveLogStatus> {
    const db = await getDb(name);
    const tx = db.transaction(['commands', 'snapshots', 'meta'], 'readonly');
    const cmds = tx.objectStore('commands').count();
    const snaps = tx.objectStore('snapshots').count();
    const tails = tx.objectStore('meta').count(PAGE_TAIL_ID);
    const document = tx.objectStore('meta').get('document');
    const marker = tx.objectStore('meta').get(CLEAN_ID);
    await txDone(tx);
    const row = marker.result as Partial<CleanRow> | undefined;
    const noted = notedBeside(name, document.result, note) !== undefined;
    return {
        clean: noted ? false : typeof row?.clean === 'boolean' ? row.clean : undefined,
        hasContent: noted || cmds.result + snaps.result + tails.result > 0,
        at: typeof row?.at === 'number' ? row.at : undefined,
    };
}

/** Issue #446 - whether this tab can bring back the log of database `name`. A
 *  log holds rows of one kind, so the newest one tells. */
export async function isLogReadable(name: string = activeDbName): Promise<boolean> {
    const db = await getDb(name);
    const tx = db.transaction(['commands', 'snapshots', 'meta'], 'readonly');
    const document = tx.objectStore('meta').get('document');
    const cmd = tx.objectStore('commands').openCursor(null, 'prev');
    cmd.onsuccess = () => {
        const cursor = cmd.result;
        if (cursor && !isOfSession(cursor.value as CommandRow, document.result)) cursor.continue();
    };
    const shot = tx.objectStore('snapshots').openCursor(null, 'prev');
    await txDone(tx);
    const newest =
        (shot.result?.value as SnapshotRow | undefined)?.bytes ??
        (cmd.result?.value as CommandRow | undefined)?.cmd;
    return newest === undefined || opensHere(newest);
}

/** Issue #649 - options of `archiveLog`. */
export interface ArchiveLogOptions {
    /** The entry a session restore is about to swap in (and so drop from
     *  the ring): never evicted to make room, and not counted against
     *  `ARCHIVE_RING_SIZE` - the session it replaces takes its place. */
    leaving?: string;
    /** Issue #1404 - no offer goes for this one: the caller moves those out that are
     *  too many. */
    spare?: boolean;
    /** Issue #1022 - the document was saved, as a download, before another
     *  one took its place. The ring holds ONE such entry, the latest, and
     *  gives it up before any session with unsaved edits. */
    replaced?: boolean;
    /** Issue #443 - nobody writes `source` any more, and it is the primary
     *  database, which cannot be deleted: empty it in the same transaction. */
    empty?: boolean;
    /** Issue #443 - when the page of a tab that is gone was last there. */
    closedAt?: number;
    /** Issue #1370 - what the last page of `source` noted, for the worker, which
     *  cannot read it itself. */
    note?: PageNote | undefined;
}

/** The latest closed first. */
const closedAt = (r: ArchiveRow): number => r.closedAt ?? r.archivedAt;
const latestFirst = (a: ArchiveRow, b: ArchiveRow): number =>
    closedAt(b) - closedAt(a) || (b.lastEditAt ?? 0) - (a.lastEditAt ?? 0);

/** A short id no other row, and no other session, has. */
export function newId(): string {
    return `${Date.now().toString(36)}-${Math.random().toString(36).slice(2, 8)}`;
}

/** Is it the same session with nothing done since, set aside twice? A start
 *  that fails (the engine file could not be fetched) leaves the log it set
 *  aside in place, and the next start sets it aside again (issue #1098). */
function sameSession(a: ArchiveRow, b: ArchiveRow): boolean {
    const session = (r: ArchiveRow): unknown => r.meta.find((m) => m['id'] === 'document')?.['session'];
    return session(a) !== undefined && session(a) === session(b) && a.lastSeq === b.lastSeq;
}

/** Issue #426 - copy the log of database `source` (default: this
 *  context's active one) into a NEW entry of the `archive` ring, which
 *  lives in the primary database whichever tab it came from. Resolves
 *  with the new entry's id once committed, so the caller may then let
 *  `INIT` clear the source (or delete it). A full ring evicts per
 *  `ARCHIVE_RING_SIZE`, never `opts.leaving`. */
export async function archiveLog(
    source: string = activeDbName,
    opts: ArchiveLogOptions = {},
): Promise<string> {
    const db = await getDb(source);
    const read = db.transaction(ACTIVE_STORES, 'readonly');
    const cmdReq = read.objectStore('commands').getAll();
    const snapReq = read.objectStore('snapshots').getAll();
    const pkgReq = read.objectStore('packages').getAll();
    const metaReqs = ARCHIVED_META_IDS.map((id) => read.objectStore('meta').get(id));
    const documentReq = read.objectStore('meta').get('document');
    const restoredReq = read.objectStore('meta').get(RESTORED_ID);
    await txDone(read);
    const commands = (cmdReq.result as CommandRow[]).filter((row) =>
        isOfSession(row, documentReq.result),
    );
    const log: LogRows = {
        commands,
        snapshots: snapReq.result as SnapshotRow[],
        packages: pkgReq.result as PackageRow[],
    };
    const noted = notedBeside(source, documentReq.result, opts.note);
    const now = Date.now();
    const row: ArchiveRow = {
        id: `a-${newId()}`,
        archivedAt: now,
        ...(opts.closedAt === undefined ? {} : { closedAt: opts.closedAt }),
        lastEditAt: commands.at(-1)?.at,
        decision: 'undecided',
        ...(opts.replaced ? { replaced: true } : {}),
        ...summaryOf(log),
        meta: metaReqs
            .map((r) => r.result as Record<string, unknown> | undefined)
            .filter((r) => noted === undefined || r?.['id'] !== PAGE_TAIL_ID)
            .concat(noted && { ...noted })
            .filter((r): r is Record<string, unknown> => r !== undefined),
    };
    const primary = await getDb(PRIMARY_DB);
    const write = primary.transaction(
        opts.empty ? [ARCHIVE_STORE, ...ACTIVE_STORES] : ARCHIVE_STORE,
        'readwrite',
    );
    const store = write.objectStore(ARCHIVE_STORE);
    putEntry(store, row, log);
    if (opts.empty) {
        for (const name of LOG_STORES) write.objectStore(name).clear();
        const meta = write.objectStore('meta');
        for (const id of [...ARCHIVED_META_IDS, RESTORED_ID]) meta.delete(id);
        meta.put({ id: CLEAN_ID, clean: true, at: now } satisfies CleanRow);
    }
    /* The entry this session was brought back from, and what was given up. */
    const settled = new Set([(restoredReq.result as RestoredRow | undefined)?.entry, ...givenUp()]);
    /* Ring eviction, in the same transaction as the new entry. */
    const all = getEntries(store);
    all.onsuccess = () => {
        const stale = (r: ArchiveRow): boolean =>
            r.id !== row.id &&
            r.id !== opts.leaving &&
            ((opts.replaced === true && r.replaced === true) ||
                settled.has(r.id) ||
                sameSession(r, row));
        const found = all.result.map(withSummary);
        /* Issue #1370 - what its page noted went with the first copy. */
        const tail = found
            .filter((r) => !settled.has(r.id) && r.id !== row.id && sameSession(r, row))
            .flatMap(({ meta }) => meta.filter((m) => m['id'] === PAGE_TAIL_ID))[0];
        if (tail && !row.meta.some((m) => m['id'] === PAGE_TAIL_ID)) {
            row.meta.push(tail);
            store.put(row);
        }
        for (const r of found.filter(stale)) deleteEntry(store, r.id);
        const rows = found.filter((r) => !stale(r));
        const leaving = rows.some((r) => r.id === opts.leaving) ? 1 : 0;
        const over = rows.length - leaving - ARCHIVE_RING_SIZE;
        const order = (r: ArchiveRow): number =>
            !isReadable(r) ? -1 : r.replaced ? 0 : r.decision === 'seen' ? 1 : 2;
        /* One that nobody here can read takes the place of no other (#446). */
        const victims = [...rows]
            .filter(
                (r) => r.id !== opts.leaving && (r.id !== row.id || r.replaced || !isReadable(r)),
            )
            .filter((r) => !opts.spare || order(r) < 1)
            .sort((x, y) => order(x) - order(y) || latestFirst(y, x))
            .slice(0, Math.max(0, over));
        for (const v of victims) {
            console.warn(
                `[event-log] archive ring full: dropping the ${v.decision ?? 'undecided'} ` +
                    `session set aside at ${new Date(v.archivedAt).toISOString()}`,
            );
            deleteEntry(store, v.id);
        }
        /* Issue #653 - the offer says so (`previousSessionNotice`). */
        const gaveWay = victims.filter((r) => order(r) === 2).length;
        if (gaveWay > 0 && !row.replaced) store.put({ ...row, gaveWay });
    };
    await txDone(write);
    if (noted) dropPageNote(source);
    return row.id;
}

const textOf = async (row: unknown): Promise<string | undefined> =>
    row === undefined ? undefined : unsealText((row as TextRow).text);

/** By what the user knows the document again, and whether all of it is there. */
async function namesOf({ meta }: ArchiveRow): Promise<Partial<ArchiveInfo>> {
    const text = (id: string) => textOf(meta.find((m) => m['id'] === id));
    const left = meta.find((m) => m['id'] === PAGE_TAIL_ID) as PageTailRow | undefined;
    const [noted, documentName, tail] = await Promise.all([
        text(FIRST_WORDS_ID),
        text(DOCUMENT_NAME_ID),
        left && openTail(left),
    ]);
    /* Issue #1370 - the engine had read nothing of it yet. */
    const firstWords = noted || (tail && typedIn(tail)) || noted;
    return {
        ...(firstWords === undefined ? {} : { firstWords }),
        ...(documentName === undefined ? {} : { documentName }),
        ...(tail && missingIn(tail) > 0 ? { lastWordsMissing: true as const } : {}),
    };
}

/** What was typed in the commands a page left. */
function typedIn({ rows, unrun }: LeftTail): string {
    const texts = [...rows, ...unrun].map(({ cmd }) =>
        cmd?.type === 'INSERT_TEXT' ? cmd.text : cmd?.type === 'SPLIT_PARAGRAPH' ? ' ' : '',
    );
    return cutWords(texts.join(''));
}

/** The archived previous sessions waiting for a decision, newest first, as far
 *  as this tab can read them. */
export async function listArchive(): Promise<ArchiveInfo[]> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction(ARCHIVE_STORE, 'readonly');
    const req = getEntries(tx.objectStore(ARCHIVE_STORE));
    await txDone(tx);
    const gone = givenUp();
    const offers = req.result
        .map(withSummary)
        .filter((row) => !gone.includes(row.id) && isReadable(row))
        .sort(latestFirst);
    return Promise.all(
        offers.map(async (row) => ({
            id: row.id,
            archivedAt: row.archivedAt,
            closedAt: closedAt(row),
            lastEditAt: row.lastEditAt,
            commandCount: row.commandCount,
            decision: row.decision ?? 'undecided',
            ...(row.replaced ? { replaced: true as const } : {}),
            ...(await namesOf(row)),
            ...(row.gaveWay ? { gaveWay: row.gaveWay } : {}),
        })),
    );
}

/** Issue #443 - a session nobody has decided on is given up without having been
 *  an offer: the latest offer says so. */
export async function noteGaveWay(): Promise<void> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction(ARCHIVE_STORE, 'readwrite');
    const store = tx.objectStore(ARCHIVE_STORE);
    const all = getEntries(store);
    all.onsuccess = () => {
        const [latest] = all.result
            .map(withSummary)
            .filter((r) => !r.replaced && isReadable(r))
            .sort(latestFirst);
        if (latest) store.put({ ...latest, gaveWay: (latest.gaveWay ?? 0) + 1 });
    };
    await txDone(tx);
}

/** Issue #426 - mark entries as seen-and-dismissed (the banner's
 *  Dismiss): they stay offered at the next boot but are evicted first. */
export async function markArchiveSeen(ids: string[]): Promise<void> {
    if (ids.length === 0) return;
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction(ARCHIVE_STORE, 'readwrite');
    const store = tx.objectStore(ARCHIVE_STORE);
    for (const id of ids) {
        const req = store.get(id);
        req.onsuccess = () => {
            const row = req.result as ArchiveRow | WholeEntry | undefined;
            if (row) store.put({ ...row, decision: 'seen' });
        };
    }
    await txDone(tx);
}

/** Make archive entry `id` (default: the newest) the log of database `into`
 *  (default: the ACTIVE one of this context). The stores are replaced in one
 *  transaction, and the entry goes in the same one, or, from the database of
 *  another tab, right behind it: the log then says where it came from (issue
 *  #443), so a page that dies in between does not offer the session twice.
 *  Resolves `false` when there is no such entry; rejects when nothing was
 *  replaced. */
export async function restoreArchive(id?: string, into = activeDbName): Promise<boolean> {
    const target = id ?? (await listArchive())[0]?.id;
    if (target === undefined) return false;
    const primary = await getDb(PRIMARY_DB);
    const read = primary.transaction(ARCHIVE_STORE, 'readonly');
    const req = read.objectStore(ARCHIVE_STORE).get(target);
    const logReq = read.objectStore(ARCHIVE_STORE).getAll(logOf(target));
    await txDone(read);
    const entry = req.result as ArchiveRow | WholeEntry | undefined;
    if (!entry) return false;
    const log = inOneValue(entry)
        ? LOG_STORES.flatMap((name) => entry[name].map((row) => ({ name, row })))
        : (logReq.result as ArchivedLogRow[]).map(({ id: [, name], row }) => ({ name, row }));
    const db = await getDb(into);
    const here = db === primary;
    const tx = db.transaction(
        here ? [...ACTIVE_STORES, ARCHIVE_STORE] : [...ACTIVE_STORES],
        'readwrite',
    );
    for (const name of LOG_STORES) tx.objectStore(name).clear();
    const meta = tx.objectStore('meta');
    for (const mid of ARCHIVED_META_IDS) meta.delete(mid);
    for (const { name, row } of log) putOrAbort(tx.objectStore(name), row);
    for (const m of entry.meta) meta.put(m);
    /* A session restored from the archive is, by construction, one that
       had unsaved edits (or one that may be in no file, issue #1022). */
    meta.put({ id: CLEAN_ID, clean: false, at: Date.now() } satisfies CleanRow);
    if (here) deleteEntry(tx.objectStore(ARCHIVE_STORE), target);
    else meta.put({ id: RESTORED_ID, entry: target } satisfies RestoredRow);
    await txDone(tx);
    if (!here) {
        /* The session is back, whatever becomes of its entry. */
        noteGivenUp([...givenUp(), target]);
        await deleteGivenUp().catch((e: unknown) =>
            console.warn('[event-log] a restored session is still in the archive', e),
        );
    }
    return true;
}

/* What the user gave up (Discard) is noted in `localStorage`, which has it when
   the call returns: the browser deletes in its own time, a minute on a busy disk,
   and a page that is closed or reloaded meanwhile takes the deletion with it. The
   offer would be back at the next start, which now finishes the job
   (`deleteGivenUp`). A worker has no such storage and decides nothing. */
const GIVEN_UP_KEY = 'nge.archive-given-up';

function givenUp(): string[] {
    try {
        const ids: unknown = JSON.parse(globalThis.localStorage?.getItem(GIVEN_UP_KEY) ?? '[]');
        return Array.isArray(ids) ? ids.filter((id) => typeof id === 'string') : [];
    } catch {
        return [];
    }
}

function noteGivenUp(ids: readonly string[]): void {
    try {
        if (ids.length > 0) globalThis.localStorage?.setItem(GIVEN_UP_KEY, JSON.stringify(ids));
        else globalThis.localStorage?.removeItem(GIVEN_UP_KEY);
    } catch {
        /* storage blocked: the deletion alone has to do */
    }
}

/** Delete the entries that were given up. */
export async function deleteGivenUp(): Promise<void> {
    const ids = givenUp();
    if (ids.length === 0) return;
    await deleteEntries(ids);
    noteGivenUp(givenUp().filter((id) => !ids.includes(id)));
}

async function deleteEntries(ids: readonly string[]): Promise<void> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction(ARCHIVE_STORE, 'readwrite');
    for (const id of ids) deleteEntry(tx.objectStore(ARCHIVE_STORE), id);
    await txDone(tx);
}

/** Throw archive entry `id` away (the user chose Discard); without an id,
 *  the newest entry. With an id it is decided when the call returns; when the
 *  browser then refuses to delete it, the entry is back and the promise says
 *  why. */
export async function discardArchive(id?: string): Promise<void> {
    const target = id ?? (await listArchive())[0]?.id;
    if (target === undefined) return;
    noteGivenUp([...givenUp(), target]);
    try {
        await deleteEntries([target]);
    } finally {
        noteGivenUp(givenUp().filter((other) => other !== target));
    }
}

/** Issue #426 - delete a (secondary) tab database whose tab is gone. */
export async function deleteLogDb(name: string): Promise<void> {
    if (name === PRIMARY_DB) return;
    const pending = dbPromises.get(name);
    dbPromises.delete(name);
    if (pending) (await pending.catch(() => undefined))?.close();
    await new Promise<void>((resolve) => {
        const req = indexedDB.deleteDatabase(name);
        req.onsuccess = req.onerror = req.onblocked = () => resolve();
    });
}

/** Issue #426 - names of the secondary tab databases that exist. */
export async function listSecondaryDbs(): Promise<string[]> {
    try {
        const dbs = await within(ANSWER_MS, 'the list of databases', indexedDB.databases());
        return dbs
            .map((d) => d.name ?? '')
            .filter((n) => n.startsWith(SECONDARY_DB_PREFIX));
    } catch {
        return [];
    }
}

/** Append one dispatched command to the durable log. */
export async function appendCommand(
    seq: number,
    cmd: Command,
    { sealed, ...told }: RowKeeping = {},
): Promise<void> {
    const kept = sealed ? await sealCommand(cmd) : cmd;
    const db = await getDb();
    const tx = db.transaction('commands', 'readwrite');
    const row: CommandRow = { seq, cmd: kept, at: Date.now(), ...told };
    if (writesFor !== undefined) row.session = writesFor;
    const added = tx.objectStore('commands').add(row);
    /* Issue #98 - it needs nothing more from this thread, which may be dead (or
       busy) before the browser would have asked. */
    tx.commit();
    try {
        await txDone(tx);
    } catch (e: unknown) {
        if (added.error?.name !== 'ConstraintError') throw e;
        await takeNumber(db, row);
    }
}

/** Issue #1290 - the number of `row` is taken: by the row itself, stored once before,
 *  or by one of another session, whose worker ran on when its page went. This session's
 *  row goes over it, that one's own may not come back over ours: so rare that it may
 *  ask whose log it is. */
async function takeNumber(db: IDBDatabase, row: CommandRow): Promise<void> {
    const tx = db.transaction(['commands', 'meta'], 'readwrite');
    const aborted = onlyForThisSession(tx);
    tx.objectStore('commands').put(row);
    await stands(tx, aborted);
}

/** Issue #390 - best-effort record of the command seqs whose row could not
 *  be written, so a later recovery can report the gap. Lives in `meta`,
 *  which may keep working when the `commands` store does not. */
export const writeJournalGap = (seqs: number[]): Promise<void> =>
    mark((meta) => meta.put({ id: JOURNAL_GAP_ID, seqs } satisfies JournalGapRow));

/** Issue #390 - every missing row landed after all: forget the gap. */
export const clearJournalGap = (): Promise<void> => mark((meta) => meta.delete(JOURNAL_GAP_ID));

/** Issue #446 — a snapshot is encrypted before its transaction starts, and
 *  transactions run in the order they are started in: this one is started once
 *  the snapshots in front are encrypted. One that is alone would otherwise take
 *  a newer one out. */
let snapshotsReady: Promise<unknown> = Promise.resolve();

function inOrder<T>(encrypt: () => Promise<T>): Promise<T> {
    const ready = snapshotsReady.then(encrypt);
    snapshotsReady = ready.catch(() => undefined);
    return ready;
}

/** Issue #1150 — store a part ahead of the snapshot that will name it, so that
 *  fifty photos do not go to the storage in one piece. In front of a snapshot
 *  that is alone it is gone again. */
export async function storePart(
    { hash, bytes }: Required<SnapshotPackage>,
    { sealed }: Pick<RowKeeping, 'sealed'> = {},
): Promise<void> {
    const kept = await inOrder(async () => (sealed ? seal(bytes) : bytes));
    const db = await getDb();
    const tx = db.transaction(['meta', 'packages'], 'readwrite');
    const aborted = onlyForThisSession(tx);
    tx.objectStore('packages').put({ hash, bytes: kept } satisfies PackageRow);
    try {
        await txDone(tx);
    } catch (e: unknown) {
        throw aborted.why ?? e;
    }
}

/** Persist an engine snapshot, pruning all but the newest `SNAPSHOTS_KEPT`.
 *  Issue #212 — `pkg` names the detached source package the snapshot was
 *  taken without; its bytes (first snapshot of a document) go to the
 *  `packages` store in the same transaction, so a snapshot row never
 *  lands without the package it names. Issue #314 — and that holds for
 *  a row persisted WITHOUT bytes too: the transaction verifies the store
 *  holds the package and aborts with `PackageMissingError` otherwise
 *  (see the header). Issue #268 — `opts.pin` makes it the document's
 *  pinned base (exempt from pruning; see the header). */
export async function persistSnapshot(
    seq: number,
    bytes: Uint8Array,
    pkg?: SnapshotPackage,
    opts?: PersistSnapshotOptions,
): Promise<void> {
    const kept = async (content: Uint8Array) => (opts?.sealed ? seal(content) : content);
    const beside = [...(pkg ? [pkg] : []), ...(opts?.parts ?? [])];
    const [shot, named] = await inOrder(() =>
        Promise.all([
            kept(bytes),
            Promise.all(
                beside.map(async ({ hash, bytes: shipped }) => ({
                    hash,
                    content: shipped && (await kept(shipped)),
                })),
            ),
        ]),
    );
    const row: SnapshotRow = {
        seq,
        bytes: shot,
        at: Date.now(),
        ...(pkg ? { packageHash: pkg.hash } : {}),
        ...(opts?.passwordId === undefined ? {} : { passwordId: opts.passwordId }),
    };
    const db = await getDb();
    const tx = db.transaction(['snapshots', 'commands', 'meta', 'packages'], 'readwrite');
    const store = tx.objectStore('snapshots');
    const packages = tx.objectStore('packages');
    const meta = tx.objectStore('meta');
    const aborted = onlyForThisSession(tx);
    if (opts?.alone) {
        store.delete(IDBKeyRange.upperBound(seq));
        tx.objectStore('commands').delete(IDBKeyRange.upperBound(seq));
        packages.clear();
        meta.put({ id: PRUNED_ID, through: seq } satisfies PrunedRow);
    }
    /* Issue #314 — the package the row names, and its parts, resolved INSIDE
       this transaction. Requests run in issue order, so this lookup (and the
       put its callback may issue) completes before the package GC below
       counts references — and the GC sees this row's reference, put
       synchronously right after. */
    for (const { hash, content } of named) {
        const held = packages.getKey(hash);
        held.onsuccess = () => {
            if (held.result !== undefined) return;
            if (content) {
                /* Not stored yet (first snapshot of the document, or an
                   earlier write of it failed): write it with this row.
                   Already stored → no multi-MB rewrite. */
                packages.put({ hash, bytes: content } satisfies PackageRow);
            } else {
                /* The caller believed it stored — it is not. Land
                   nothing rather than a row naming a missing package. */
                aborted.why = new PackageMissingError(hash);
                tx.abort();
            }
        };
    }
    putOrAbort(store, row);
    if (opts?.pin) meta.put({ id: PINNED_ID, seq } satisfies PinnedRow);
    /* Requests complete in issue order, so this read sees the pin above. */
    const pinnedReq = meta.get(PINNED_ID);
    const partsReq = meta.get(PARTS_ID);
    /* Prune the oldest. getAllKeys() yields keys in ascending `seq` order, so
       everything before the last SNAPSHOTS_KEPT is stale. The deletes are
       issued synchronously inside onsuccess to stay within this transaction.
       Issue #268 — the pinned base is not part of that window: it is never
       pruned, and it does not hold any other snapshot's slot. */
    const keysReq = store.getAllKeys();
    keysReq.onsuccess = () => {
        const pinnedSeq = (pinnedReq.result as PinnedRow | undefined)?.seq;
        const keys = (keysReq.result as number[]).filter((k) => k !== pinnedSeq);
        const pruned = keys.slice(0, -SNAPSHOTS_KEPT);
        const oldestRetained = keys.slice(-SNAPSHOTS_KEPT)[0];
        for (const key of pruned) {
            store.delete(key);
        }
        /* Command rows at or before a pruned snapshot's seq are only
           reachable by replaying from that (now deleted) snapshot — every
           retained snapshot's tail starts strictly after its own seq — so
           drop them in the same transaction. Bounds the commands store to
           roughly SNAPSHOTS_KEPT × SNAPSHOT_EVERY rows.
           Issue #241 — only while a snapshot is retained (the one just
           put always is: pruning never runs without a snapshot present),
           and never past the oldest retained one, so every retained
           snapshot keeps its full tail for the recovery fallback chain. */
        const newestPruned = pruned.at(-1);
        if (
            newestPruned !== undefined &&
            oldestRetained !== undefined &&
            newestPruned < oldestRetained
        ) {
            tx.objectStore('commands').delete(IDBKeyRange.upperBound(newestPruned));
            const prev = meta.get(PRUNED_ID);
            prev.onsuccess = () => {
                const before = (prev.result as PrunedRow | undefined)?.through ?? 0;
                const through = Math.max(before, newestPruned);
                meta.put({ id: PRUNED_ID, through } satisfies PrunedRow);
            };
        }
        /* Issue #1150 — what each snapshot that stays names. */
        const known = (partsReq.result as PartsRow | undefined)?.of ?? {};
        const names = { ...known, [seq]: opts?.parts?.map((part) => part.hash) ?? [] };
        const gone = new Set(pruned);
        const of = Object.fromEntries(
            (keysReq.result as number[])
                .filter((key) => !gone.has(key) && names[key]?.length)
                .map((key) => [key, names[key]!]),
        );
        meta.put({ id: PARTS_ID, of } satisfies PartsRow);
        const partsInUse = new Set(Object.values(of).flat());
        /* Issue #212 — drop every package no retained snapshot names (a
           document opened earlier in the session). Requests run in
           order, so the counts see the deletes above. */
        const index = store.index(PACKAGE_INDEX);
        const pkgKeys = packages.getAllKeys();
        pkgKeys.onsuccess = () => {
            for (const hash of pkgKeys.result) {
                if (partsInUse.has(hash as string)) continue;
                const refs = index.count(IDBKeyRange.only(hash));
                refs.onsuccess = () => {
                    if (refs.result === 0) packages.delete(hash);
                };
            }
        };
    };
    await stands(tx, aborted);
}

/** Issue #446 — encrypt what stands in the log from before the document got its
 *  password. For when no snapshot takes it out: the browser stores none of a
 *  document that is too large for it (issue #1071). */
export async function sealStored(): Promise<void> {
    const db = await getDb();
    const read = db.transaction(['commands', 'snapshots', 'packages'], 'readonly');
    const commands = read.objectStore('commands').getAll();
    const snapshots = read.objectStore('snapshots').getAll();
    const packages = read.objectStore('packages').getAll();
    await txDone(read);
    const replace = async (name: string, key: IDBValidKey, row: object): Promise<void> => {
        const tx = db.transaction(name, 'readwrite');
        const store = tx.objectStore(name);
        const held = store.getKey(key);
        /* What a snapshot has taken out meanwhile stays out. */
        held.onsuccess = () => {
            if (held.result !== undefined) store.put(row);
        };
        await txDone(tx);
    };
    for (const row of commands.result as CommandRow[]) {
        if (isSealed(row.cmd)) continue;
        await replace('commands', row.seq, { ...row, cmd: await sealCommand(row.cmd) });
    }
    for (const row of snapshots.result as SnapshotRow[]) {
        if (isSealed(row.bytes)) continue;
        await replace('snapshots', row.seq, { ...row, bytes: await seal(row.bytes) });
    }
    for (const row of packages.result as PackageRow[]) {
        if (isSealed(row.bytes)) continue;
        await replace('packages', row.hash, { ...row, bytes: await seal(row.bytes) });
    }
}

/**
 * Issue #85 / #241 — the recovery inputs (§10.3), consumed by
 * `EngineClient` on trap recovery: every retained snapshot, newest first,
 * then the snapshot-less base, plus every retained command row. The
 * worker tries the candidates in order and keeps the first whose
 * snapshot restores, so one unreadable snapshot row costs a longer
 * replay instead of the document. Issue #446 — a sealed row is opened here;
 * a base in front of a command that does not open has no complete tail.
 */
export async function loadRecoveryLog(): Promise<RecoveryLog> {
    const db = await getDb();
    const tx = db.transaction(['snapshots', 'commands', 'meta', 'packages'], 'readonly');
    const snapReq = tx.objectStore('snapshots').getAll();
    const cmdReq = tx.objectStore('commands').getAll();
    const prunedReq = tx.objectStore('meta').get(PRUNED_ID);
    const pinnedReq = tx.objectStore('meta').get(PINNED_ID);
    const partsReq = tx.objectStore('meta').get(PARTS_ID);
    const gapReq = tx.objectStore('meta').get(JOURNAL_GAP_ID);
    const documentReq = tx.objectStore('meta').get('document');
    const nameReq = tx.objectStore('meta').get(DOCUMENT_NAME_ID);
    const tailReq = tx.objectStore('meta').get(PAGE_TAIL_ID);
    const pkgReq = tx.objectStore('packages').getAll();
    await txDone(tx);
    const left =
        notedBeside(activeDbName, documentReq.result) ?? (tailReq.result as PageTailRow | undefined);
    const documentName = await textOf(nameReq.result);
    /* getAll() yields rows in ascending seq order. */
    const commandRows = (cmdReq.result as CommandRow[]).filter((row) =>
        isOfSession(row, documentReq.result),
    );
    const snapshotRows = (snapReq.result as SnapshotRow[]).slice().sort((a, b) => b.seq - a.seq);
    const packages = new Map(
        await Promise.all(
            (pkgReq.result as PackageRow[]).map(
                async (row) => [row.hash, await unseal(row.bytes)] as const,
            ),
        ),
    );
    const prunedThrough = (prunedReq.result as PrunedRow | undefined)?.through ?? 0;
    const pinnedSeq = (pinnedReq.result as PinnedRow | undefined)?.seq;
    const partsOf = (partsReq.result as PartsRow | undefined)?.of ?? {};
    const parts = new Map<string, Uint8Array>();
    for (const name of Object.values(partsOf).flat()) {
        const bytes = packages.get(name);
        if (bytes) parts.set(name, bytes);
    }

    const opened = await Promise.all(commandRows.map(({ cmd }) => unsealCommand(cmd)));
    const commands: LoggedCommand[] = [];
    let completeAfter = prunedThrough;
    commandRows.forEach(({ at: _at, session: _session, cmd: kept, ...told }, i) => {
        const cmd = opened[i];
        if (cmd === undefined) completeAfter = Math.max(completeAfter, told.seq);
        else commands.push({ ...told, cmd, ...(isSealed(kept) ? { sealed: true } : {}) });
    });

    const snapshots = await Promise.all(
        snapshotRows.map(async (row): Promise<RecoveryCandidate | undefined> => {
            const snapshot = await unseal(row.bytes);
            if (snapshot === undefined) return undefined;
            const candidate: RecoveryCandidate = {
                seq: row.seq,
                snapshot,
                /* Every command after `row.seq` survives pruning. */
                tailComplete: row.seq >= completeAfter,
            };
            if (isSealed(row.bytes)) candidate.sealed = true;
            if (row.seq === pinnedSeq) candidate.pinned = true;
            if (typeof row.at === 'number') candidate.takenAt = row.at;
            if (row.passwordId !== undefined) candidate.passwordId = row.passwordId;
            if (row.packageHash !== undefined) {
                candidate.packageHash = row.packageHash;
                const pkg = packages.get(row.packageHash);
                if (pkg) candidate.package = pkg;
            }
            const names = partsOf[row.seq];
            if (names) candidate.parts = names;
            if (names?.some((name) => !parts.has(name))) candidate.partsMissing = true;
            return candidate;
        }),
    );
    return {
        candidates: [
            ...snapshots.filter((candidate) => candidate !== undefined),
            { seq: 0, snapshot: new Uint8Array(0), tailComplete: completeAfter === 0 },
        ],
        ...(parts.size > 0 ? { parts } : {}),
        commands,
        lastSeq: Math.max(commandRows.at(-1)?.seq ?? 0, snapshotRows[0]?.seq ?? 0),
        logComplete: completeAfter === 0,
        journalGapSeqs: (gapReq.result as JournalGapRow | undefined)?.seqs ?? [],
        session: sessionOf(documentReq.result),
        ...(documentName === undefined ? {} : { documentName }),
        ...(left === undefined ? {} : { pageTail: await openTail(left) }),
        ...(typeof left?.tail === 'object' ||
        commandRows.some(({ cmd }) => isSealed(cmd)) ||
        snapshotRows.some(({ bytes }) => isSealed(bytes))
            ? { secret: true as const }
            : {}),
    };
}

/* ===================================================================
   Issue #240 — the GPU-renderer crash-loop streak, persisted.

   #99 bounds consecutive worker traps on Vello within one EngineClient;
   a failure that takes the whole TAB down (or a reload mid-loop) started
   a fresh client from zero. The streak lives in the `meta` store beside
   the event log — origin-wide, like the GPU it describes — so the next
   boot can honour it. `openEventLog` never clears it.
   =================================================================== */

/** The persisted streak (`meta` row `renderer-streak`). */
export interface RendererStreak {
    /** The backend the failing generations painted with (`"vello"`). */
    renderer: string;
    /** Consecutive generations on `renderer` that ended in a trap, or in
     *  a tab death (see `live`). Reset once a generation stays up. */
    count: number;
    /** When the streak last changed (ms since the epoch) — the decay
     *  clock. */
    at: number;
    /** A generation on `renderer` is running and has neither proved
     *  stable nor shut down cleanly. Still `true` at the next boot ⇒ that
     *  generation died with its tab: it counts as one more failure. */
    live: boolean;
    /** Identifies the `live` generation; a clean shutdown leaves it in
     *  `localStorage` (see `EngineClient`), which un-counts it. */
    token?: string;
}

const STREAK_ID = 'renderer-streak';

export async function loadRendererStreak(): Promise<RendererStreak | undefined> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction('meta', 'readonly');
    const req = tx.objectStore('meta').get(STREAK_ID);
    await txDone(tx);
    const row = req.result as Partial<RendererStreak> | undefined;
    if (
        !row ||
        typeof row.renderer !== 'string' ||
        typeof row.count !== 'number' ||
        typeof row.at !== 'number'
    ) {
        return undefined;
    }
    const streak: RendererStreak = {
        renderer: row.renderer,
        count: row.count,
        at: row.at,
        live: row.live === true,
    };
    if (typeof row.token === 'string') streak.token = row.token;
    return streak;
}

export async function saveRendererStreak(streak: RendererStreak): Promise<void> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction('meta', 'readwrite');
    tx.objectStore('meta').put({ id: STREAK_ID, ...streak });
    await txDone(tx);
}

export async function clearRendererStreak(): Promise<void> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction('meta', 'readwrite');
    tx.objectStore('meta').delete(STREAK_ID);
    await txDone(tx);
}

/* Issue #444 - the renderer somebody chose, for every tab, until another choice. */
const PREF_ID = 'renderer-pref';

export async function loadRendererPref(): Promise<'vello' | 'canvas2d' | undefined> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction('meta', 'readonly');
    const req = tx.objectStore('meta').get(PREF_ID);
    await txDone(tx);
    const kind = (req.result as { kind?: unknown } | undefined)?.kind;
    return kind === 'vello' || kind === 'canvas2d' ? kind : undefined;
}

export async function saveRendererPref(kind: 'vello' | 'canvas2d' | undefined): Promise<void> {
    const db = await getDb(PRIMARY_DB);
    const tx = db.transaction('meta', 'readwrite');
    tx.objectStore('meta').put({ id: PREF_ID, kind });
    await txDone(tx);
}
