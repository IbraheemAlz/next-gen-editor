/* EngineClient — typed RPC wrapper around the engine Web Worker.
 * PHASE_2_BRIDGE_MEMORY.md §7, plus the §10.3 crash-recovery flow.
 *
 * Spawns the dedicated worker, matches request/response by `id`, and fans
 * unidirectional events out to subscribers. On a WASM trap it rejects all
 * in-flight requests and hands off to the UI-supplied `onCrash` callback,
 * which must provide a fresh OffscreenCanvas and call `recover()`.
 *
 * Note: the §7 spec imports types from `crates/bridge/pkg/types`. The bridge
 * crate is not built standalone — its `Command`/`Event` types are generated
 * (via `tsify-next`) into the `engine-wasm` wasm-pack package, so that is the
 * real import site. */
import type {
    BlockPath,
    Command,
    DocFormat,
    DocumentDefaults,
    Event,
    FilePasswordState,
    PastedPicture,
    RendererDowngrade,
} from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import type {
    FileSave,
    RendererChoice,
    RevisionSnapshot,
    SessionAside,
    WordFormat,
} from '@nge/core';
import { commandMeta } from '@nge/core/command-meta';
import { nextDocumentFor } from '@nge/core/next-document';
import type { PictureLeftOut } from '@nge/core/paste-notes';
import { clockFor } from './render-clock';
import {
    PRIMARY_DB,
    appendCommand,
    continueLog,
    archiveLog,
    clearRendererStreak,
    deleteGivenUp,
    discardArchive,
    dropPageTail,
    inspectActiveLog,
    isLogReadable,
    listArchive,
    markArchiveSeen,
    setActiveLogDb,
    loadCleanMarker,
    writeCleanMarker,
    loadLogSession,
    loadRendererPref,
    loadRendererStreak,
    emptyRecoveryLog,
    loadRecoveryLog,
    newId,
    restoreArchive,
    saveRendererPref,
    saveRendererStreak,
    type ArchiveInfo,
    type LogStart,
    type RecoveryLog,
    type RendererStreak,
} from './event-log';
import { foldDownload, foldReply, foldWritten, type CleanMark } from './clean-state';
import { KnownPasswords, sealedFor } from './file-passwords';
import { readyToSealNow, setRowKey, tabRowKey, type RowKey } from './sealed-rows';
import {
    changesDocument,
    LogTail,
    type LogNote,
    type MissedMove,
    type SentCommand,
} from './log-tail';
import { dropPageNote, hasChanges, leavePageNote, readPageNote, whenPageGoes } from './page-note';
import {
    claimTabSession,
    keepSweeping,
    makeRoom,
    waitingSessions,
    type Sweeper,
    type TabSession,
} from './tab-session';
import { ANSWER_MS, SESSION_MS, within } from './time-limit';
import { behindSelection, tickOf } from './told-selection';
import { whileWriting } from './copy-store';
import { namedPictures } from './large-copy';
import { devHooksEnabled } from '../dev-hooks';

type WorkerReply = LogNote & {
    id?: number;
    ok: boolean;
    evt?: Event;
    /** Issue #742 - COMMAND reply: whether the engine's document revision
     *  (`Engine::document_mutation_seq`) moved across the command, measured
     *  by the worker around the dispatch. The unsaved-changes fold's input
     *  (`nextCleanState`); absent from a worker that does not report it. */
    documentChanged?: boolean;
    /** Issue #837 - a paste's reply: the pictures its HTML only named and
     *  nobody has any more. */
    leftOut?: PictureLeftOut[];
    /** Issue #806 - RTF_PICTURES reply. */
    pictures?: PastedPicture[];
    /** Issue #1022 - SET_ASIDE reply: the archive entry just made. */
    aside?: string;
    /** Issue #1128 - INIT / RECOVER reply: the event log takes what this
     *  session writes. */
    logOpen?: boolean;
    /** Issue #1128 - RETIRE reply: the worker stays, see `keepUnlogged`. */
    unlogged?: boolean;
    error?: string;
    trap?: boolean;
    /** Worker-context cross-origin isolation, reported in the INIT reply. */
    crossOriginIsolated?: boolean;
    /** Active renderer the worker picked at INIT / re-probed at RECOVER —
     *  `vello` or `canvas2d` (issue #66: the RECOVER value is the engine's
     *  own report, never a remembered INIT-time one). */
    renderer?: string;
    /** Issue #85 — RECOVER reply: whether a base snapshot was restored
     *  (false ⇒ the engine recovered onto a fresh document from the
     *  replay tail alone, and the shell must re-seed it). */
    restored?: boolean;
    /** Issue #85 — RECOVER reply: replay-tail commands applied. */
    appliedCommands?: number;
    /** Issue #240 — INIT reply: whether the worker probed the GPU backend
     *  (`false` when the client forced Canvas2D). */
    probed?: boolean;
    /** Issue #241 — RECOVER reply: newer snapshots skipped because they
     *  would not restore before one did (or the log base was used). */
    snapshotFallbacks?: number;
    /** Issue #241 — RECOVER reply: whether the event log still reached
     *  back to the session's first command. */
    logComplete?: boolean;
    /** Issue #268 — RECOVER reply: see `RecoveryInfo.packageFallbacks`. */
    packageFallbacks?: number;
    /** Issue #268 — RECOVER reply: see `RecoveryInfo.packageLost`. */
    packageLost?: boolean;
    /** Issue #268 — RECOVER reply: see `RecoveryInfo.pinnedBase`. */
    pinnedBase?: boolean;
    /** Issue #268 — RECOVER reply: see `RecoveryInfo.tailDropped`. */
    tailDropped?: boolean;
    /** Issue #315 — RECOVER reply: see `RecoveryInfo.baseSnapshotAt`. */
    baseTakenAt?: number;
    /** Issue #1427 — RECOVER reply: the row its base stands at. */
    baseSeq?: number;
    /** Issue #390 — RECOVER reply: see `RecoveryInfo.journalGap`. */
    journalGap?: number;
    /** Issue #503 — RECOVER reply: see `RecoveryInfo.boundsRepaired`. */
    boundsRepaired?: number;
    /** Issue #503 — RECOVER reply: see `RecoveryInfo.refusedCommands`. */
    refusedCommands?: number;
    /** Issue #708 — RECOVER reply: see `RecoveryInfo.layoutDependentCommands`. */
    layoutDependentCommands?: number;
    /** Issue #712 — RECOVER reply: see `RecoveryInfo.skippedCommands`. */
    skippedCommands?: number;
    /** Phase 8a — payload of a `GET_COMMENTS` side-channel reply. */
    comments?: CommentSnapshot[];
    /** Phase 8b — payload of a `GET_REVISIONS` side-channel reply. */
    revisions?: RevisionSnapshot[];
    /** Issue #96 — payload of the DEV-only `PROBE_PAGE_INK` reply. */
    ink?: Record<number, number>;
    /** Issue #506 — payload of the DEV-only `PROBE_PAGE_PIXELS` reply. */
    pixels?: Array<[number, number, number, number] | null>;
    /** Issue #502 — payload of the dev-only `FORCE_CONTEXT_LOSS` reply:
     *  how the worker hears context loss (`events` / `polling` / `none`). */
    mode?: string;
};

/** Phase 8a — read-only snapshot row for the comments sidebar. */
export interface CommentSnapshot {
    id: number;
    author: string;
    date: string;
    text: string;
    start_block: number;
    start_offset: number;
    end_block: number;
    end_offset: number;
    /** Issue #254 — full anchor paths (cell comments address their cell). */
    start_path: BlockPath;
    end_path: BlockPath;
    resolved: boolean;
    /** Issue #27 — parent comment `w:id` when this row is a threaded
     *  reply; `undefined` on top-level comments. */
    parent_id?: number;
}

/** Issue #85 — what the most recent `recover()` achieved. */
export interface RecoveryInfo {
    /** A base snapshot was decoded and installed before the tail replay. */
    restored: boolean;
    /** Replay-tail commands applied on top of it. */
    appliedCommands: number;
    /** The renderer the recovered engine actually paints with (#66). */
    renderer: string;
    /** Issue #97 — the user zoom the recovered engine renders at. */
    zoom: number;
    /** Issue #97 — the recovered boot device scale; `undefined` when the
     *  engine came back without a layout config. */
    deviceScale: number | undefined;
    /**
     * Issue #97 — the recovered engine has its layout config back (from the
     * base snapshot, or replayed with the tail that carried the boot
     * `RENDER_PAGE`): the shell only re-asserts the device scale. Issue
     * #906 — it is about the LAYOUT alone: a session whose document was
     * opened while the fonts were loading can come back with the document
     * and without a config (`EngineClient.holdsDocument`), and then needs
     * one before anything paints.
     */
    layoutRestored: boolean;
    /** Issue #99 — set when this generation was forced onto Canvas2D after
     *  a crash loop on Vello (the engine's echo on `Event::Recovered`). */
    rendererDowngrade: RendererDowngrade | undefined;
    /** Issue #241 — persisted snapshots that were skipped (unreadable)
     *  before the one that restored; `0` on an ordinary recovery. */
    snapshotFallbacks: number;
    /**
     * Issue #241 — no snapshot restored AND pruning had already dropped
     * the head of the command log, so the replay could not rebuild the
     * document (only reachable when every retained snapshot is
     * unreadable). The shell re-seeds; the flag makes the loss visible.
     */
    logTruncated: boolean;
    /**
     * Issue #268 — readable snapshots passed over because the source
     * package they name was missing from the event log (a failed
     * `packages` write): recovery preferred an older base that still has
     * its package. `0` on an ordinary recovery.
     */
    packageFallbacks: number;
    /**
     * Issue #268 — the downgrade: the recovered document came from a
     * snapshot whose retained source package could not be re-attached
     * (no retained base had it), so saving goes through the minimal-
     * package writer and drops the `.docx`'s sibling parts (styles,
     * headers, settings, embedded fonts…).
     */
    packageLost: boolean;
    /** Issue #268 — recovery restored the document's pinned base snapshot
     *  (the last-resort base that is never pruned). */
    pinnedBase: boolean;
    /**
     * Issue #268 — the pinned base was restored WITHOUT its replay tail
     * (pruning had passed it): the document is as of that snapshot and
     * the edits made after it are lost. Only reachable when every newer
     * snapshot is unreadable; better than `logTruncated`'s total loss.
     */
    tailDropped: boolean;
    /**
     * Issue #315 — this recovery is the one that tripped the #99 crash-loop
     * downgrade (`rendererDowngrade` is re-sent on every later forced
     * recovery of the session; only the first one is news to the user).
     */
    rendererDowngraded: boolean;
    /** Issue #331 — somebody just asked for the GPU renderer, and the browser
     *  has no graphics adapter for it. */
    rendererUnavailable: boolean;
    /** Issue #315 — when the restored base snapshot was persisted (ms
     *  since the epoch); `undefined` when none was restored or the row
     *  predates the timestamp. Lets the shell say since when edits were
     *  lost (`tailDropped`). */
    baseSnapshotAt: number | undefined;
    /** Issue #390 — logged commands after the restored base whose row was
     *  never written (the journal failed): the recovery replayed the
     *  commands around them and could not replay these. `0` = none. */
    journalGap: number;
    /** Issue #503 — values in the restored snapshot outside Word's font-size
     *  / page / paragraph limits that the restore clamped into them
     *  (`Event::Recovered.bounds_repaired`). `0` = none. */
    boundsRepaired: number;
    /** Issue #503 — replayed log-tail commands the engine's argument guards
     *  refused (a size or point outside Word's limits, a non-finite number,
     *  forbidden text): skipped, not applied
     *  (`Event::Recovered.refused_commands`). `0` = none. */
    refusedCommands: number;
    /** Issue #708 — replayed commands whose effect needed the page layout
     *  the replay does not have (a click logged as a pixel point by an
     *  older journal, a field update / table of contents reading page
     *  numbers): their result may differ from the live session's
     *  (`Event::Recovered.layout_dependent_commands`). `0` = none. */
    layoutDependentCommands: number;
    /** Issue #712 — replayed commands that answered an error and changed
     *  nothing: refusals the live session got too, or view commands with
     *  no layout to act on. Nothing is lost (`Event::Recovered.
     *  skipped_commands`). `0` = none. */
    skippedCommands: number;
    /** Issue #98 — logged commands the browser's storage did not have when the
     *  engine died; this page did. */
    rescuedCommands: number;
    /** Issue #98 — changes to the document that are gone: the one the engine
     *  died in, and what could not be run again behind it. `0` = none. */
    lostCommands: number;
    /** Issue #1464 — no engine followed the last click, or the last move of the cursor:
     *  what was typed during the restart stands where it was before. */
    typedElsewhere?: MissedMove;
    /** Issue #270 — why the recovery ran: a worker `trap`, or the Dev
     *  HUD's in-place `renderer-retry` (a planned respawn, no crash). */
    cause: RecoveryCause;
    /** Issue #1258 — what the document is called (`nameDocument`), also where
     *  another page gave it the name. */
    documentName: string | undefined;
}

/** Issue #270 — see `RecoveryInfo.cause`. Issue #330 — `engine-reload`
 *  is the crash overlay's "Reload engine" (an in-place restart from the
 *  log) and `page-reload` a boot that honoured a carry-over. Issue #646 —
 *  `session-kept` a boot that reopened the previous page's unsaved session
 *  because it could not be set aside (INIT would have cleared it). */
export type RecoveryCause =
    | 'trap'
    | 'renderer-retry'
    | 'engine-reload'
    | 'page-reload'
    | 'session-restore'
    | 'session-kept';

/** Issue #1258 - the document comes back in a page that has not seen it. */
const FROM_ANOTHER_PAGE: ReadonlySet<RecoveryCause> = new Set([
    'page-reload',
    'session-restore',
    'session-kept',
]);

/** Issue #1024 - follows commands from the moment they go to the engine
 *  (`EngineClient.observeCommands`). */
export interface CommandObserver {
    /** `cmd` was posted, in the task of its `dispatch`. */
    posted(cmd: Command): void;
    /** The engine answered it; its event reaches the subscribers next, in the
     *  same task. No event: it could not be run. Nothing is answered any more
     *  after a restart (`RECOVERED`). */
    answered(cmd: Command, evt: Event | undefined): void;
}

/** Issue #650 - see `EngineClient.sentWrites`. */
export interface SentWrites {
    /** Posted commands that may move the selection or change the document. */
    selection: number;
    /** Posted commands that may change the document. */
    document: number;
    /** Worker generation (a respawn restores state from the log). */
    generation: number;
}

/** Issue #388 - a previous page generation's session that ended with
 *  unsaved edits, set aside at boot and waiting for the user to recover
 *  or discard it (issue #1022: or a document another one took the place
 *  of, while all that was saved of it is a download). */
export type PreviousSession = ArchiveInfo;

/** Issue #330 — `sessionStorage` key of the one-shot "carry the document
 *  across this reload" token (see `EngineClient.prepareCarryOver`). */
const CARRY_OVER_KEY = 'nge.carry-over';
/** Issue #330 — a carry-over older than this is stale (a reload takes
 *  seconds, not minutes) and ignored. */
const CARRY_OVER_MAX_AGE_MS = 2 * 60 * 1000;
/** Issue #330 — how long a planned retirement may take before the
 *  worker is declared unresponsive and terminated anyway. */
const RETIRE_TIMEOUT_MS = 3000;

/** Chrome lets a worker that is stopped in the middle of its work go on with it
 *  for two seconds: until then it may write into the event log. */
const STOPPED_MS = 2500;
/** Issue #1135 - how long "Reload engine" goes along with a recovery whose
 *  files have not come before it begins again. */
const RECOVERY_PATIENCE_MS = 5000;
/** Issue #428 - how long a prepared carry-over reload may take to start
 *  (`pagehide`) before the page is declared still alive and the unload
 *  guard re-armed. */
const CARRY_OVER_WATCH_MS = 20_000;

/** Why "Recover" did nothing: the banner says it. */
const NOT_SET_ASIDE =
    'The current document could not be set aside, so the previous one was not ' +
    'recovered (the browser storage may be full). Save your work first.';

function writeCarryOver(documentId: string, session: string | undefined): void {
    try {
        globalThis.sessionStorage?.setItem(
            CARRY_OVER_KEY,
            JSON.stringify({ documentId, at: Date.now(), session }),
        );
    } catch {
        /* storage blocked: the reload starts a fresh session */
    }
}

/** Issue #330 — read AND remove the carry-over token: honoured once. It names
 *  the session to go on with (issue #1128). */
function takeCarryOver(documentId: string): { session?: string } | undefined {
    try {
        const raw = globalThis.sessionStorage?.getItem(CARRY_OVER_KEY);
        globalThis.sessionStorage?.removeItem(CARRY_OVER_KEY);
        if (!raw) return undefined;
        const t = JSON.parse(raw) as { documentId?: unknown; at?: unknown; session?: string };
        const holds =
            t.documentId === documentId &&
            typeof t.at === 'number' &&
            Date.now() - t.at >= 0 &&
            Date.now() - t.at < CARRY_OVER_MAX_AGE_MS;
        return holds ? t : undefined;
    } catch {
        return undefined;
    }
}

/** Issue #333 — whether the worker's event-log checkpoints are landing.
 *  `failing` is set once the bounded snapshot-write retries are exhausted
 *  and cleared by the next successful write. */
export interface CheckpointStatus {
    failing: boolean;
    /** Consecutive failed attempts in the current run. */
    failures: number;
    /** Issue #390 — the command journal specifically is not being written
     *  (a recovery now would miss the commands in the gap). */
    journalFailing?: boolean;
    /** Issue #390 — the most recent failure's message. */
    lastError?: string;
}

/** Issue #99 — consecutive traps on the Vello backend after which recovery
 *  stops re-probing the GPU and forces Canvas2D (so a persistently failing
 *  driver / shader path costs at most N + 1 worker generations). */
export const VELLO_TRAP_LIMIT = 2;
/** Issue #99 — a generation that stays up this long ends the streak: two
 *  unrelated traps an hour apart are not a crash loop. */
const STABLE_GENERATION_MS = 60_000;
/** Issue #240 — a persisted crash-loop streak older than this is ignored
 *  at boot: a driver update or a GPU fix since then deserves a new try. */
export const CRASH_LOOP_DECAY_MS = 24 * 60 * 60 * 1000;
/** Issue #240 — `localStorage` key a clean shutdown (`pagehide`) writes
 *  the live generation's token to. Synchronous, so it survives the
 *  unload an IndexedDB write started in `pagehide` does not reliably
 *  survive; the next boot reads and removes it. */
const CLEAN_EXIT_KEY = 'nge.renderer.clean-exit';

/** `null`: nobody can tell (issue #271). A storage that is blocked, or takes
 *  nothing, did not take the token of the last `pagehide` either. */
function takeCleanExitToken(): string | null | undefined {
    try {
        const store = globalThis.localStorage;
        const token = store.getItem(CLEAN_EXIT_KEY) ?? undefined;
        store.setItem(CLEAN_EXIT_KEY, '-');
        store.removeItem(CLEAN_EXIT_KEY);
        return token;
    } catch {
        return null;
    }
}

/**
 * Issue #240 — what a boot does with the persisted streak: the streak to
 * resume counting from and, once it reached `VELLO_TRAP_LIMIT`, the
 * downgrade to boot with (Canvas2D, no GPU probe). A record still marked
 * `live` belongs to a generation that neither proved stable nor shut
 * down cleanly — it died with its tab — and counts as one more failure,
 * unless nobody can tell how it ended (`cleanExitToken` `null`, #271).
 * `record` is the folded record to write back (`null` = delete it).
 */
export function crashLoopBootPolicy(
    persisted: RendererStreak | undefined,
    now: number,
    cleanExitToken?: string | null,
): {
    streak: number;
    downgrade: RendererDowngrade | undefined;
    record: RendererStreak | null | undefined;
} {
    if (!persisted) return { streak: 0, downgrade: undefined, record: undefined };
    const age = now - persisted.at;
    if (persisted.renderer !== 'vello' || age > CRASH_LOOP_DECAY_MS || age < -CRASH_LOOP_DECAY_MS) {
        return { streak: 0, downgrade: undefined, record: null };
    }
    /* Live, and no clean shutdown recorded for exactly that generation
       ⇒ it died with its tab. */
    const died =
        persisted.live &&
        cleanExitToken !== null &&
        (persisted.token === undefined || persisted.token !== cleanExitToken);
    const count = persisted.count + (died ? 1 : 0);
    const record: RendererStreak | undefined = persisted.live
        ? { renderer: persisted.renderer, count, at: now, live: false }
        : undefined;
    return {
        streak: count,
        downgrade:
            count >= VELLO_TRAP_LIMIT
                ? { from: 'vello', to: 'canvas2d', reason: 'CRASH_LOOP', consecutive_traps: count }
                : undefined,
        record,
    };
}

type Resolver = (v: WorkerReply) => void;

/** Issue #57 — whether a command can move the selection or change the
 *  document. Pure read-backs + view probes are excluded from
 *  `EngineClient.writesInFlight`; everything else counts, conservatively (a
 *  command wrongly counted only costs the synchronous clipboard path a cache
 *  miss, never a stale copy — and an unknown wire type counts).
 *  Issue #342 — `CommandMeta.read_only`, generated from the single list in
 *  `crates/bridge/src/meta.rs`, replaces the hand-kept `READ_ONLY_COMMANDS`
 *  set (which had drifted from the worker's log filter on GET_IMAGE_RECTS). */
const isWrite = (cmd: Command): boolean => !commandMeta(cmd.type).read_only;

/** What the worker answers when the browser is done with something, not in its
 *  turn. */
const OUT_OF_TURN: ReadonlySet<unknown> = new Set([
    'KEEP_PICTURES',
    'PICTURES_PAINTED',
    'PROBE_PAGE_INK',
    'PROBE_PAGE_PIXELS',
]);

/** Whether a recovery from `log` has anything to start from. */
const bringsBack = (log: RecoveryLog): boolean =>
    log.commands.length > 0 || log.candidates.some((c) => c.snapshot.length > 0);

export class EngineClient {
    private worker!: Worker;
    private nextId = 1;
    private pending = new Map<number, Resolver>();
    private subscribers = new Set<(e: Event) => void>();
    /** Issue #506 - observers of (command, reply) pairs, run before the
     *  reply fans out to `subscribers` (see `onCommandReply`). */
    private replyObservers = new Set<(cmd: Command, evt: Event) => void>();
    /** Issue #1024 - see `observeCommands`. */
    private commandObservers = new Set<CommandObserver>();
    /** Issue #506 - the command each in-flight `dispatch` id carries, so
     *  `handle` can hand the pair to `replyObservers`. */
    private inflightCommands = new Map<number, SentCommand>();
    /** The selection the engine told last. */
    private selection: Event | undefined;
    /** Issue #98 - the rows of the event log that may not be stored yet: what
     *  a crash would take with it. */
    private readonly tail = new LogTail();
    /** Issue #837 - the requests of `OUT_OF_TURN` that wait for their answer. */
    private outOfTurn = new Set<number>();
    private pendingWrites = 0;
    /** Issue #1436 - see `editsInFlight`. */
    private pendingEdits = 0;
    /** Issue #260 — request ids of in-flight write commands (`isWrite`). */
    private writeIds = new Set<number>();
    /** Issue #260 — bumped as each write's reply arrives (before the reply
     *  event fans out to subscribers) and whenever in-flight writes are
     *  abandoned (trap / respawn / retire). See `writeEpoch`. */
    private writeEpochCounter = 0;
    /** Issue #486 — see `lastSelectionMoveSentAt`. */
    private selectionMoveSentAt: number | undefined;
    /** Issue #650 — see `sentWrites`. */
    private stateWritesSent = 0;
    private documentWritesSent = 0;
    /** Issue #906 — see `openingDocument` / `holdsDocument`. */
    private opening: Promise<void> | undefined;
    private documentHeld = false;
    /** Issue #906 — commands dispatched while `init()` is still preparing
     *  the message that starts the engine (`undefined`: not preparing). */
    private heldCommands: Array<() => void> | undefined;
    private documentId: string;
    /** See the constructor; `EditorSurface` sets its own (issue #1272). */
    onCrash: (cause: RecoveryCause) => void;
    private recovering = false;
    private workerIsolated = false;
    private activeRenderer = 'canvas2d';
    private lastRecoveryInfo: RecoveryInfo | undefined;
    /** Issue #99 — traps in a row whose generation painted with Vello. */
    private velloTrapStreak = 0;
    /** Issue #99 — sticky for the session once the crash loop tripped.
     *  Issue #240 — also set at boot from the persisted streak. */
    private downgrade: RendererDowngrade | undefined;
    /** Issue #240 — listeners for `downgrade` changes (the Dev HUD). */
    private downgradeListeners = new Set<(d: RendererDowngrade | undefined) => void>();
    /** Issue #315 — listeners for completed recoveries (the recovery
     *  banner, the Dev HUD, the telemetry `CRASH` sample). */
    private recoveryListeners = new Set<(info: RecoveryInfo) => void>();
    /** Issue #1386 - the same, for what is lost only afterwards. */
    private moreLostListeners = new Set<(info: RecoveryInfo) => void>();
    /** Issue #240 — whether the current worker probed for the GPU renderer
     *  (it does only where somebody chose it, #233). Re-set by every
     *  recovery (#270). */
    private bootProbed = false;
    /** Issue #270 — an in-place renderer retry is retiring the live
     *  worker (guards against a second click). */
    private retiring = false;
    /** Issue #270 — why the NEXT `recover()` runs (`RecoveryInfo.cause`). */
    private pendingCause: RecoveryCause = 'trap';
    /** Issue #333 — checkpoint (snapshot write) health, fed by the
     *  worker's `CHECKPOINT` notices. */
    private checkpoint: CheckpointStatus = { failing: false, failures: 0 };
    private checkpointListeners = new Set<(s: CheckpointStatus) => void>();
    /** Issue #616 — pictures a paste the shell handled itself (#613, an
     *  image-only clipboard) could not bring in. */
    private pasteNoteListeners = new Set<(notes: PictureLeftOut[]) => void>();
    private checkpointFailureListeners = new Set<(failures: number) => void>();
    private checkpointFailureTotal = 0;
    /** Issue #388 - whether the document in the engine equals what the
     *  user last saved (or opened / seeded); folded from every dispatched
     *  command and its reply, and from every file written (`clean-state.ts`,
     *  the worker folds the same into the log's marker). */
    private mark: CleanMark = { clean: true };
    /** Issue #895 - the replies of `saveForFile`. */
    private fileReplies = new WeakSet<Event>();
    /** Issue #446 - the passwords sent, for the worker that takes over after a
     *  crash. In this page's memory only. */
    private passwords = new KnownPasswords();
    private passwordState: FilePasswordState = 'None';
    /** Issue #1370 - the log that is coming back is encrypted, and no engine has
     *  said yet whether its document still has a password. */
    private secretComing = false;
    /** Issue #388 - a reload that carries the document was prepared: the
     *  document is not at risk, so the unload guard stays quiet. */
    private carryOverPrepared = false;
    /** Issue #1370 - and the worker did not come to an end for it: the command it
     *  hangs in. */
    private hangsIn: SentCommand | undefined;
    /** Issue #388 - the previous session waiting for a decision. */
    private previous: PreviousSession[] = [];
    /** Issue #443 - this tab, and what looks for closed ones while it runs. */
    private tab: TabSession | undefined;
    private sweeper: Sweeper | undefined;
    private previousListeners = new Set<(p: PreviousSession | undefined) => void>();
    private previousListListeners = new Set<(p: PreviousSession[]) => void>();
    /** Issue #426 - the event-log database this tab owns
     *  (`tab-session.ts`); sent to every worker generation. */
    private logDb: string = PRIMARY_DB;
    /** Issue #446 - what this tab encrypts its rows with; sent like `logDb`.
     *  `undefined`: the browser gives none, and such rows are not written. */
    private rowKey: RowKey | undefined;
    /* Issue #1128 - the session this page writes into it. `undefined`: the one
       it holds, which a recovery at the start goes on with. */
    private logSession: string | undefined;
    /** Issue #1258 - what the page calls the document in the window. */
    private documentName: string | undefined;
    /** Issue #1370 - the session `tail` is about: this page's own, or the one whose
     *  last page left it. */
    private tailOf: string | undefined;
    /* The log could not be looked into: nobody knows yet what it holds. */
    private logUnread = false;
    /** Issue #330 — set from the moment the shell is asked to remount a
     *  canvas and call `recover()` until that recovery settles. Lets
     *  "Reload engine" join a recovery already under way instead of
     *  starting a second one. */
    private recoveryPending:
        | { promise: Promise<void>; settle: () => void; since: number }
        | undefined;
    /** Issue #1135 - this worker has its files (`{ up: true }`): from here on
     *  an error of it is a crash, and what takes long is work. */
    private engineUp = false;
    /** Issue #1135 - why this worker never ran: its own file did not come. */
    private unstarted: string | undefined;
    /** Issue #1135 - see `restartable`. */
    private logIsOurs = false;
    /** Issue #1272 - `init()` failed: the next one gets a worker of its own. */
    private startFailed = false;
    /** Issue #1135 - `recover()` calls: the newest one has the live canvas. */
    private recoveryTurn = 0;
    /** Issue #240 — the persisted streak currently marks a live Vello
     *  generation (cleared on a clean `pagehide`). */
    private streakLive = false;
    /** Issue #240 — token of the live Vello generation's record. */
    private liveToken: string | undefined;
    private stableTimer: ReturnType<typeof setTimeout> | undefined;
    /** Worker generations spawned so far (1 = the boot worker). */
    private generations = 0;
    /** Issue #99 — `?mockBackend=vello` test hook, forwarded to the worker
     *  (which also ignores it outside DEV). Issue #428 - read only under
     *  `devHooksEnabled()` like every other debug URL parameter, so a
     *  production page never lets the URL steer the renderer probe. */
    private readonly mockBackend: 'vello' | undefined =
        devHooksEnabled() &&
        new URLSearchParams(globalThis.location?.search ?? '').get('mockBackend') === 'vello'
            ? 'vello'
            : undefined;
    /** Issue #233 — the GPU renderer runs only where somebody chose it in
     *  Settings (`setRenderer('vello')`, kept across reloads since #444) or the
     *  test hook stands in for it: it draws the first page of a document and
     *  no pictures, so a browser that merely OFFERS WebGPU must not get it. */
    private choice: RendererChoice = { chosen: this.mockBackend };
    private choiceListeners = new Set<(choice: RendererChoice) => void>();
    /** Issue #428 - tears down the pending-reload watch of
     *  `prepareCarryOver`. */
    private cancelCarryOverWatch: (() => void) | undefined;

    /**
     * @param documentId identifies the IndexedDB event log for this document.
     * @param onCrash    invoked when the engine worker traps — and, issue
     *                   #270, when it is retired for an in-place renderer
     *                   retry. The handler must create a fresh `<canvas>`,
     *                   transfer it, and call `recover()` —
     *                   `transferControlToOffscreen()` is one-shot, so the
     *                   old surface cannot be reused. Any cause but `trap`
     *                   is somebody's wish.
     */
    constructor(documentId: string, onCrash: (cause: RecoveryCause) => void) {
        this.documentId = documentId;
        this.onCrash = onCrash;
        this.spawn();
        /* Issue #240 — a clean shutdown (reload, navigation, tab close) is
           not a crash: leave the live generation's token in localStorage
           (synchronous — an IndexedDB write started here is routinely
           dropped by the unload) so the next boot does not count it. */
        globalThis.addEventListener?.('pagehide', () => {
            if (this.streakLive && this.liveToken !== undefined) {
                this.streakLive = false;
                try {
                    globalThis.localStorage?.setItem(CLEAN_EXIT_KEY, this.liveToken);
                } catch {
                    /* storage blocked: the next boot cannot tell (#271) */
                }
            }
        });
        whenPageGoes(
            () => this.leaveTail(),
            () => this.staysOpen(),
        );
    }

    /** Issue #1370 - the page may be about to go: the next one gets what no log
     *  has. Whether there is any of it. `ahead`: the keys no engine was given. */
    private leaveTail(ahead = this.typedAhead()): boolean {
        /* Whose log it is, is not settled yet: a note there is another page's. */
        if (this.logSession === undefined) return false;
        const unknown = ahead.indexOf(undefined);
        const typed = (unknown < 0 ? ahead : ahead.slice(0, unknown)) as Command[];
        /* Issue #1464 - as in `keysGo`. */
        const beside = this.tail.strays(typed) ? behindSelection(this.selection) : undefined;
        const left = this.tail.leave(
            this.inflightCommands.values(),
            [...(beside ? [beside] : []), ...typed].map((cmd) => ({ cmd, held: true })),
            this.engineUp,
        );
        left.lost += ahead.length - typed.length;
        /* What is typed behind an open is not about the document in this log. */
        const opens = left.unrun.findIndex(({ cmd }) => commandMeta(cmd.type).new_document);
        const mine = opens < 0 ? left.unrun : left.unrun.slice(0, opens);
        const unsaved =
            !this.mark.clean ||
            mine.some(changesDocument) ||
            (unknown >= 0 && this.recoveryPending !== undefined);
        /* Unless it was only slow, and has answered by now. */
        const [first] = this.inflightCommands.values();
        if (first !== undefined && first === this.hangsIn) left.firstIsFatal = true;
        if (!unsaved || !hasChanges(left)) {
            this.staysOpen();
            return false;
        }
        /* As secret as the document was then, or is by now. */
        const sealed = this.isSecret || left.rows.some((row) => row.sealed === true);
        leavePageNote(this.logDb, this.logSession, left, sealed);
        this.getReadyToSeal();
        return true;
    }

    private staysOpen(): void {
        if (this.logSession !== undefined) dropPageNote(this.logDb, this.logSession);
    }

    private get isSecret(): boolean {
        return this.secretComing || sealedFor(this.passwordState).sealed === true;
    }

    /** Issue #1370 - a note about a document with a password is encrypted, and a
     *  page that goes cannot wait for that. */
    private getReadyToSeal(): void {
        if (!this.isSecret) return;
        void readyToSealNow().catch((e: unknown) =>
            console.warn('[recovery] what is typed last could not be kept', e),
        );
    }

    /** Issue #240 — write the streak for the generation now running (or
     *  that just trapped) off the critical path. */
    private persistStreak(live: boolean): void {
        const record: RendererStreak = {
            renderer: 'vello',
            count: this.velloTrapStreak,
            at: Date.now(),
            live,
        };
        if (live && this.liveToken !== undefined) record.token = this.liveToken;
        void saveRendererStreak(record).catch((e: unknown) =>
            console.warn('[recovery] renderer streak not persisted', e),
        );
    }

    /** Issue #240 — a worker generation came up on `activeRenderer`. */
    private noteGenerationStart(): void {
        if (this.activeRenderer === 'vello') {
            this.streakLive = true;
            this.liveToken = globalThis.crypto?.randomUUID?.() ?? `${Date.now()}-${Math.random()}`;
            this.persistStreak(true);
        } else {
            this.streakLive = false;
        }
    }

    private setDowngrade(d: RendererDowngrade | undefined): void {
        this.downgrade = d;
        for (const fn of this.downgradeListeners) fn(d);
    }

    private spawn(): void {
        /* Requests addressed to the previous worker can never be answered —
           settle them before the fresh worker takes over the id space. */
        for (const resolve of this.pending.values()) {
            resolve({ ok: false, error: 'engine worker respawned; request abandoned' });
        }
        this.pending.clear();
        this.abandonWrites();
        this.generations += 1;
        this.setCheckpoint({ failing: false, failures: 0 });
        this.worker = new Worker(new URL('./engine.worker.ts', import.meta.url), {
            type: 'module',
        });
        this.engineUp = false;
        this.unstarted = undefined;
        this.worker.onmessage = (ev) => this.handle(ev.data);
        this.worker.onerror = (e) =>
            this.engineUp ? this.onWorkerError(e) : this.onNeverStarted(e);
    }

    /** Issue #1135 - the worker's file could not be fetched. Nothing has run,
     *  so there is nothing to recover from, and the next worker would only ask
     *  for the same file, without end. `init()` / `recover()` fail instead. */
    private onNeverStarted(e: ErrorEvent): void {
        if (this.recovering) return;
        const error = e.message || 'the engine worker could not be loaded';
        console.error('[boot] the engine worker did not start:', error);
        this.unstarted = error;
        this.worker.terminate();
        this.tail.died(this.inflightCommands.values(), undefined, false);
        for (const resolve of this.pending.values()) resolve({ ok: false, error });
        this.pending.clear();
        this.abandonWrites();
    }

    /** Issue #1135 - whether a start that failed can be repeated in this page
     *  (`restartInPlace`): the event log is this session's. Before that it is
     *  the last session's, which only a new page sets aside and offers. */
    get restartable(): boolean {
        return this.logIsOurs;
    }

    /** Start the engine on `canvas`. Issue #906 — it first settles which
     *  event log this tab owns and what the previous session left in it,
     *  while the worker is already listening: a command dispatched in that
     *  time waits for the engine instead of being answered "engine not
     *  initialized" (a host that opens a file right after mounting).
     *  Issue #1272 — after one that failed it can be called again. */
    async init(canvas: OffscreenCanvas): Promise<void> {
        if (this.startFailed) {
            this.worker.terminate();
            this.spawn();
        }
        this.startFailed = false;
        this.heldCommands = [];
        try {
            await this.start(canvas);
        } catch (e: unknown) {
            this.startFailed = true;
            throw e;
        } finally {
            this.releaseHeldCommands();
        }
        /* What a page before this one had no time to delete. Nobody waits. */
        void deleteGivenUp().catch((e: unknown) =>
            console.warn('[recovery] a discarded session is still stored', e),
        );
    }

    /** Post the commands held since `init()`, in order. Called right after
     *  the message that creates the engine (`INIT` / `RECOVER`), which the
     *  worker therefore handles first. */
    private releaseHeldCommands(): void {
        const held = this.heldCommands;
        this.heldCommands = undefined;
        held?.forEach((post) => post());
    }

    private async start(canvas: OffscreenCanvas): Promise<void> {
        /* Issue #446 - before anything reads or writes a log: what this tab
           encrypts the rows of a document with a password with. */
        this.rowKey = await tabRowKey().catch((e: unknown) => {
            console.warn('[event-log] a document with a password cannot be stored here', e);
            return undefined;
        });
        setRowKey(this.rowKey);
        /* Issue #426 - which event-log database is this tab's? Taken
           before anything reads or clears a log. Storage trouble falls
           back to the primary (the pre-#426 behaviour). A start before this
           one has claimed it: a second claim would take this tab for another. */
        const claimed = this.tab;
        const session =
            claimed ??
            (await claimTabSession().catch((e: unknown) => {
                console.warn('[event-log] tab session not claimed; using the shared log', e);
                return undefined;
            }));
        this.logDb = session?.db ?? PRIMARY_DB;
        setActiveLogDb(this.logDb);
        this.tab = session;
        if (session && !claimed) {
            this.sweeper = keepSweeping(session, () => this.publishArchive());
        }
        /* Issue #240 — honour a crash loop that spanned reloads / tab
           deaths: resume its count, and once it reached the limit boot on
           Canvas2D without probing the GPU. An unreadable log is no
           streak. */
        const cleanExit = takeCleanExitToken();
        const [streak, chosen] = await Promise.all([
            within(ANSWER_MS, 'the last crashes', loadRendererStreak()).catch(() => undefined),
            within(ANSWER_MS, 'the renderer', loadRendererPref()).catch(() => undefined),
        ]);
        const policy = crashLoopBootPolicy(streak, Date.now(), cleanExit);
        this.setChoice({
            chosen: chosen ?? this.choice.chosen,
            exitsUnknown: cleanExit === null,
        });
        this.velloTrapStreak = policy.streak;
        if (policy.record === null) {
            void clearRendererStreak().catch(() => undefined);
        } else if (policy.record) {
            void saveRendererStreak(policy.record).catch(() => undefined);
        }
        if (policy.downgrade && this.choice.chosen === 'vello') {
            this.setDowngrade(policy.downgrade);
            this.setChoice({ fallback: 'failed-before' });
            console.warn(
                `[boot] ${policy.downgrade.consecutive_traps} consecutive Vello failures ` +
                    'persisted (< 24 h) — booting on Canvas2D without probing the GPU',
            );
        }
        /* Issue #330 - a reload that carries the document: recover from the
           log instead of starting a session (INIT clears it). Only when the
           log actually holds something; an empty one is a normal boot. */
        const carried = takeCarryOver(this.documentId);
        if (carried) {
            const log = await within(SESSION_MS, 'the log', loadRecoveryLog()).catch(
                () => undefined,
            );
            if (log && (carried.session ?? log.session) === log.session && bringsBack(log)) {
                /* Issue #388 - the carried log keeps its own marker. */
                const clean = within(ANSWER_MS, 'the mark', loadCleanMarker());
                this.mark = { clean: (await clean.catch(() => undefined)) !== false };
                await this.publishArchive();
                this.worker.terminate();
                this.pendingCause = 'page-reload';
                await this.recover(canvas);
                return;
            }
        }
        /* Issue #388 - a plain reload: `INIT` clears the event log, so a
           previous generation's UNSAVED session is set aside first and
           offered back instead of being silently lost. */
        if (!(await this.stashPreviousSession())) {
            /* Issue #646 - it could not be set aside (a full quota is the
               likely cause: the archive is a second copy of the log). A new
               session would clear it, so reopen it in place instead, like a
               carried-over reload: the log keeps it, the document is back
               on screen, and the recovery report says why. */
            this.mark = { clean: false };
            this.worker.terminate();
            this.pendingCause = 'session-kept';
            await this.recover(canvas);
            return;
        }
        this.tail.reset(true);
        const started = this.send(
            {
                type: 'INIT',
                canvas,
                documentId: this.documentId,
                logDb: this.logDb,
                ...(this.rowKey ? { rowKey: this.rowKey } : {}),
                log: this.newLog(),
                ...(this.mockBackend ? { mockBackend: this.mockBackend } : {}),
                ...(this.probesGpu ? { probeGpu: true } : {}),
            },
            [canvas],
        );
        this.releaseHeldCommands();
        const r = await started;
        if (!r.ok) throw new Error(r.error);
        this.logIsOurs = true;
        this.workerIsolated = r.crossOriginIsolated === true;
        this.activeRenderer = r.renderer ?? 'canvas2d';
        this.bootProbed = r.probed === true;
        this.noteProbe();
        this.noteGenerationStart();
        this.armStableTimer();
        if (r.logOpen) this.offerUnreadSession();
    }

    /** Issue #1128 - the log is opened for a session of its own: what it holds
     *  until then is another one's, or this one's before it could not be read. */
    private newLog(): LogStart {
        const session = newId();
        this.logSession = this.tailOf = session;
        const note = this.logUnread ? readPageNote(this.logDb) : undefined;
        return { session, unread: this.logUnread, ...(note ? { note } : {}) };
    }

    /** Issue #1128 - whether the log of `session` is the one this page writes. One
     *  that could not be opened for it is another session's, whose document must
     *  never come back in the place of this one. */
    private isOurs(session: string | undefined): boolean {
        return (this.logSession ?? session) === session;
    }

    /** Issue #1128 - the worker has the log now, and has set aside what it held:
     *  edits nobody could look at when the page started. */
    private offerUnreadSession(): void {
        if (!this.logUnread) return;
        this.logUnread = false;
        void listArchive().then(
            (sessions) => this.setPrevious(sessions),
            () => undefined,
        );
    }

    /** Issue #388 - copy the previous generation's log into the archive
     *  ring when it holds unsaved edits (clean marker `false`), then
     *  publish whatever the ring holds (it may predate this boot: an
     *  undecided session survives further reloads). Issue #426 - the log
     *  here is THIS tab's own (its previous page generation, or a primary
     *  whose owning tab is gone): a live tab's log is never touched.
     *  Issue #646 - resolves `false` when the log holds unsaved edits that
     *  could NOT be set aside: the caller must not start a new session over
     *  it. Issue #1128 - a log that cannot even be inspected is the worker's
     *  to set aside, once it can be opened. */
    private async stashPreviousSession(): Promise<boolean> {
        const status = await within(ANSWER_MS, 'the log', inspectActiveLog()).catch((e: unknown) => {
            console.warn('[recovery] the previous session could not be inspected', e);
            return undefined;
        });
        this.logUnread = status === undefined;
        let setAside = true;
        if (status?.clean === false && status.hasContent) {
            try {
                /* Issue #446 - nobody goes for one that is no offer here. */
                if (await within(SESSION_MS, 'the log', isLogReadable())) {
                    await makeRoom().catch((e: unknown) =>
                        console.warn('[recovery] an older offer gives way to this session', e),
                    );
                }
                await within(SESSION_MS, 'the copy of the log', archiveLog());
            } catch (e: unknown) {
                /* Issue #446 - what only another tab can read is nothing that
                   could be reopened here. */
                setAside = await within(SESSION_MS, 'the log', loadRecoveryLog()).then(
                    (log) => !bringsBack(log),
                    () => false,
                );
                console.error(
                    '[recovery] the previous unsaved session could not be set aside' +
                        (setAside ? '' : '; reopening it'),
                    e,
                );
            }
        }
        await this.publishArchive();
        return setAside;
    }

    /** Offer what the archive holds, and say how many more wait for a place in
     *  it (issue #443). Where it cannot be read: `otherwise`. */
    private async publishArchive(otherwise: PreviousSession[] = []): Promise<void> {
        /* Whole sessions, where the log has just said that it can be read. */
        const limit = this.logUnread ? ANSWER_MS : SESSION_MS;
        const list = await within(limit, 'the archive', listArchive()).catch((e: unknown) => {
            console.warn('[recovery] the archived sessions could not be listed', e);
            return otherwise;
        });
        const waiting = this.tab ? await waitingSessions(this.tab).catch(() => 0) : 0;
        this.setPrevious(list.map((p, i) => (i === 0 && waiting > 0 ? { ...p, waiting } : p)));
    }

    private setPrevious(next: PreviousSession[]): void {
        this.previous = next;
        for (const fn of this.previousListeners) fn(next[0]);
        for (const fn of this.previousListListeners) fn(next);
    }

    /** Issue #388 - the newest previous session awaiting Recover / Discard. */
    get previousSession(): PreviousSession | undefined {
        return this.previous[0];
    }

    /** Issue #426 - every previous session awaiting a decision (the
     *  archive ring, newest first). */
    get previousSessions(): PreviousSession[] {
        return this.previous;
    }

    /** Issue #388 - observe `previousSession` changes. */
    onPreviousSession(fn: (p: PreviousSession | undefined) => void): () => void {
        this.previousListeners.add(fn);
        return () => {
            this.previousListeners.delete(fn);
        };
    }

    /** Issue #426 - observe `previousSessions` changes. */
    onPreviousSessions(fn: (p: PreviousSession[]) => void): () => void {
        this.previousListListeners.add(fn);
        return () => {
            this.previousListListeners.delete(fn);
        };
    }

    /** Issue #98 - the keys that wait for an engine to go to, in their order
     *  (`HiddenInput`, `PostOrder.ahead`). They are in no log; a page that goes
     *  leaves them to the next one (#1273). */
    typedAhead: () => ReadonlyArray<Command | undefined> = () => [];

    /** Issue #1436 - how many of them are for another document that is on its
     *  way: they go with the page, but change nothing in this one. */
    typedForNext: () => number = () => 0;

    /** Issue #388 - whether closing the document now would lose edits: it
     *  differs from the last save and no carry-over is prepared. */
    get hasUnsavedChanges(): boolean {
        const typed = this.typedAhead().length > this.typedForNext();
        return typed || (!this.mark.clean && !this.carryOverPrepared);
    }

    /** Issue #1370 - whether the engine still has changes to make: the mark is
     *  folded from its answers. Of a document that is on its way nobody knows. */
    get changesUnderWay(): boolean {
        if (this.carryOverPrepared) return false;
        const sent = [...this.inflightCommands.values()];
        const opened = sent.findLastIndex(({ cmd }) => commandMeta(cmd.type).new_document);
        return sent.slice(opened + 1).some(changesDocument);
    }

    /**
     * Issue #388 - the banner's "Recover": replace the live session with
     * an archived one (issue #426: `id` picks the ring entry; default the
     * newest). The live worker is retired (its log head flushed), the
     * entry becomes this tab's active event log, and the engine respawns
     * through the normal recovery path (`cause = 'session-restore'`).
     * Resolves once the recovery settles. A failed restore leaves the
     * archive in place; the other ring entries stay offered.
     *
     * Issue #649 - the retired worker is TERMINATED before the active log
     * is touched (a retirement that timed out leaves it running, and its
     * late writes would land in the restored log), and the session being
     * replaced is set aside first when it holds unsaved edits: it becomes
     * an offer of its own, so Recover never drops work. If it cannot be set
     * aside, nothing is swapped: the live session comes back and the call
     * rejects.
     *
     * Issue #1464 - what is typed from the press on is for the document that
     * is brought back, as behind File > Open (#259). It waits in the page: the
     * engine that is stopped would take it along into its own document, and
     * then there is none for up to 5.5 seconds.
     */
    async recoverPreviousSession(id?: string): Promise<void> {
        const target = id === undefined ? this.previous[0] : this.previous.find((p) => p.id === id);
        if (!target) return;
        if (this.recoveryPending) return this.recoveryPending.promise;
        if (this.recovering || this.retiring) return;
        const arrived = nextDocumentFor(this).announce();
        try {
            await this.bringBack(target.id, (cause) => {
                this.handOver(cause);
                arrived(); // The shell knows that there is no engine: the keys go on waiting.
            });
        } finally {
            arrived(); // Nothing was stopped: they go to the document that stays.
        }
    }

    /** `start`: the next engine, for whichever log is the active one by then. */
    private async bringBack(id: string, start: (cause: RecoveryCause) => void): Promise<void> {
        this.retiring = true;
        const generation = this.generations;
        let retired: WorkerReply;
        try {
            retired = await this.retireWorker(!this.mark.clean || this.writesInFlight > 0);
        } finally {
            this.retiring = false;
        }
        if (this.generations !== generation || retired.trap || this.recovering) return;
        if (retired.unlogged) throw new Error(NOT_SET_ASIDE);
        if (!retired.ok) {
            console.warn('[recovery] session restore: the worker did not retire cleanly', retired.error);
        }
        this.haltWorker(retired.ok);
        const done = this.recoveryPending!.promise;
        /* What it still writes must not get into the session brought back. */
        if (!retired.ok) await new Promise((stopped) => setTimeout(stopped, STOPPED_MS));
        /* Issue #98 - this session is set aside from what is stored of it, and from what
           an engine that hangs never came to (#1370). */
        const stored = await this.storeTail();
        this.leaveTail([]);
        let setAside: string | undefined;
        const unsaved = (!stored && !this.mark.clean) || (await this.activeLogUnsaved());
        /* Issue #1022 - this document gives way to another one, too. */
        if (unsaved || this.onlyDownloaded) {
            try {
                if (!stored) throw new Error('the event log does not have every edit');
                const copy = archiveLog(undefined, { leaving: id, replaced: !unsaved });
                setAside = await within(SESSION_MS, 'the copy of the log', copy);
            } catch (e: unknown) {
                console.error('[recovery] the current session could not be set aside', e);
                if (unsaved) {
                    this.staysOpen(); // This page goes on with its own tail.
                    start('engine-reload');
                    await done;
                    throw new Error(NOT_SET_ASIDE);
                }
            }
        }
        const restored = await restoreArchive(id).catch((e: unknown) => {
            console.error('[recovery] the previous session could not be restored', e);
            return false;
        });
        if (!restored) {
            /* Nothing was swapped: bring the live session back as it was,
               and take back the copy of it just set aside. */
            if (setAside !== undefined) await discardArchive(setAside).catch(() => undefined);
            await this.publishArchive();
            start('engine-reload');
            return done;
        }
        await this.publishArchive();
        void done.then(() => this.sweeper?.look());
        this.mark = { clean: false };
        this.logSession = undefined;
        this.tail.reset(false);
        start('session-restore');
        return done;
    }

    /** Issue #98 - write what the worker could not, once it is gone. Whether the
     *  log has all of this document now. */
    private async storeTail(): Promise<boolean> {
        const { held, spelled } = this.tail;
        if (held.length === 0) return spelled;
        const write = async (): Promise<boolean> => {
            /* The rows of another session count from 1 as well (#1128). */
            const session = await loadLogSession();
            if (!this.isOurs(session)) return false;
            continueLog(session);
            /* Issue #446 - as the worker writes them. */
            const now = this.isSecret ? { sealed: true as const } : {};
            for (const { seq, cmd, ...keeping } of held) {
                await appendCommand(seq, cmd, { ...keeping, ...now });
            }
            if (!this.mark.clean) await writeCleanMarker(false);
            return spelled;
        };
        try {
            return await within(SESSION_MS, 'the newest changes', write());
        } catch (e: unknown) {
            console.warn('[recovery] the newest changes could not be stored', e);
            return false;
        }
    }

    /** Issue #649 - whether the active log holds edits that were never
     *  saved: the client's fold says so, or the log's own marker does (it
     *  also covers a retirement that timed out before every reply was
     *  folded). An unreadable log counts as unsaved; an empty one cannot
     *  hold anything to lose. */
    private async activeLogUnsaved(): Promise<boolean> {
        const status = await within(ANSWER_MS, 'the log', inspectActiveLog()).catch(
            () => undefined,
        );
        if (status === undefined) return true;
        return status.hasContent && (!this.mark.clean || status.clean !== true);
    }

    /** Issue #1022 - said by whoever downloads the bytes of a `.docx` save:
     *  the document counts as saved, but nobody can say whether that file
     *  exists (the browser's own box may have been cancelled). */
    savedAsDownload(): void {
        this.mark = foldDownload(this.mark);
    }

    private get onlyDownloaded(): boolean {
        return this.mark.clean && this.mark.download === true;
    }

    /**
     * Issue #1022 - before another document takes this one's place: when all
     * that was saved of it is a download, a copy of the session joins the
     * archive ring, made by the worker behind every command sent so far. The
     * caller then replaces the document and says how it went: `offer()`
     * publishes the copy (the recovery banner), `drop()` throws it away, the
     * document is still here. `undefined`: there is nothing to keep, or no
     * copy could be made.
     */
    async setSessionAside(): Promise<SessionAside | undefined> {
        if (!this.onlyDownloaded) return undefined;
        const r = await this.send({ type: 'SET_ASIDE' });
        const id = r.aside;
        if (!r.ok || id === undefined) {
            console.warn('[recovery] the replaced document could not be set aside', r.error);
            return undefined;
        }
        return {
            offer: () => this.publishArchive(this.previous),
            drop: () => discardArchive(id).catch(() => undefined),
        };
    }

    /** Issue #388 - the banner's "Discard": drop an archived session
     *  (issue #426: `id` picks the ring entry; default the newest). The offer
     *  goes at once: on a busy disk the browser took more than a minute to
     *  delete it. A page that is gone before that has decided all the same
     *  (`discardArchive`). When it cannot be deleted the offer is back, and the
     *  caller hears why. */
    async discardPreviousSession(id?: string): Promise<void> {
        const before = this.previous;
        const target = id ?? before[0]?.id;
        if (target === undefined) return;
        this.setPrevious(before.filter((p) => p.id !== target));
        try {
            await discardArchive(target);
        } catch (e: unknown) {
            await this.publishArchive(before);
            throw e;
        }
        await this.publishArchive(this.previous);
        void this.sweeper?.look();
    }

    /** Issue #426 - the banner's "Dismiss": record that the offered
     *  sessions were seen and left undecided. They stay in the ring and are
     *  offered again at the next boot, but a full ring evicts them first.
     *  Issue #1022 - a replaced document was saved as far as anybody knows:
     *  it is offered once, so a dismissed offer is over. */
    async dismissPreviousSessions(): Promise<void> {
        const replaced = this.previous.filter((p) => p.replaced);
        for (const p of replaced) await discardArchive(p.id);
        const ids = this.previous
            .filter((p) => !p.replaced && p.decision !== 'seen')
            .map((p) => p.id);
        await markArchiveSeen(ids);
        if (replaced.length === 0 && ids.length === 0) return;
        this.previous = this.previous
            .filter((p) => !p.replaced)
            .map((p) => ({ ...p, decision: 'seen' as const }));
        if (replaced.length > 0) this.setPrevious(this.previous);
    }

    /** Issue #240 — whether the current worker generation probed for the
     *  GPU renderer. */
    get rendererProbed(): boolean {
        return this.bootProbed;
    }

    /** Whether the next generation probes for it: chosen (#233), and not
     *  given up after a crash loop (#99, #240). */
    private get probesGpu(): boolean {
        return this.choice.chosen === 'vello' && this.downgrade === undefined;
    }

    /** Issue #444 - what somebody chose, and what became of it. */
    get rendererChoice(): RendererChoice {
        return this.choice;
    }

    onRendererChoice(fn: (choice: RendererChoice) => void): () => void {
        this.choiceListeners.add(fn);
        return () => {
            this.choiceListeners.delete(fn);
        };
    }

    private setChoice(change: Partial<RendererChoice>): void {
        this.choice = { ...this.choice, ...change };
        for (const fn of this.choiceListeners) fn(this.choice);
    }

    /** Issue #331 - a generation came up: did the chosen renderer? */
    private noteProbe(): void {
        if (!this.bootProbed) return;
        this.setChoice({ fallback: this.activeRenderer === 'vello' ? undefined : 'no-adapter' });
    }

    /** Issue #240 — observe the crash-loop downgrade (set at boot from the
     *  persisted streak, or by a recovery). Returns the unsubscribe. */
    onRendererDowngrade(fn: (d: RendererDowngrade | undefined) => void): () => void {
        this.downgradeListeners.add(fn);
        return () => {
            this.downgradeListeners.delete(fn);
        };
    }

    /**
     * Issue #240 — the Dev HUD's "retry Vello": forget the crash-loop
     * record and probe the GPU renderer again.
     *
     * Issue #270 — IN PLACE, never a reload: a reload is a new session,
     * whose boot clears the event log, so an unsaved document was lost.
     * Instead the live worker is RETIRED — it applies everything already
     * dispatched, snapshots the log head, flushes its event-log writes and
     * closes itself — and the shell respawns it exactly like a crash
     * recovery, but without a trap: `onCrash` remounts a fresh
     * `<canvas>` (whose context is not fixed yet), `recover()` restores
     * the document, selection, undo window and zoom from the log, and,
     * the downgrade being lifted, re-probes the GPU. Commands sent after
     * the retirement settle like requests to a trapped worker. If the
     * retry generation traps on Vello again, the ordinary #99 streak
     * counts it from zero.
     */
    retryGpuRenderer(): Promise<void> {
        return this.setRenderer('vello');
    }

    /**
     * Issue #428 - the Settings menu's renderer switch, on the same
     * in-place retire-respawn path as {@link retryGpuRenderer} (#270): the
     * document, selection, undo window and zoom survive, nothing reloads.
     * `'vello'` lifts any downgrade and probes for the GPU (an adapter-
     * less machine lands on Canvas2D, reported by `rendererChoice`);
     * `'canvas2d'` goes back to the renderer of everybody who chose none
     * (#233). A no-op while a recovery / retirement is already running. The
     * next page starts with the same choice (#444).
     */
    async setRenderer(kind: 'vello' | 'canvas2d'): Promise<void> {
        const done = await this.switchRendererInPlace(kind);
        /* Resolve once the new generation is up, so `renderer` is current. */
        await done;
    }

    /** Resolves to the recovery's settle promise (when one was started). */
    private async switchRendererInPlace(
        kind: 'vello' | 'canvas2d',
    ): Promise<Promise<void> | undefined> {
        if (this.recovering || this.retiring) return undefined;
        this.retiring = true;
        const generation = this.generations;
        let retired: WorkerReply;
        try {
            this.setChoice({ chosen: kind, fallback: undefined });
            await saveRendererPref(kind).catch((e: unknown) =>
                console.warn('[recovery] the chosen renderer is not kept', e),
            );
            if (kind === 'vello') {
                await clearRendererStreak().catch((e: unknown) =>
                    console.warn('[recovery] renderer streak not cleared', e),
                );
                if (this.stableTimer !== undefined) {
                    clearTimeout(this.stableTimer);
                    this.stableTimer = undefined;
                }
                this.velloTrapStreak = 0;
                this.streakLive = false;
                this.setDowngrade(undefined);
            }
            retired = await this.retireWorker();
        } finally {
            this.retiring = false;
        }
        /* A trap while retiring already runs the ordinary recovery (with
           the downgrade lifted, it re-probes too): nothing left to do. */
        if (this.recovering || this.generations !== generation || retired.trap) return undefined;
        if (!retired.ok) {
            console.warn('[recovery] renderer switch: the worker did not retire cleanly', retired.error);
        }
        this.markRecoveryPending();
        const done = this.recoveryPending!.promise;
        this.respawnAfterRetire('renderer-retry', retired.ok);
        return done;
    }

    private markRecoveryPending(): void {
        if (this.recoveryPending) return;
        let settle!: () => void;
        const promise = new Promise<void>((r) => (settle = r));
        this.recoveryPending = { promise, settle, since: Date.now() };
    }

    /** Issue #1135 - whether the recovery under way gets nowhere: it has had
     *  `RECOVERY_PATIENCE_MS`, and the files of the engine are not there. */
    private async recoveryHangs(): Promise<boolean> {
        const pending = this.recoveryPending;
        if (!pending) return false;
        let timer: ReturnType<typeof setTimeout> | undefined;
        const patience = new Promise<void>((resolve) => {
            const left = pending.since + RECOVERY_PATIENCE_MS - Date.now();
            timer = setTimeout(resolve, Math.max(0, left));
        });
        await Promise.race([pending.promise, patience]);
        clearTimeout(timer);
        if (this.recoveryPending !== pending || this.engineUp) return false;
        pending.since = Date.now();
        return true;
    }

    /**
     * Issue #330 — the crash overlay's "Reload engine": restart the engine
     * IN PLACE from the event log, never a page reload (a reload is a new
     * session, whose boot clears the log — the document was lost). A
     * recovery already under way is joined, not repeated. Otherwise the
     * live worker is retired (everything dispatched is applied, the log
     * head snapshotted and flushed — the #270 path) and respawned exactly
     * like a crash recovery. A worker that does not answer the retirement
     * within `RETIRE_TIMEOUT_MS` is terminated anyway: the log already
     * holds everything it acknowledged. Resolves once the recovery
     * settles. Issue #1135 - a recovery that waits for files that do not come
     * is given up and begun again.
     */
    async restartInPlace(): Promise<void> {
        const under = this.recoveryPending?.promise;
        const hangs = await this.recoveryHangs();
        if (under && !hangs) return under;
        if (this.retiring) return;
        this.retiring = true;
        const generation = this.generations;
        let retired: WorkerReply;
        try {
            retired = hangs
                ? { ok: false, error: 'the engine did not start' }
                : await this.retireWorker();
        } finally {
            this.retiring = false;
        }
        const joined = this.recoveryPending as { promise: Promise<void> } | undefined;
        if (joined && !hangs) return joined.promise;
        if (this.generations !== generation || retired.trap) return;
        if (!retired.ok) {
            console.warn('[recovery] engine reload: the worker did not retire cleanly', retired.error);
        }
        this.markRecoveryPending();
        const done = this.recoveryPending!.promise;
        this.respawnAfterRetire('engine-reload', retired.ok);
        return done;
    }

    /** Retire the live worker (RETIRE), bounded by `RETIRE_TIMEOUT_MS`.
     *  `keepUnlogged` (issue #1128): it stays, and says `unlogged`, when it has
     *  edits the event log did not take. */
    private retireWorker(keepUnlogged = false): Promise<WorkerReply> {
        let timer: ReturnType<typeof setTimeout> | undefined;
        const timeout = new Promise<WorkerReply>((resolve) => {
            timer = setTimeout(
                () => resolve({ ok: false, error: 'worker did not answer the retirement' }),
                RETIRE_TIMEOUT_MS,
            );
        });
        return Promise.race([this.send({ type: 'RETIRE', keepUnlogged }), timeout]).finally(() => {
            if (timer !== undefined) clearTimeout(timer);
        });
    }

    /** Terminate the retired worker, settle its requests and hand over to
     *  the shell (`onCrash` remounts a fresh canvas -> `recover()`). */
    private respawnAfterRetire(cause: RecoveryCause, retired: boolean): void {
        this.haltWorker(retired);
        this.handOver(cause);
    }

    /** Issue #649 - stop the retired worker for good: terminate it (nothing
     *  it still had queued may reach the event log any more), settle what
     *  it will never answer, and mark the recovery under way (dispatches
     *  fail fast until `recover()` respawns). Issue #98 - `retired`: it had
     *  finished everything sent before the retirement; one that had not hangs in
     *  a command. */
    private haltWorker(retired: boolean): void {
        this.worker.terminate();
        const fatal = retired ? undefined : this.firstWaiting;
        this.tail.died(this.inflightCommands.values(), fatal, this.engineUp);
        this.engineUp = false;
        this.recovering = true;
        for (const resolve of this.pending.values()) {
            resolve({ ok: false, error: 'engine worker restarted in place' });
        }
        this.pending.clear();
        this.abandonWrites();
        this.markRecoveryPending();
    }

    /** Hand a halted worker's respawn to the shell (`onCrash` remounts a
     *  fresh canvas -> `recover()`). */
    private handOver(cause: RecoveryCause): void {
        this.pendingCause = cause;
        this.onCrash(cause);
    }

    /**
     * Issue #330 — the crash overlay's "Reload page": make the coming page
     * reload carry the document. The live worker (if any) is retired so
     * the log holds its head, then a one-shot token is left in
     * `sessionStorage`; the next boot's `init()` honours it by recovering
     * from the log instead of starting a new session (which would clear
     * it). A plain reload without this call still starts a new session.
     *
     * Issue #98 - where the log did not take all of the document the browser
     * asks before the page goes, as for any reload with unsaved edits. Whoever
     * leaves then gets what is stored, and is told of the gap (#390).
     */
    async prepareCarryOver(): Promise<void> {
        let restart: (() => void) | undefined;
        let whole = true;
        let hangsIn: SentCommand | undefined;
        if (!this.recoveryPending && !this.recovering && !this.retiring) {
            this.retiring = true;
            const generation = this.generations;
            let retired: WorkerReply;
            try {
                retired = await this.retireWorker(true);
            } finally {
                this.retiring = false;
            }
            /* A worker that says so goes on: there is none to start again. */
            if (retired.unlogged) whole = false;
            else {
                if (!retired.ok && this.firstWaiting) [hangsIn] = this.inflightCommands.values();
                restart = () => {
                    if (this.recovering || this.generations !== generation) return;
                    this.respawnAfterRetire('engine-reload', retired.ok);
                };
            }
        }
        /* Issue #98 - this page is about to go, and its rows with it: also while an
           engine is coming up that would write them, or never comes up. */
        if (whole) whole = await this.storeTail();
        writeCarryOver(this.documentId, this.logSession);
        this.carryOverPrepared = whole;
        this.hangsIn = hangsIn;
        this.watchCarryOver(restart);
    }

    /**
     * Issue #428 - `carryOverPrepared` mutes the unload guard because the
     * reload that follows `prepareCarryOver()` carries the document. If
     * that reload never happens (the caller threw, the navigation was
     * blocked or cancelled) the page is still alive: the flag would keep
     * the guard disabled for good. The page coming back to `visible` (or
     * restoring from the bfcache) without a `pagehide` in between - or
     * `CARRY_OVER_WATCH_MS` passing with the page still up - means no
     * reload is under way: drop the flag and the one-shot token, which
     * re-arms the guard (it reads `hasUnsavedChanges` live), and `restart` the
     * engine that was stopped for it (issue #443): what was typed since then
     * waits for the next one.
     */
    private watchCarryOver(restart: (() => void) | undefined): void {
        this.cancelCarryOverWatch?.();
        const g = globalThis;
        if (typeof g.addEventListener !== 'function') return;
        let left = false;
        let timer: ReturnType<typeof setTimeout> | undefined;
        const stop = (): void => {
            g.removeEventListener('pagehide', onHide);
            g.removeEventListener('pageshow', onShow);
            g.document?.removeEventListener('visibilitychange', onVisible);
            if (timer !== undefined) clearTimeout(timer);
            if (this.cancelCarryOverWatch === stop) this.cancelCarryOverWatch = undefined;
        };
        const abandon = (): void => {
            stop();
            this.carryOverPrepared = false;
            this.hangsIn = undefined;
            try {
                g.sessionStorage?.removeItem(CARRY_OVER_KEY);
            } catch {
                /* storage blocked: nothing to clear */
            }
            console.warn('[recovery] the prepared page reload did not happen; the engine is back');
            restart?.();
        };
        const onHide = (): void => {
            left = true;
        };
        const onShow = (): void => abandon();
        const onVisible = (): void => {
            if (g.document?.visibilityState === 'visible' && !left) abandon();
        };
        g.addEventListener('pagehide', onHide);
        g.addEventListener('pageshow', onShow);
        g.document?.addEventListener('visibilitychange', onVisible);
        timer = setTimeout(() => {
            if (!left) abandon();
        }, CARRY_OVER_WATCH_MS);
        this.cancelCarryOverWatch = stop;
    }

    /** Issue #333 — current checkpoint health (`failing` once the retries
     *  of a failed snapshot write are exhausted). */
    get checkpointStatus(): CheckpointStatus {
        return this.checkpoint;
    }

    /** Issue #333 — failed snapshot writes seen this session (the
     *  telemetry counter). */
    get checkpointFailures(): number {
        return this.checkpointFailureTotal;
    }

    /** Issue #616 — observe the pictures a shell-handled paste (#613)
     *  left behind (`EngineClientLike.onPasteNotes`). */
    onPasteNotes(fn: (notes: PictureLeftOut[]) => void): () => void {
        this.pasteNoteListeners.add(fn);
        return () => {
            this.pasteNoteListeners.delete(fn);
        };
    }

    /** Issue #616 — report pictures a shell-handled paste (#613) could not
     *  bring in, or files that are no pictures (#897); `@nge/core`
     *  `lastPasteNotes()` shows them like the engine's own rich-paste
     *  report. */
    reportPasteNotes(notes: PictureLeftOut[]): void {
        if (notes.length === 0) return;
        for (const fn of this.pasteNoteListeners) fn(notes);
    }

    /** Issue #1258 - what the document in the window is called from here on
     *  (`undefined`: it has no name). It is kept with the session. */
    nameDocument(name: string | undefined): void {
        if (name === this.documentName) return;
        this.documentName = name;
        void this.send({ type: 'DOCUMENT_NAMED', name });
    }

    /** Issue #837 - `html` is on the clipboard as the copy `copy`: this browser
     *  keeps the pictures it only names, in place of those of the copy before. */
    keepPictures(copy: string, html: string): void {
        const pictures = namedPictures(html);
        const kept = this.send({ type: 'KEEP_PICTURES', copy, at: Date.now(), pictures });
        void whileWriting(copy, kept).catch(() => undefined);
    }

    /** Issue #333 — observe checkpoint health changes. */
    onCheckpointStatus(fn: (s: CheckpointStatus) => void): () => void {
        this.checkpointListeners.add(fn);
        return () => {
            this.checkpointListeners.delete(fn);
        };
    }

    /** Issue #333 — fires once per failed snapshot write (every retry
     *  counts), with the length of the current failure run. */
    onCheckpointFailure(fn: (failures: number) => void): () => void {
        this.checkpointFailureListeners.add(fn);
        return () => {
            this.checkpointFailureListeners.delete(fn);
        };
    }

    private setCheckpoint(next: CheckpointStatus): void {
        const prev = this.checkpoint;
        if (
            next.failing === prev.failing &&
            next.failures === prev.failures &&
            next.journalFailing === prev.journalFailing &&
            next.lastError === prev.lastError
        ) {
            return;
        }
        this.checkpoint = next;
        for (const fn of this.checkpointListeners) fn(next);
    }

    /** Issue #390 - every event with `failures > 0` reports exactly one
     *  failed attempt (the worker sends the exhausting failure as a single
     *  `ok: false` event); a `failures: 0` event ends the run. */
    private onCheckpointState(evt: Extract<Event, { type: 'CHECKPOINT_STATE' }>): void {
        if (evt.failures > 0) {
            this.checkpointFailureTotal += 1;
            for (const fn of this.checkpointFailureListeners) fn(evt.failures);
        }
        const next: CheckpointStatus = {
            failing: !evt.ok,
            failures: evt.failures,
            journalFailing: evt.journal_failing === true,
        };
        if (evt.last_error !== undefined) next.lastError = evt.last_error;
        this.setCheckpoint(next);
        if (evt.failures === 0) this.offerUnreadSession();
    }

    /** Worker generations spawned so far (1 = boot; +1 per recovery). */
    get generation(): number {
        return this.generations;
    }

    /** Issue #99 — the crash-loop downgrade in force for this session, or
     *  `undefined` while the GPU backend is still trusted. */
    get rendererDowngrade(): RendererDowngrade | undefined {
        return this.downgrade;
    }

    /** Issue #99 — a generation that survives STABLE_GENERATION_MS ends a
     *  trap streak. Never lifts an active downgrade (that stays for the
     *  session: the GPU path already proved it can crash-loop). */
    private armStableTimer(): void {
        if (this.stableTimer !== undefined) clearTimeout(this.stableTimer);
        this.stableTimer = setTimeout(() => {
            this.stableTimer = undefined;
            this.velloTrapStreak = 0;
            /* Issue #240 — a STABLE Vello generation ends the persisted
               streak too. A Canvas2D generation says nothing about the
               GPU path: a persisted downgrade keeps decaying on its own. */
            if (this.activeRenderer === 'vello') {
                this.streakLive = false;
                void clearRendererStreak().catch(() => undefined);
            }
        }, STABLE_GENERATION_MS);
    }

    /** D2.3: whether the engine worker reported `crossOriginIsolated === true`. */
    get crossOriginIsolated(): boolean {
        return this.workerIsolated;
    }

    /** Backlog #4: the renderer the worker picked at INIT — `vello` or
     *  `canvas2d`. Set by `init()`; `canvas2d` before INIT completes.
     *  Issue #66 — re-set by every `recover()` from the recovered
     *  engine's own report, so it tracks the worker generation that is
     *  actually painting. */
    get renderer(): string {
        return this.activeRenderer;
    }

    /** Issue #85 — outcome of the most recent `recover()`; `undefined`
     *  until the first recovery. The shell reads `restored` to decide
     *  between re-seeding a blank page and repainting the restored one. */
    get lastRecovery(): RecoveryInfo | undefined {
        return this.lastRecoveryInfo;
    }

    /**
     * Issue #315 — observe completed recoveries. Fires once per
     * `recover()`, AFTER `lastRecovery` holds its outcome (unlike the
     * `RECOVERED` event, which subscribers see before the client has
     * folded the worker's reply into `RecoveryInfo`). Returns the
     * unsubscribe.
     */
    onRecovery(fn: (info: RecoveryInfo) => void): () => void {
        this.recoveryListeners.add(fn);
        return () => {
            this.recoveryListeners.delete(fn);
        };
    }

    /** Issue #1386 - the report again, where more is lost than it said, or issue #1464 -
     *  what was typed meanwhile is not where it was meant to be. */
    onMoreLost(fn: (info: RecoveryInfo) => void): () => void {
        this.moreLostListeners.add(fn);
        return () => {
            this.moreLostListeners.delete(fn);
        };
    }

    /** Issue #1386 - whether something is still to be done in the pages that came back
     *  ({@link LogTail}, `later`). Whoever brings the fonts says when they are there
     *  (`pagesStand`), before anything else is typed. */
    get waitsForPages(): boolean {
        return this.tail.waits;
    }

    /** Issue #1386 - the pages are those somebody clicked on, now painted at `scale`:
     *  what the last engine never came to is posted. `undefined`: they are not, and
     *  nobody can say where it belongs. */
    async pagesStand(scale: number | undefined): Promise<void> {
        const report = this.lastRecoveryInfo;
        if (!report || !this.tail.waits) return;
        if (scale === undefined) {
            const lost = this.tail.giveUp();
            if (lost > 0) this.reportMore({ lostCommands: report.lostCommands + lost });
            return;
        }
        const { generations } = this;
        const then = report.deviceScale ?? scale;
        /* A click counts in the pixels of the screen it was made on. */
        const elsewhere = Math.abs(then - scale) > 0.001 || this.tail.rescales;
        const turnTo = (scale: number): void => {
            if (elsewhere) this.dispatch({ type: 'SET_DEVICE_SCALE', scale }).catch(() => undefined);
        };
        turnTo(then);
        while (this.tail.waits) {
            let told: Promise<Event | undefined> | undefined;
            for (const { cmd, click } of this.tail.give()) {
                const answer = this.dispatch(cmd).catch(() => undefined);
                if (!click) continue;
                this.clicked(cmd); // Another crash may come before the answer.
                told = answer;
            }
            if (!told) break;
            /* Issue #1465 - it does what a click does, before anything that came behind it. */
            const tick = tickOf(await told);
            if (this.generations !== generations || this.recovering) return;
            if (tick && !this.opening) this.dispatch(tick).catch(() => undefined);
        }
        turnTo(scale);
    }

    /** Issue #1465 - the press `cmd` was a click: the button came up where it went down. An
     *  engine that comes to it only after a crash, or in the next page, then has to do what
     *  the page does with the answer. */
    clicked(cmd: Command): void {
        for (const sent of this.inflightCommands.values()) if (sent.cmd === cmd) sent.click = true;
    }

    /** Issue #1464 - the keys that waited for this engine go to it now. When the last one
     *  never followed a click, they stand where the cursor was before it: that is said, and
     *  nothing that was selected there is typed over. */
    keysGo(): void {
        const missed = this.tail.keysGo(this.typedAhead());
        if (missed === undefined) return;
        /* Unless something on its way there leaves the selection behind. */
        const beside = this.pendingEdits > 0 ? undefined : behindSelection(this.selection);
        if (beside) this.dispatch(beside).catch(() => undefined);
        this.reportMore({ typedElsewhere: missed });
    }

    private reportMore(more: Partial<RecoveryInfo>): void {
        if (!this.lastRecoveryInfo) return;
        const info = { ...this.lastRecoveryInfo, ...more };
        this.lastRecoveryInfo = info;
        for (const fn of this.moreLostListeners) fn(info);
    }

    /**
     * Recover after a trap: load the persisted snapshots + command log,
     * spawn a fresh worker, and replay via `Command::Recover` (newest
     * snapshot first, falling back to older ones — issue #241). `canvas` must be a
     * brand-new OffscreenCanvas — the trapped surface is gone.
     */
    async recover(canvas: OffscreenCanvas): Promise<void> {
        try {
            await this.recoverInner(canvas);
        } finally {
            /* Issue #330 - settle the pending-recovery latch, unless the
               replay itself trapped again (a new recovery is then due). */
            if (!this.recovering && this.recoveryPending) {
                this.recoveryPending.settle();
                this.recoveryPending = undefined;
            }
        }
    }

    private async recoverInner(canvas: OffscreenCanvas): Promise<void> {
        /* Issue #270 — read before any await: a trap during this recovery
           starts the next one as a plain `trap`. */
        const cause = this.pendingCause;
        this.pendingCause = 'trap';
        this.logIsOurs = true;
        const turn = ++this.recoveryTurn;
        /* An event-log read failure (IndexedDB rejection / corruption) must
           not strand a dead client — respawn with an empty log instead. */
        const limit = this.tail.holdsAll ? ANSWER_MS : SESSION_MS;
        const found = await within(limit, 'the log', loadRecoveryLog()).catch((e: unknown) => {
            console.error('event log unreadable; recovering without it', e);
            this.logUnread = true;
            return undefined;
        });
        /* Issue #1135 - begun again meanwhile, on a newer canvas. */
        if (turn !== this.recoveryTurn) throw new Error('a newer recovery took over');
        const stored = found && this.isOurs(found.session) ? found : undefined;
        if (stored) this.logSession = stored.session;
        const recoveryLog = stored ?? emptyRecoveryLog();
        this.secretComing = recoveryLog.secret === true;
        this.getReadyToSeal();
        if (FROM_ANOTHER_PAGE.has(cause)) this.documentName = recoveryLog.documentName;
        /* Issue #1370 - and what the page that wrote the log had besides: once, or
           it would take the place of what this page has by now. */
        if (recoveryLog.pageTail && this.tailOf !== recoveryLog.session) {
            this.tailOf = recoveryLog.session;
            this.tail.takeUp(recoveryLog.pageTail);
            await within(ANSWER_MS, 'the log', dropPageTail()).catch(() => undefined);
            if (turn !== this.recoveryTurn) throw new Error('a newer recovery took over');
        }
        /* Issue #98 - and what only this page has: the rows that were on their
           way into the storage, the commands the engine never came to. Where
           nothing is stored at all, a page that holds every row since the start
           has the document. */
        const tail = this.tail.handOver(recoveryLog, stored !== undefined);
        const logComplete = recoveryLog.logComplete || (stored === undefined && tail.whole);
        /* Issue #99 — N traps in a row on Vello: stop re-probing the GPU
           (it would pick Vello again and crash-loop) and force Canvas2D for
           this and every later generation of the session. */
        /* Issue #315 — whether THIS recovery trips the downgrade (the
           banner announces it once, not on every later recovery). */
        let downgradedNow = false;
        if (this.downgrade === undefined && this.velloTrapStreak >= VELLO_TRAP_LIMIT) {
            downgradedNow = true;
            this.setDowngrade({
                from: 'vello',
                to: 'canvas2d',
                reason: 'CRASH_LOOP',
                consecutive_traps: this.velloTrapStreak,
            });
            console.warn(
                `[recovery] ${this.velloTrapStreak} consecutive traps on Vello — ` +
                    'booting the recovered engine on Canvas2D',
            );
        }
        this.spawn();
        /* Clear the guard BEFORE awaiting the reply: if the RECOVER replay
           itself traps, handle() runs onTrap() synchronously — ahead of this
           await's continuation — and must re-fire onCrash, not drop it. */
        this.recovering = false;
        const answered = this.send(
            {
                type: 'RECOVER',
                canvas,
                documentId: this.documentId,
                logDb: this.logDb,
                ...(this.rowKey ? { rowKey: this.rowKey } : {}),
                ...(stored ? {} : { log: this.newLog() }),
                ...(stored?.session ? { session: stored.session } : {}),
                candidates: recoveryLog.candidates,
                ...(recoveryLog.parts ? { parts: recoveryLog.parts } : {}),
                commands: tail.commands,
                lastSeq: tail.lastSeq,
                logComplete,
                journalGapSeqs: recoveryLog.journalGapSeqs,
                passwords: this.passwords.all(),
                unstored: tail.unstored,
                ...(tail.recoveredFrom === undefined ? {} : { recoveredFrom: tail.recoveredFrom }),
                ...(tail.unsaved || !this.mark.clean ? { unsaved: true } : {}),
                ...(this.mockBackend ? { mockBackend: this.mockBackend } : {}),
                ...(this.probesGpu ? { probeGpu: true } : {}),
                ...(this.downgrade ? { rendererDowngrade: this.downgrade } : {}),
            },
            [
                canvas,
                /* Issue #212 — candidates naming one package share its
                   bytes: each buffer is transferred once. */
                ...new Set(
                    [
                        ...recoveryLog.candidates.flatMap((c) => [c.snapshot, c.package]),
                        ...(recoveryLog.parts?.values() ?? []),
                    ]
                        .filter((b): b is Uint8Array => b !== undefined)
                        .map((b) => b.buffer as ArrayBuffer),
                ),
            ],
            /* Issue #260 — RECOVER rebuilds the whole engine: a write. */
            true,
        );
        this.releaseHeldCommands();
        const r = await answered;
        /* Issue #98 - no engine writes them now, and the user may load the page anew. */
        if (!r.ok && !this.engineUp) void this.storeTail();
        if (!r.ok) throw new Error(r.error);
        this.tail.handedOver(tail, r.baseSeq);
        this.secretComing = false;
        if (tail.unsaved) this.mark = { clean: false };
        this.activeRenderer = r.renderer ?? 'canvas2d';
        if (r.crossOriginIsolated !== undefined) this.workerIsolated = r.crossOriginIsolated;
        this.bootProbed = this.probesGpu;
        this.noteProbe();
        const recovered = r.evt?.type === 'RECOVERED' ? r.evt : undefined;
        const deviceScale = recovered?.device_scale;
        /* Issue #906 — a new engine: only what the log brought back. */
        this.documentHeld = recovered?.document_restored === true;
        const logTruncated = r.restored !== true && r.logComplete === false;
        /* Issue #1386 - whether these are the pages somebody clicked on. */
        const asItWas =
            this.documentHeld &&
            deviceScale !== undefined &&
            this.opening === undefined &&
            !(logTruncated || r.tailDropped || r.packageLost || r.journalGap);
        this.lastRecoveryInfo = {
            restored: r.restored === true,
            appliedCommands: r.appliedCommands ?? 0,
            renderer: this.activeRenderer,
            zoom: recovered?.zoom ?? 1,
            deviceScale,
            layoutRestored: deviceScale !== undefined,
            rendererDowngrade: recovered?.renderer_downgrade,
            snapshotFallbacks: r.snapshotFallbacks ?? 0,
            logTruncated,
            packageFallbacks: r.packageFallbacks ?? 0,
            packageLost: r.packageLost === true,
            pinnedBase: r.pinnedBase === true,
            tailDropped: r.tailDropped === true,
            rendererDowngraded: downgradedNow && recovered?.renderer_downgrade !== undefined,
            rendererUnavailable:
                cause === 'renderer-retry' && this.choice.fallback === 'no-adapter',
            baseSnapshotAt: r.restored === true ? r.baseTakenAt : undefined,
            journalGap: r.journalGap ?? 0,
            boundsRepaired: r.boundsRepaired ?? 0,
            refusedCommands: r.refusedCommands ?? 0,
            layoutDependentCommands: r.layoutDependentCommands ?? 0,
            skippedCommands: r.skippedCommands ?? 0,
            rescuedCommands: tail.unstored.length,
            lostCommands: tail.lost + (asItWas ? 0 : this.tail.giveUp()),
            cause,
            documentName: this.documentName,
        };
        /* Whatever it was called while there was no engine to tell. */
        if (this.documentName) void this.send({ type: 'DOCUMENT_NAMED', name: this.documentName });
        this.noteGenerationStart();
        if (this.lastRecoveryInfo.logTruncated) {
            console.error(
                '[recovery] no persisted snapshot restored and the event log was pruned — ' +
                    'the document could not be rebuilt',
            );
        }
        if (this.lastRecoveryInfo.tailDropped) {
            console.error(
                '[recovery] only the pinned base snapshot restored — edits made after it ' +
                    'were lost',
            );
        }
        if (this.lastRecoveryInfo.packageLost) {
            console.error(
                '[recovery] the recovered document lost its source package — saving ' +
                    'drops the original file’s sibling parts',
            );
        }
        this.armStableTimer();
        if (r.logOpen) this.offerUnreadSession();
        /* Issue #315 — after `lastRecovery` is final. */
        const info = this.lastRecoveryInfo;
        for (const fn of this.recoveryListeners) fn(info);
    }

    /**
     * Issue #85 — `Command::Snapshot`: the versioned engine snapshot
     * (`engine::snapshot` envelope) of the live session. Read-only; the
     * same bytes the worker persists on its cadence.
     */
    async snapshot(): Promise<Uint8Array> {
        const evt = await this.dispatch({ type: 'SNAPSHOT', seq: undefined });
        if (evt.type !== 'SNAPSHOT') {
            throw new Error(evt.type === 'ERROR' ? evt.message : `snapshot: unexpected ${evt.type}`);
        }
        return evt.bytes;
    }

    /**
     * Issue #85 fault injection (test hook, ts/e2e/crash-recovery.spec.ts):
     * make the worker trap the wasm instance for real after its next
     * `afterCommands` logged commands, flushing the event log first. Unlike
     * `forceTrap()` this exercises the genuine `RuntimeError` → close →
     * respawn → `RECOVER` path. Issue #98 — `inside`: the last of those
     * commands is the one the engine dies in, with nothing flushed.
     */
    async armTrap(afterCommands = 1, { inside = false } = {}): Promise<void> {
        const r = await this.send({
            type: 'ARM_TRAP',
            after_commands: afterCommands,
            ...(inside ? { inside } : {}),
        });
        if (!r.ok) throw new Error(r.error);
    }

    /** Issue #1179 - resolves once the pages with a canvas show the pictures of
     *  every command sent so far: they are decoded between the commands. */
    async picturesPainted(): Promise<void> {
        const r = await this.send({ type: 'PICTURES_PAINTED' });
        if (!r.ok) throw new Error(r.error);
    }

    /** Issue #1458 - paint the pages on new stores: the browser shows none of what
     *  was painted (`page-shown.ts`). */
    async reshowPages(): Promise<void> {
        const r = await this.send({ type: 'RESHOW_PAGES' });
        if (!r.ok) throw new Error(r.error);
    }

    /**
     * Issue #96 test hook (DEV builds only; the worker refuses it in a
     * production build): opaque non-white pixel count per page surface
     * the CURRENT worker generation holds, read back worker-side — the
     * only paint evidence headless Chrome offers for the full app. `-1`
     * for a surface without a 2d context (Vello page 0); a page the
     * shell never registered with this worker is absent.
     */
    async probePageInk(): Promise<Record<number, number>> {
        const r = await this.send({ type: 'PROBE_PAGE_INK' });
        if (!r.ok) throw new Error(r.error);
        return r.ink ?? {};
    }

    /**
     * Issue #506 test hook (DEV builds only): the RGBA of single pixels of
     * page `pageIndex`'s surface (page-local DEVICE px, `null` outside it),
     * read back worker-side. Lets a spec tell a decoded bitmap from the grey
     * placeholder the renderer paints for an image it has no bitmap for.
     */
    async probePagePixels(
        pageIndex: number,
        points: Array<{ x: number; y: number }>,
    ): Promise<Array<[number, number, number, number] | null>> {
        const r = await this.send({ type: 'PROBE_PAGE_PIXELS', page: pageIndex, points });
        if (!r.ok) throw new Error(r.error);
        return r.pixels ?? [];
    }

    /**
     * Issue #502 test hook (dev server / `VITE_NGE_DEV_HOOKS=1` builds
     * only; the worker refuses it otherwise): make page `pageIndex`'s
     * surface behave as if its 2D context were lost and/or restored. A 2D
     * canvas has no `WEBGL_lose_context` equivalent, so the worker blanks
     * the surface (what a restored context looks like) and dispatches
     * synthetic `contextlost` / `contextrestored` events on it - the same
     * listeners the real events reach. `phase` `'lost'` alone leaves the
     * page lost (the "restored never arrives" state the Dev HUD shows);
     * `'restored'` completes it; `'both'` (default) is a full cycle.
     * Resolves with the watcher mode in force (`'events'` / `'polling'`).
     */
    async forceContextLoss(
        pageIndex: number,
        phase: 'lost' | 'restored' | 'both' = 'both',
    ): Promise<string> {
        const r = await this.send({ type: 'FORCE_CONTEXT_LOSS', idx: pageIndex, phase });
        if (!r.ok) throw new Error(r.error);
        return typeof r.mode === 'string' ? r.mode : 'none';
    }

    async dispatch(cmd: Command, transfer: Transferable[] = []): Promise<Event> {
        return (await this.post(cmd, this.keeps(cmd) ? [] : transfer)).evt!;
    }

    /** Issue #98 - what is copied over to the worker, not handed over: this page
     *  keeps it until it is stored, or a crash in between would take it. A
     *  document only while the browser stores nothing (#1128). */
    private keeps(cmd: Command): boolean {
        if ('image' in cmd) return true;
        return cmd.type === 'OPEN_DOCUMENT' && this.checkpoint.failures > 0;
    }

    /**
     * Issue #895 - the document as one of Word's files (issue #1193), for one
     * that is still to be written. The reply is the engine's answer to THIS
     * save, so its bytes are the document as it was then, whatever is typed
     * meanwhile. It does not mark the document as saved: `written()` does,
     * called once the file is on the disk, and only if the document has not
     * changed since.
     */
    async saveForFile(format: WordFormat = 'docx'): Promise<FileSave> {
        const r = await this.post({ type: 'SAVE_DOCUMENT', format }, [], true);
        const save = r.id!;
        const generation = this.generations;
        return {
            evt: r.evt!,
            written: () => {
                /* A restarted engine came back from its log: nobody compared
                   that document with the file, so it stays unsaved. */
                if (this.generations !== generation) return;
                this.mark = foldWritten(this.mark, save);
                void this.send({ type: 'SAVE_WRITTEN', save });
            },
        };
    }

    /** Issue #895 - whether `evt` answered a `saveForFile`: whoever asked
     *  writes those bytes, so they are nobody's download. */
    isForFile(evt: Event): boolean {
        return this.fileReplies.has(evt);
    }

    /** Issue #445 - what the engine last said about the document's password. */
    get filePassword(): FilePasswordState {
        return this.passwordState;
    }

    private async post(
        cmd: Command,
        transfer: Transferable[],
        forFile = false,
    ): Promise<WorkerReply> {
        const write = isWrite(cmd);
        const meta = commandMeta(cmd.type);
        if (meta.moves_selection) {
            this.selectionMoveSentAt = performance.now();
        }
        /* Issue #650 - counted when POSTED (the worker runs commands in
           order), before the first await below. */
        const edits = meta.moves_selection || meta.mutates_doc ? 1 : 0;
        this.stateWritesSent += edits;
        this.pendingEdits += edits;
        if (meta.mutates_doc) this.documentWritesSent += 1;
        if (write) this.pendingWrites += 1;
        /* Issue #1386 - what waits is for the document that goes. */
        if (meta.new_document) void this.pagesStand(undefined);
        const settleOpen = meta.new_document ? this.trackOpen() : undefined;
        let r: WorkerReply;
        try {
            /* Issues #793 / #751 - a command that evaluates DATE / TIME
               fields is stamped with the time it is issued. */
            const clock = clockFor(cmd);
            const passwordId = this.passwords.sent(cmd);
            r = await this.send(
                {
                    cmd,
                    ...(clock === undefined ? {} : { clock }),
                    ...(forFile ? { forFile } : {}),
                    ...(passwordId === undefined ? {} : { passwordId }),
                },
                transfer,
                write,
            );
            if (settleOpen && r.ok && r.evt?.type !== 'ERROR') {
                this.documentHeld = true;
                this.documentName = undefined;
            }
        } finally {
            if (write) this.pendingWrites -= 1;
            this.pendingEdits -= edits;
            settleOpen?.();
        }
        if (!r.ok) throw new Error(r.error);
        /* Issue #742 - the worker's own answer to "did the engine's
           document revision move?", folded by the same rule as the log's
           marker. */
        this.mark = foldReply(
            this.mark,
            cmd,
            r.evt!,
            r.documentChanged,
            forFile ? r.id : undefined,
        );
        /* Issue #837 - one report, behind the reply's own. */
        if (r.leftOut && r.evt?.type === 'SELECTION_CHANGED') {
            this.reportPasteNotes([...(r.evt.pictures_not_pasted ?? []), ...r.leftOut]);
        }
        return r;
    }

    private trackOpen(): () => void {
        let settle: () => void = () => undefined;
        const opening = new Promise<void>((resolve) => {
            settle = resolve;
        });
        this.opening = opening;
        return () => {
            if (this.opening === opening) this.opening = undefined;
            settle();
        };
    }

    /**
     * Issue #906 — the newest command that replaces the document
     * (`CommandMeta.new_document`: an open, a load, a close, the start page)
     * while the engine has not answered it; it never rejects. Read again
     * after it settles: another one may have been dispatched meanwhile.
     */
    get openingDocument(): Promise<void> | undefined {
        return this.opening;
    }

    /**
     * Issue #906 — whether the engine holds a document of this session: a
     * command that replaces the document took effect (a refused open does
     * not count), or a recovery brought one back. The boot reads it before
     * it shows the start page: a document opened while the fonts were
     * loading stays. Commands run in the order they are dispatched, so an
     * answer read with no `openingDocument` left holds for a command
     * dispatched in the same task.
     */
    get holdsDocument(): boolean {
        return this.documentHeld;
    }

    /** Issue #486 — `performance.now()` when the last selection-moving
     *  command (`CommandMeta.moves_selection`) was dispatched: the caret
     *  reveal tells a user scroll made after it (even before its reply)
     *  from one made before. `undefined` until the first one. */
    get lastSelectionMoveSentAt(): number | undefined {
        return this.selectionMoveSentAt;
    }

    /**
     * Issue #650 — how many commands that may move the engine's selection
     * or change its document (`CommandMeta.moves_selection` /
     * `mutates_doc`, generated from `bridge::meta`) were POSTED so far, and
     * how many of them may change the document; plus the worker
     * generation. The worker runs commands in the order they are posted,
     * so two readings that agree prove that nothing posted in between can
     * have moved the selection (`selection`) or changed the document
     * (`document`): a command posted right after the second reading runs
     * against exactly the state a command posted before the first one saw.
     * A respawned worker (trap, retirement) counts as a change of both.
     */
    get sentWrites(): SentWrites {
        return {
            selection: this.stateWritesSent,
            document: this.documentWritesSent,
            generation: this.generations,
        };
    }

    /** Issue #57 — dispatched commands that may move the selection or
     *  change the document and have not replied yet. While non-zero, the
     *  main thread's view of the selection may be behind the engine's, so
     *  the synchronous clipboard cache must not be trusted. */
    get writesInFlight(): number {
        return this.pendingWrites;
    }

    /** Issue #1436 - those of them that are no scroll, zoom or font: they may
     *  move the selection or change the document. */
    get editsInFlight(): number {
        return this.pendingEdits;
    }

    /** Issue #260 — a counter that moves whenever a write command (any
     *  command whose `CommandMeta.read_only` is false — generated from
     *  `bridge::meta`, no hand list) has been answered, and whenever
     *  in-flight writes are abandoned. It moves BEFORE the reply event
     *  reaches subscribers, so a cache keyed on it can never serve a value
     *  captured before a write the main thread has already observed. */
    get writeEpoch(): number {
        return this.writeEpochCounter;
    }

    /** Issue #98 - the command a worker died in that could not say so: the first
     *  one waiting, unless it is a request of another kind that waits first. */
    private get firstWaiting(): 'first' | undefined {
        const first = [...this.pending.keys()].find((id) => !this.outOfTurn.has(id));
        return first !== undefined && this.inflightCommands.has(first) ? 'first' : undefined;
    }

    private abandonWrites(): void {
        this.writeIds.clear();
        this.inflightCommands.clear();
        this.writeEpochCounter += 1;
    }

    /**
     * D2.4: dispatch `LoadFont`, handing the font buffer to the worker as a
     * Transferable so the payload moves zero-copy instead of being cloned.
     */
    async loadFont(id: string, bytes: Uint8Array): Promise<Event> {
        return this.dispatch({ type: 'LOAD_FONT', id, bytes }, [bytes.buffer as ArrayBuffer]);
    }

    /**
     * D2.4: dispatch `OpenDocument`, transferring the document buffer zero-copy.
     * Issue #221 — `defaults` (page size / widow control fallbacks) rides
     * straight onto `OPEN_DOCUMENT.defaults`; omitted, the wire field is
     * left out entirely (`format_docx::read_docx`'s unchanged behaviour).
     */
    async openDocument(
        bytes: Uint8Array,
        format: DocFormat,
        name?: string,
        defaults?: DocumentDefaults,
    ): Promise<Event> {
        /* `defaults` on `Command::OpenDocument` is `#[tsify(optional)]`;
           under `exactOptionalPropertyTypes` the key must be OMITTED when
           unset, not set to `undefined`. */
        return this.dispatch(
            defaults === undefined
                ? { type: 'OPEN_DOCUMENT', bytes, format, name }
                : { type: 'OPEN_DOCUMENT', bytes, format, name, defaults },
            [bytes.buffer as ArrayBuffer],
        );
    }

    /**
     * Phase 6c — multi-canvas DOM architecture. Register a fresh
     * `OffscreenCanvas` for page `idx`. The TS shell mounts one
     * `<canvas>` per paginated page; this hands its surface to the
     * worker so the engine paints each page into its own DOM
     * element. The next paint fills the registered surface.
     */
    async registerPageCanvas(idx: number, canvas: OffscreenCanvas): Promise<void> {
        const r = await this.send({ type: 'REGISTER_PAGE_CANVAS', idx, canvas }, [
            canvas as unknown as Transferable,
        ]);
        if (!r.ok) throw new Error(r.error);
    }

    /** Issue #922 — page `idx`'s canvas left the document (its card is far
     *  from the view, or the page is gone): the worker drops its surface. */
    releasePageCanvas(idx: number): void {
        void this.send({ type: 'RELEASE_PAGE_CANVAS', idx });
    }

    /** Issue #1390 — bring the pages up to date, and paint `first` to `last`
     *  whether they changed or not. The engine leaves out a page whose canvas
     *  shows what it painted there last (#497), and the browser can lose that
     *  picture without a word: such a page stayed blank until it was edited. */
    repaintPages({ first, last }: { first: number; last: number }): Promise<Event> {
        void this.send({ type: 'FORGET_PAGES', first, last });
        return this.dispatch({
            type: 'REQUEST_PAINT',
            viewport: { x: 0, y: 0, w: 0, h: 0 },
            dirty: undefined,
        });
    }

    /**
     * Phase 8a — read-only snapshot of every `<w:comment>` + the
     * matching `<w:commentRangeStart>`/`<w:commentRangeEnd>` span. The
     * shell renders these in a sidebar; no canvas overlay (per the
     * Phase 8a MVP cut). Pure metadata read — no event-log mutation.
     */
    async commentsSnapshot(): Promise<CommentSnapshot[]> {
        const r = await this.send({ type: 'GET_COMMENTS' });
        if (!r.ok) throw new Error(r.error);
        return (r.comments ?? []) as CommentSnapshot[];
    }

    /**
     * Phase 8b — read-only snapshot of every tracked-change revision.
     * The shell ties the rows to canvas geometry via `document_geometry`
     * so a hover over deleted (strike-through) or inserted (underlined)
     * text surfaces the author + date.
     */
    async revisionsSnapshot(): Promise<RevisionSnapshot[]> {
        const r = await this.send({ type: 'GET_REVISIONS' });
        if (!r.ok) throw new Error(r.error);
        return (r.revisions ?? []) as RevisionSnapshot[];
    }

    /** Issue #806 - the pictures of `rtf`, a text copied in Word, for the files
     *  its `html` names. */
    async rtfPictures(rtf: string, html: string): Promise<PastedPicture[]> {
        const r = await this.send({ type: 'RTF_PICTURES', rtf, html });
        if (!r.ok) throw new Error(r.error);
        return r.pictures ?? [];
    }

    subscribe(fn: (e: Event) => void): () => void {
        this.subscribers.add(fn);
        return () => {
            this.subscribers.delete(fn);
        };
    }

    /**
     * Issue #506 - observe every answered `dispatch` as its (command, reply)
     * pair, whoever dispatched it (the shell, an `@nge/ui` control through
     * `@nge/core`, a dev hook). Observers run synchronously in the same
     * task as the reply, BEFORE it fans out to `subscribe()` listeners, so
     * state an observer derives from the pair (the object selection an
     * `INSERT_IMAGE` leaves behind) lands in the same flush as the caret
     * the reply moves - no frame shows one without the other. Returns the
     * unsubscribe.
     */
    onCommandReply(fn: (cmd: Command, evt: Event) => void): () => void {
        this.replyObservers.add(fn);
        return () => {
            this.replyObservers.delete(fn);
        };
    }

    /** Issue #1024 - tell `observer` about every command, whoever dispatched
     *  it. Returns the unsubscribe. */
    observeCommands(observer: CommandObserver): () => void {
        this.commandObservers.add(observer);
        return () => {
            this.commandObservers.delete(observer);
        };
    }

    /**
     * Test hook (ts/e2e/crash-recovery.spec.ts): simulate a worker crash by
     * terminating the worker and running the trap-recovery path.
     */
    forceTrap(): void {
        this.worker.terminate();
        this.onTrap('forced trap (test hook)', this.firstWaiting);
    }

    private send(payload: any, transfer: Transferable[] = [], write = false) {
        if (this.unstarted !== undefined) {
            return Promise.resolve<WorkerReply>({ ok: false, error: this.unstarted });
        }
        if (this.recovering) {
            /* The worker is dead and the respawn has not completed yet — a
               postMessage would hang forever. Settle immediately instead. */
            return Promise.resolve<WorkerReply>({
                ok: false,
                error: 'engine worker trapped; recovery in progress',
                trap: true,
            });
        }
        /* Issue #906 — the engine is about to be created (see `init`). */
        const held = payload.cmd === undefined ? undefined : this.heldCommands;
        if (held) {
            return new Promise<WorkerReply>((resolve) => {
                held.push(() => resolve(this.send(payload, transfer, write)));
            });
        }
        return new Promise<WorkerReply>(
            (resolve) => {
                const id = this.nextId++;
                this.pending.set(id, resolve);
                if (write) this.writeIds.add(id);
                if (OUT_OF_TURN.has(payload.type)) this.outOfTurn.add(id);
                if (payload.cmd !== undefined) {
                    this.inflightCommands.set(id, {
                        cmd: payload.cmd,
                        clock: payload.clock,
                        passwordId: payload.passwordId,
                        moved: transfer.length > 0,
                    });
                }
                this.worker.postMessage({ id, ...payload }, transfer);
                if (payload.cmd !== undefined) {
                    this.commandObservers.forEach((o) => o.posted(payload.cmd));
                }
            },
        );
    }

    private handle(msg: any): void {
        if (msg.up) this.engineUp = true;
        /* Issue #390 — the worker's unsolicited `Event::CheckpointState`
           (id-less, like the a11y delta): fold it into the client's own
           health view, then fan it out to subscribers like any event. */
        if (msg.evt?.type === 'CHECKPOINT_STATE' && msg.id === undefined) {
            this.onCheckpointState(msg.evt);
        }
        if (msg.evt?.type === 'DOCUMENT_PASSWORD') {
            this.passwordState = msg.evt.state;
            this.getReadyToSeal();
        }
        if (msg.evt?.type === 'SELECTION_CHANGED') this.selection = msg.evt;
        const sent = msg.id === undefined ? undefined : this.inflightCommands.get(msg.id);
        /* Issue #445 - a password that was refused is nobody's: a replay must not
           look for it. */
        if (sent?.passwordId !== undefined && msg.evt?.type === 'ERROR') {
            this.passwords.refused(sent.passwordId);
            sent.passwordId = undefined;
        }
        /* Issue #98 - before anyone can post, or start a recovery. */
        if (sent !== undefined && msg.row !== undefined) {
            this.tail.answered(sent, msg.row, sealedFor(this.passwordState), msg.recorded);
        }
        this.tail.heard(msg);
        /* Issue #260 — the epoch moves before subscribers see the reply. */
        if (this.writeIds.delete(msg.id)) this.writeEpochCounter += 1;
        const cb = this.pending.get(msg.id);
        if (cb) {
            this.pending.delete(msg.id);
            this.outOfTurn.delete(msg.id);
            cb(msg);
        }
        /* Issue #506 - (command, reply) observers first, then the fan-out. */
        if (msg.forFile && msg.evt) this.fileReplies.add(msg.evt);
        if (sent !== undefined) {
            this.inflightCommands.delete(msg.id);
            this.commandObservers.forEach((o) => o.answered(sent.cmd, msg.evt));
            if (msg.evt) this.replyObservers.forEach((o) => o(sent.cmd, msg.evt));
        }
        if (msg.evt) this.subscribers.forEach((s) => s(msg.evt));
        if (msg.trap) {
            this.onTrap(typeof msg.error === 'string' ? msg.error : 'engine worker trapped', sent);
        }
    }

    private onWorkerError(e: ErrorEvent): void {
        console.error('worker error', e);
        this.onTrap(e.message || 'worker error', this.firstWaiting);
    }

    /**
     * Trap handler. Rejects every in-flight request — the dead worker will
     * never answer — then hands off to the UI shell via `onCrash`. The UI
     * supplies a fresh canvas and calls `recover()`. The `recovering` guard
     * drops a duplicate report (the worker posts `{ trap: true }` and may
     * also fire `onerror`); `recover()` clears it. Issue #98 — `fatal`: the
     * command the engine died in, see `LogTail.died`.
     */
    private onTrap(stack: string, fatal: SentCommand | 'first' | undefined): void {
        if (this.recovering) return;
        this.engineUp = false;
        this.recovering = true;
        /* Issue #653 - one that raised an error lives on, and would write its
           rows and snapshots into the log of the worker that follows it. */
        this.worker.terminate();
        /* Issue #99 — count the streak by the backend the TRAPPED
           generation painted with; any non-Vello trap breaks it. */
        if (this.stableTimer !== undefined) {
            clearTimeout(this.stableTimer);
            this.stableTimer = undefined;
        }
        this.velloTrapStreak = this.activeRenderer === 'vello' ? this.velloTrapStreak + 1 : 0;
        /* Issue #240 — persist it: a reload mid-loop resumes the count.
           A non-Vello trap ends the streak, unless a downgrade is in force
           (then the record keeps decaying on its own clock). */
        if (this.activeRenderer === 'vello') {
            this.streakLive = false;
            this.persistStreak(false);
        } else if (this.downgrade === undefined) {
            this.streakLive = false;
            void clearRendererStreak().catch(() => undefined);
        }
        for (const resolve of this.pending.values()) {
            resolve({ ok: false, error: 'engine worker trapped; recovering', trap: true });
        }
        this.tail.died(this.inflightCommands.values(), fatal);
        this.pending.clear();
        this.abandonWrites();
        /* The worker dies before it can emit `Event::Trap` itself, so
           synthesize the bridge-shaped event (crates/bridge/src/event.rs) —
           subscribers (TrapOverlay, telemetry ENGINE_TRAP) see the crash. */
        const trapEvt: Event = { type: 'TRAP', stack };
        this.subscribers.forEach((s) => s(trapEvt));
        this.markRecoveryPending();
        this.onCrash('trap');
    }
}
