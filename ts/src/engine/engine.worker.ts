/// <reference lib="webworker" />

import init, { Engine, RtfPictureReader, detect_backend } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import type {
    A11yPatch,
    BandDrawing,
    Command,
    Event,
    FilePasswordState,
    RendererDowngrade,
} from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { commandMeta } from '@nge/core/command-meta';
import type { OnDemandFont } from '@nge/core';
import { CanvasRepaint } from './canvas-repaint';
import {
    PictureLoader,
    type MediaEntry,
    type PictureFile,
    type PictureLoaderIo,
    type WantedPicture,
} from './media-decode';
import {
    continueLog,
    startLog,
    setActiveLogDb,
    appendCommand,
    archiveLog,
    persistSnapshot,
    storePart,
    sealStored,
    writeCleanMarker,
    writeDocumentName,
    writeFirstWords,
    loadCleanMarker,
    writeJournalGap,
    clearJournalGap,
} from './event-log';
import { foldReply, foldWritten, type CleanMark } from './clean-state';
import { refuseIllFormedText } from './text-guard';
import {
    buildCheckpointState,
    createJournalRetry,
    createSnapshotRetry,
    realTimers,
} from './checkpoint-retry';
import { setRowKey, type RowKey } from './sealed-rows';
import { newSnapshotState, snapshotDue, takeSnapshotFlow } from './snapshot-flow';
import { FirstWords } from './first-words';
import { countJournalGap, pickRecoveryBase } from './recovery-plan';
import { engineDied } from './engine-death';
import { isJournalled, journalEntry, readAt, recordedAt, replayOf } from './journal-safe';
import {
    passwordIdNow,
    recoveredPasswordId,
    sealedFor,
    withPasswords,
} from './file-passwords';
import { createRowLedger } from './log-tail';
import { clockAfter, journalRows, renderClock, type RenderClock } from './render-clock';
import { CanvasContextWatcher, forcedEvents, type ForcedPhase } from './canvas-context';
import {
    forgetCopies,
    forgetCopy,
    forgetOldCopies,
    keepCopy,
    keptPictures,
    writtenCopy,
} from './copy-store';
import { namesPictures, type NamedPicture } from './large-copy';
import { pasteNamedPictures, picturesOf, type LargePasteIo } from './large-paste';
import { readPictures } from './rtf-pictures';
import { latestMark, openedOnce } from './session-log';
import { ANSWER_MS, SESSION_MS, within } from './time-limit';
import type {
    LoggedCommand,
    LogStart,
    RecoveryCandidate,
    RowKeeping,
    SnapshotPackage,
} from './event-log';
/* Fonts are imported as Vite `?url` assets, NOT fetched from absolute
   `/fonts/...` paths. Absolute paths break under a deploy subpath (e.g.
   GitHub Pages /next-gen-editor/); `?url` imports are hashed + base-aware. */
import LATIN_URL from '../../fonts/LiberationSans-Regular.ttf?url';
import ARABIC_URL from '../../fonts/NotoNaskhArabic-Regular.ttf?url';
import DUAL_URL from '../../fonts/Amiri-Regular.ttf?url';
/* Issue #355 — the `theme-fonts` golden opens a committed fixture generated
   by `tools/roundtrip --gen-seed` (our own builder, no foreign bytes). */
import THEME_DOCX_URL from '../../../crates/format-docx/tests/fixtures/theme_loaded_faces.docx?url';
/* Issue #329 — the `font-substitution` golden opens a committed fixture
   (`tools/roundtrip --gen-seed`) naming Calibri + Simplified Arabic. */
import SUBSTITUTION_DOCX_URL from '../../../crates/format-docx/tests/fixtures/substitution_fonts.docx?url';
/* Issue #335 — the `soft-hyphen` golden (soft + non-breaking hyphens). */
import SOFT_HYPHEN_DOCX_URL from '../../../crates/format-docx/tests/fixtures/soft_hyphen.docx?url';
/* Issue #357 — the `run-content` golden (sym, cr, ptab, bdo / dir). */
import RUN_CONTENT_DOCX_URL from '../../../crates/format-docx/tests/fixtures/run_content.docx?url';
/* Issue #326 — the `hyphenation` / `hyphenation-off` goldens. */
import HYPHENATION_ON_DOCX_URL from '../../../crates/format-docx/tests/fixtures/hyphenation_on.docx?url';
import HYPHENATION_OFF_DOCX_URL from '../../../crates/format-docx/tests/fixtures/hyphenation_off.docx?url';
/* Issue #328 — the `page-borders` / `line-numbers` goldens. */
import PAGE_BORDERS_DOCX_URL from '../../../crates/format-docx/tests/fixtures/page_borders.docx?url';
import LINE_NUMBERS_DOCX_URL from '../../../crates/format-docx/tests/fixtures/line_numbers.docx?url';
import DROP_CAP_DOCX_URL from '../../../crates/format-docx/tests/fixtures/drop_cap.docx?url';
/* Issue #455 — the `cell-paragraph-decor` golden. */
import CELL_DECOR_DOCX_URL from '../../../crates/format-docx/tests/fixtures/cell_paragraph_decor.docx?url';
/* Issue #988 — the `table-lines` golden. */
import TABLE_LINES_DOCX_URL from '../../../crates/format-docx/tests/fixtures/table_lines.docx?url';
/* Issue #1060 — the `shading` golden. */
import SHADING_DOCX_URL from '../../../crates/format-docx/tests/fixtures/shading.docx?url';
import CELL_TEXT_DOCX_URL from '../../../crates/format-docx/tests/fixtures/cell_text.docx?url';
import ROW_EXCEPTIONS_DOCX_URL from '../../../crates/format-docx/tests/fixtures/row_exceptions.docx?url';
/* Issue #487 — the `border-styles` golden. */
import BORDER_STYLES_DOCX_URL from '../../../crates/format-docx/tests/fixtures/border_styles.docx?url';
/* Issue #191 — the `picture-framing` golden. */
import FRAMED_PICTURES_DOCX_URL from '../../../crates/format-docx/tests/fixtures/framed_pictures.docx?url';
/* Issue #859 — the `charts` golden. */
import CHARTS_DOCX_URL from '../../../crates/format-docx/tests/fixtures/charts.docx?url';
import REPORT_CHARTS_DOCX_URL from '../../../crates/format-docx/tests/fixtures/report_charts.docx?url';
/* Issues #858 / #856 — the `formulas` and `shapes` goldens: a document part
 * committed as text, packed here. */
import FORMULAS_DOCUMENT_URL from '../../../crates/format-docx/tests/fixtures/formulas_document.xml?url';
import SHAPES_DOCUMENT_URL from '../../../crates/format-docx/tests/fixtures/shapes_document.xml?url';
import { loadCaseStyles } from '../harness/case-styles';
import { docxOfDocumentXml, PICTURE_LOOK } from '../harness/stored-zip';
/* Issue #860 — the `page-marks` golden. */
import PAGE_MARKS_DOCX_URL from '../../../crates/format-docx/tests/fixtures/page_marks.docx?url';

declare const self: DedicatedWorkerGlobalScope;

/* Phase 1 PoC harness envelope — used only by the visual-diff harness
   (ts/src/harness/visual-diff.ts) for the `?test=` golden cases. The
   interactive editor drives the engine through the EngineClient path below. */
type InitMsg = {
    type: 'INIT';
    canvas: OffscreenCanvas;
    testCase: string;
    /* PR #19 cherry-pick: explicit renderer override for the dual-tier
       golden suite. `'vello'` opts the harness into Vello (and the
       `golden/vello/` corpus); absent or `'canvas2d'` keeps the
       Canvas2D default that the root `golden/` corpus is calibrated
       against. Never auto-detected here — auto-detection produced
       non-deterministic CI failures in PR #19. */
    renderer?: 'canvas2d' | 'vello';
};
type CommandMsg = { type: 'COMMAND'; id: number; cmd: Command };

/* Phase 2 §6/§7 — EngineClient envelope. Every request carries a numeric
   `id`; INIT carries a `documentId` (vs. the harness `testCase`), and a bare
   command request has no `type` field at all. */
type ClientInitMsg = {
    id: number;
    type: 'INIT';
    canvas: OffscreenCanvas;
    documentId: string;
    /** Issue #426 - the event-log database this tab owns (`tab-session.ts`). */
    logDb?: string;
    /** Issue #446 - what the tab encrypts its rows with (`sealed-rows.ts`). */
    rowKey?: RowKey;
    /** Issue #1128 - the log is opened for this session. */
    log: LogStart;
    /** Issue #99 — DEV-only backend mock (see `probeBackend`). */
    mockBackend?: 'vello';
    /** Issue #233 — somebody chose the GPU renderer: probe for it. Absent
     *  (every ordinary boot, and after a crash loop on it) = Canvas2D. */
    probeGpu?: true;
};
type ClientRecoverMsg = {
    id: number;
    type: 'RECOVER';
    canvas: OffscreenCanvas;
    /** Issue #426 - the event-log database this tab owns. */
    logDb?: string;
    /** Issue #446 - see `ClientInitMsg.rowKey`. */
    rowKey?: RowKey;
    documentId: string;
    /** Issue #1128 - the log is still to be opened. Absent: it is the one this
     *  recovery reads, and goes on. */
    log?: LogStart;
    /** The session of the log this recovery reads. */
    session?: string;
    /** Issue #241 — bases to try, newest snapshot first, ending with the
     *  snapshot-less log base (see `event-log.ts` `loadRecoveryLog`). */
    candidates: RecoveryCandidate[];
    /** Issue #1150 — see `RecoveryLog.parts`. */
    parts?: Map<string, Uint8Array>;
    /** Every retained logged command, ascending by seq. */
    commands: LoggedCommand[];
    lastSeq: number;
    /** Issue #241 — the log still reaches back to the first command. */
    logComplete: boolean;
    /** Issue #390 — seqs whose command row failed to write (see
     *  `RecoveryLog.journalGapSeqs`). */
    journalGapSeqs?: number[];
    /** Issue #446 - the passwords this page has sent, by the ids the rows
     *  name (`file-passwords.ts`). */
    passwords?: ReadonlyMap<string, string>;
    /** Issue #1427 - see `TailRows.recoveredFrom` (`recovery-plan.ts`). */
    recoveredFrom?: number;
    /** Issue #98 — rows of `commands` that only the page had. */
    unstored?: number[];
    /** Issue #98 — changes in there were never answered: the document is
     *  unsaved, whatever the log's marker says. */
    unsaved?: true;
    /** Issue #99 — DEV-only backend mock (see `probeBackend`). */
    mockBackend?: 'vello';
    /** Issue #233 — see `ClientInitMsg.probeGpu`; never set after a crash
     *  loop on the GPU renderer (#99). */
    probeGpu?: true;
    /** Issue #99 — the downgrade record, echoed by the engine on
     *  `Event::Recovered.renderer_downgrade`. */
    rendererDowngrade?: RendererDowngrade;
};
type ClientCommandMsg = {
    id: number;
    cmd: Command;
    /** Issues #793 / #751 - the time the command was issued, for one that
     *  evaluates DATE / TIME fields (`render-clock.ts`). */
    clock?: RenderClock;
    /** Issue #895 - a save whose bytes are still to be written into a file:
     *  the document counts as saved once `SAVE_WRITTEN` names it. */
    forFile?: true;
    /** Issue #446 - the id of the password the command brings. */
    passwordId?: string;
};
/* Issue #895 - the file of save `save` (its request id) is on the disk. */
type SaveWrittenMsg = { id: number; type: 'SAVE_WRITTEN'; save: number };
/* Issue #1258 - what the page calls the document from here on. */
type DocumentNamedMsg = { id: number; type: 'DOCUMENT_NAMED'; name: string | undefined };
/* Issue #1022 - copy this session into the archive ring: another document is
   about to take its place, and all that was saved of it is a download. */
type SetAsideMsg = { id: number; type: 'SET_ASIDE' };
/* Issue #837 - the copy `copy` is on the clipboard: keep the pictures its HTML
   only names. The reply says that they are written, or that they cannot be. */
type KeepPicturesMsg = {
    id: number;
    type: 'KEEP_PICTURES';
    copy: string;
    at: number;
    pictures: NamedPicture[];
};
/* Issue #806 - read the pictures out of the RTF of a paste, for the files its
   HTML names. */
type RtfPicturesMsg = { id: number; type: 'RTF_PICTURES'; rtf: string; html: string };
/* Phase 8a — side-channel snapshot request. The reply carries the array
   the engine's `comments_snapshot()` wasm method returns; the TS shell
   feeds it into the comments sidebar signal. */
type GetCommentsMsg = { id: number; type: 'GET_COMMENTS' };
/* Phase 8b — same shape for `revisions_snapshot()`. */
type GetRevisionsMsg = { id: number; type: 'GET_REVISIONS' };
/* Phase 6c — multi-canvas: hand the worker an OffscreenCanvas for page
   `idx`. The worker dispatches into `engine.set_page_canvas`, which
   registers the surface so subsequent paints fill that page's
   <canvas> in the DOM. */
type RegisterPageCanvasMsg = { id: number; type: 'REGISTER_PAGE_CANVAS'; idx: number; canvas: OffscreenCanvas };
/* Issue #922 — and its counterpart, when the canvas leaves the document. */
type ReleasePageCanvasMsg = { id: number; type: 'RELEASE_PAGE_CANVAS'; idx: number };
/* Issue #1390 — the browser may have lost what the canvases of the pages `first`
   to `last` show, and does not say so: the next paint is not to leave them out. */
type ForgetPagesMsg = { id: number; type: 'FORGET_PAGES'; first: number; last: number };
/* Issue #85 — fault injection (test hook). After `after_commands` more
   LOGGED commands have been applied and acknowledged, the worker flushes
   its in-flight event-log writes and traps the wasm instance on purpose
   (`Engine.debug_force_trap`), exercising the REAL path — `RuntimeError`
   → `{ trap: true }` → `self.close()` → respawn → `RECOVER` — instead of
   `EngineClient.forceTrap()`'s worker.terminate() shortcut.
   Issue #98 — `inside`: the last of those commands is the one that kills the
   engine, and nothing is flushed first (`dieInCommand`). */
type ArmTrapMsg = { id: number; type: 'ARM_TRAP'; after_commands: number; inside?: true };
/* Issue #96 — DEV-only test hook: per-page opaque-ink counts read back
   from the surfaces this worker holds (see the handler). */
type ProbePageInkMsg = { id: number; type: 'PROBE_PAGE_INK' };
/* Issue #506 — DEV-only test hook: the RGBA of single pixels of one page
   surface (page-local DEVICE px), so a spec can tell a decoded bitmap from
   the grey placeholder the renderer draws on a decode miss. */
type ProbePagePixelsMsg = {
    id: number;
    type: 'PROBE_PAGE_PIXELS';
    page: number;
    points: Array<{ x: number; y: number }>;
};
/* Issue #1179 - answered once the pages show the pictures of every command
   sent before. */
type PicturesPaintedMsg = { id: number; type: 'PICTURES_PAINTED' };
/* Issue #1458 - the browser shows nothing of what was painted. */
type ReshowPagesMsg = { id: number; type: 'RESHOW_PAGES' };
/* Issue #502 - DEV / dev-hooks-build test hook: dispatch synthetic
   `contextlost` / `contextrestored` events on page `idx`'s surface (a 2D
   canvas has no `WEBGL_lose_context` equivalent), blanking it on the loss
   the way a restored context comes back. Refused in a release build. */
type ForceContextLossMsg = { id: number; type: 'FORCE_CONTEXT_LOSS'; idx: number; phase: ForcedPhase };
/* Issue #270 — planned retirement (the Dev HUD's in-place "retry Vello"):
   finish everything already queued, snapshot the log head, flush the
   event log, reply, close. The client then respawns a generation that
   recovers from the log — the document survives, unlike a reload. */
type RetireMsg = {
    id: number;
    type: 'RETIRE';
    /** Issue #1128 - stay, when the log did not take every edit: they are
     *  nowhere else. */
    keepUnlogged: boolean;
};

type Msg =
    | InitMsg
    | CommandMsg
    | ClientInitMsg
    | ClientRecoverMsg
    | ClientCommandMsg
    | GetCommentsMsg
    | GetRevisionsMsg
    | RegisterPageCanvasMsg
    | ReleasePageCanvasMsg
    | ForgetPagesMsg
    | ArmTrapMsg
    | ProbePageInkMsg
    | ProbePagePixelsMsg
    | PicturesPaintedMsg
    | ReshowPagesMsg
    | ForceContextLossMsg
    | SaveWrittenMsg
    | DocumentNamedMsg
    | SetAsideMsg
    | KeepPicturesMsg
    | RtfPicturesMsg
    | RetireMsg;

/* The ids of `fonts.json`: a case's bold text asks for its family's files by
   them (issue #474). */
const LATIN_ID = 'liberation';
const ARABIC_ID = 'noto-naskh';
/* Amiri is a book-quality Naskh face that ALSO ships Latin glyphs, so the
   interactive editor renders mixed Arabic/English from a single face.
   `a4-justified-mixed` instead exercises the engine's §13.A FontStack with
   two single-script faces; the other test cases stay single-script. */
const DUAL_ID = 'amiri';

const A4_TEXT =
    'هذا نص تجريبي مكتوب باللغة العربية لاختبار خوارزمية تخطيط الصفحة. ' +
    'This paragraph mixes Arabic and English text to validate BiDi run resolution, ' +
    'greedy line breaking via icu_segmenter, and basic Kashida elongation. ' +
    'الكلمات العربية يجب أن تظهر بالشكل الصحيح مع الربط بين الحروف. ' +
    'The justify alignment should stretch each non-final line to reach both margins.';

let engine: Engine | null = null;
/* Issue #793 - the clock in force on the engine: what DATE / TIME are painted
   and laid out with. A save or an export puts it back (`clockAfter`). */
let clockInForce: RenderClock | undefined;

/* Phase 2 §6 — event-log sequencing for the EngineClient command path. */
let logSequence = 0;
/* Issue #388 - whether the document equals what the user last saved (or
   opened / seeded); mirrored into the event log's `clean` marker so a
   later boot can offer an unsaved session back. */
let cleanMark: CleanMark = { clean: true };
const SNAPSHOT_EVERY = 200;
/* Issue #85 — idle snapshot cadence: this long after the last logged
   command, with commands outstanding since the last snapshot, a snapshot
   task is queued behind whatever is in flight. Together with
   SNAPSHOT_EVERY this bounds the replay tail to ≤ 200 commands during a
   typing burst and to ~0 once the user pauses. */
const SNAPSHOT_IDLE_MS = 1500;
/* Issue #333 - a failed snapshot WRITE (quota, aborted transaction) is
   retried on its own clock, independent of new commands: an idle user
   whose last checkpoint failed would otherwise keep a growing replay tail
   until they typed again. Bounded exponential backoff; the attempt after
   the last delay failing raises the "not being checkpointed" notice. A
   success resets everything. */
/* Issue #438 - the retry machines live in `checkpoint-retry.ts` (the
   2/4/8 s schedule in `retry-schedule.ts`) with an injectable clock and
   writer, unit-tested; the worker wires them to the real timers, the
   IndexedDB writers and `postMessage`. The journal (`appendCommand`)
   backlog is re-written by `journal.drain()`; a run of failures is counted
   in ROUNDS (a burst of keystrokes failing together is one round); after
   the last delay the journal is `exhausted`: the shell is told commands
   are not being journaled and a recovery would miss them
   (`Event::CheckpointState`). */
const snapshotRetry = createSnapshotRetry({
    timers: realTimers,
    /* Like the idle timer: read the head INSIDE the queued task. */
    retrySnapshot: () => void enqueue(() => takeSnapshot(logSequence)),
    onHealth: (failures) => postCheckpointState(failures),
    onError: (m) => {
        lastCheckpointError = m;
    },
});
const journal = createJournalRetry<LoggedCommand>({
    timers: realTimers,
    open: () => logAnswers(),
    write: (_seq, row) => storeRow(row),
    recordGap: inLog(writeJournalGap),
    clearGap: inLog(clearJournalGap),
    onHealth: (failures) => postCheckpointState(failures),
    onError: (m) => {
        lastCheckpointError = m;
    },
});
/* Issue #1128 - nothing goes into the log before it is this session's: it may
   still hold another one, whose rows count from 1 as well. */
let logIsOurs: () => Promise<void> = () => Promise.resolve();
let logIsOpen = false;

/** `logIsOurs`, for what does not wait for ever. */
const logAnswers = (): Promise<void> =>
    logIsOpen ? Promise.resolve() : within(ANSWER_MS, 'the event log', logIsOurs());

function inLog<A extends unknown[]>(
    write: (...args: A) => Promise<void>,
): (...args: A) => Promise<void> {
    return (...args) => logIsOurs().then(() => write(...args));
}

/** Opens the log. When that fails the journal tries again in its own time, and
 *  tells the shell; so does whatever is written meanwhile. */
async function openLog(documentId: string, start: LogStart): Promise<boolean> {
    logIsOpen = false;
    logIsOurs = openedOnce(async () => {
        await startLog(documentId, start);
        logIsOpen = true;
        writeMarks();
    });
    try {
        await logAnswers();
        return true;
    } catch (e: unknown) {
        console.warn('[worker] the event log could not be opened', e);
        journal.noteOpenFailed(e);
        return false;
    }
}
/* Issue #390 - the latest failure's message, carried on the event. */
let lastCheckpointError: string | undefined;
let idleSnapshotTimer: ReturnType<typeof setTimeout> | undefined;
/* Issue #98 — what the storage has, for the page, which keeps a copy of every
   row until then: a crash takes the rows with it that are still on their way
   (D2.8), or are being encrypted (issue #446). */
const ledger = createRowLedger();
/** The request being carried out, until it is answered: the one the engine
 *  dies in. */
let answering: number | undefined;
/* Issue #85 — every in-flight event-log write, chained so that a planned end
   (and the fault-injection hook) can flush. */
let pendingLogWrites: Promise<unknown> = Promise.resolve();
/* Issue #85 — fault-injection countdown; `null` = disarmed. */
let trapAfterCommands: number | null = null;
/* Issue #98 — the trap comes inside the last of those commands. */
let trapInside = false;
/* Issue #85 / #212 / #268 / #314 - the snapshot bookkeeping
   (`lastSnapshotAt`, the committed / in-flight package, the pin flag) is
   one `SnapshotState` driven by `takeSnapshotFlow` (`snapshot-flow.ts`,
   unit-tested). `committedPackageHash` is passed as `known_package_hash`
   so the engine ships the package bytes only when they changed - set only
   once a snapshot transaction holding it COMMITTED. */
const snap = newSnapshotState();
/* Issue #445 - what the page was last told about the document's password, and
   the id it keeps the password under (issue #446). */
let toldPassword: FilePasswordState | undefined;
let passwordId: string | undefined;

/** Issue #446 - how a row about the document as it is now is written. */
const sealing = (): Pick<RowKeeping, 'sealed'> => sealedFor(toldPassword);

/* Issue #268 — commands that replace the whole document: the snapshot
   after one is the new document's pinned base. Issue #342 — derived from
   `bridge::meta` (`CommandMeta.new_document`: OPEN_DOCUMENT, LOAD_DOCX,
   RENDER_PAGE, CLOSE_DOCUMENT), not a hand-kept list. */
const startsNewDocument = (cmd: Command): boolean => commandMeta(cmd.type).new_document;

/* Issue #837 - the copies on their way to the store, one behind the other. */
let copyWrites: Promise<unknown> = Promise.resolve();
/** Issue #446 - the last one, while the document it was made from is open. */
let ownCopy: string | undefined;
const SWEEP_COPIES_MS = 60 * 60 * 1000;

/** Issue #837 - no copy outlives its day by much, also in a tab nobody reloads. */
function sweepCopies(): void {
    void forgetOldCopies(Date.now()).catch(() => undefined);
    setTimeout(sweepCopies, SWEEP_COPIES_MS);
}

/* Issue #96 — every OffscreenCanvas this worker generation was handed, by
   page index (0 = the INIT / RECOVER surface). Only the DEV paint probe
   reads it; the engine owns the contexts. A fresh worker starts empty, so
   a page the shell failed to re-register after a trap is visibly absent. */
const pageSurfaces = new Map<number, OffscreenCanvas>();

/* Issue #502 - a 2D context that is lost and restored comes back blank, and
   the engine's per-canvas display-list memo (#497) would skip repainting a
   page whose list did not change. The watcher hears `contextlost` /
   `contextrestored` on every surface this generation holds (polling
   `isContextLost()` where the events are missing - see `canvas-context.ts`);
   a restore makes the engine forget THAT canvas's memo and repaints it, and
   every change broadcasts `Event::CanvasContext` (Dev HUD row, telemetry). */
const canvasContext = new CanvasContextWatcher({
    onHealth: (h) => {
        const evt = {
            type: 'CANVAS_CONTEXT',
            lost_pages: h.lostPages,
            losses: h.losses,
            restores: h.restores,
        } satisfies Event;
        self.postMessage({ evt });
    },
    onRestored: (idx) => {
        void enqueue(async () => {
            /* `false` = no engine canvas at `idx` (a Vello boot surface owns
               no 2D context): nothing to repaint. */
            if (engine?.forget_canvas_memo(idx)) canvasRepaint.ask();
        });
    },
});

/** Hand `surface` (page `idx`) to the context watcher. */
function watchSurface(idx: number, surface: OffscreenCanvas): void {
    const mode = canvasContext.watch(idx, surface);
    if (mode === 'polling') {
        console.warn(
            `[worker] OffscreenCanvas context events unavailable for page ${idx}; polling isContextLost()`,
        );
    }
}

/* The synthetic-loss hook is a capability: a dev server, or a build made
   with VITE_NGE_DEV_HOOKS=1 (see `ts/src/dev-hooks.ts`). */
const devHooks = import.meta.env.DEV || import.meta.env.VITE_NGE_DEV_HOOKS === '1';

/**
 * Issue #99 — pick the backend for a fresh surface. `mock === 'vello'` is
 * a DEV-only test hook (`?mockBackend=vello`, forwarded by EngineClient):
 * the generation REPORTS Vello — to the client, on the INIT reply and on
 * `Event::Recovered.renderer` — while actually painting with Canvas2D, so
 * the crash-loop fallback can be exercised on GPU-less CI. A production
 * build ignores it.
 */
async function probeBackend(
    mock: 'vello' | undefined,
): Promise<{ renderer: string; mocked: boolean }> {
    if (import.meta.env.DEV && mock === 'vello') {
        return { renderer: 'vello', mocked: true };
    }
    return { renderer: await detect_backend(), mocked: false };
}

async function constructEngine(
    canvas: OffscreenCanvas,
    probe: { renderer: string; mocked: boolean },
): Promise<Engine> {
    return probe.renderer === 'vello' && !probe.mocked
        ? await Engine.with_vello(canvas)
        : new Engine(canvas);
}

function countOpaqueInk(surface: OffscreenCanvas): number {
    /* Same context type the engine took → the SAME context back; a
       surface Vello claimed for WebGPU answers `null`. */
    const ctx = surface.getContext('2d') as OffscreenCanvasRenderingContext2D | null;
    if (!ctx || surface.width === 0 || surface.height === 0) return -1;
    const d = ctx.getImageData(0, 0, surface.width, surface.height).data;
    let ink = 0;
    for (let p = 0; p < d.length; p += 4) {
        const opaque = (d[p + 3] ?? 0) > 200;
        const white = (d[p] ?? 255) >= 250 && (d[p + 1] ?? 255) >= 250 && (d[p + 2] ?? 255) >= 250;
        if (opaque && !white) ink++;
    }
    return ink;
}

/** Issue #506 — RGBA at each page-local point (`null` outside the surface or
 *  for a surface without a 2d context). */
function readPixels(
    surface: OffscreenCanvas,
    points: ReadonlyArray<{ x: number; y: number }>,
): Array<[number, number, number, number] | null> {
    const ctx = surface.getContext('2d') as OffscreenCanvasRenderingContext2D | null;
    return points.map(({ x, y }) => {
        const px = Math.floor(x);
        const py = Math.floor(y);
        if (!ctx || px < 0 || py < 0 || px >= surface.width || py >= surface.height) return null;
        const d = ctx.getImageData(px, py, 1, 1).data;
        return [d[0] ?? 0, d[1] ?? 0, d[2] ?? 0, d[3] ?? 0];
    });
}

/* Issue #194 — the engine `page_text_seq` the last accessibility delta was
   broadcast for: it moves with the document and, issue #47, with the review
   view, which shows another text of it. A fresh engine (INIT, crash recovery
   — a new worker every time) starts at 0, matching this. */
let broadcastPageSeq = 0;

/* Issue #231 — the engine `paint_geometry_seq` the last synthetic
   `Painted` side-channel was broadcast for. Tracked separately from
   `broadcastPageSeq` because a zoom / device-scale / expand-layout
   repaint moves this WITHOUT moving that one (the text didn't
   change). A fresh engine (INIT, crash recovery) starts at 0, matching
   this. */
let broadcastGeometrySeq = 0;

/* Issue #387 — whether the last `CommentHighlights` broadcast carried any
   comment, so the one empty broadcast that clears the overlay goes out
   exactly once after the last comment is deleted. A fresh worker (INIT,
   crash recovery) starts with nothing on screen. */
let broadcastHadHighlights = false;

/* Issue #47 — the same for the bars beside changed lines. */
let broadcastHadChangeBars = false;

/* Highest `version` seen on a real `Painted` event — synthetic paint-dims
   broadcasts reuse it so `paintVersion` consumers never see a reset to 0. */
let lastPaintVersion = 0;

function notePaintVersion(evt: Event): void {
    if (evt.type === 'PAINTED' && evt.version > lastPaintVersion) {
        lastPaintVersion = evt.version;
    }
}

/**
 * Serial command queue.
 *
 * `engine.dispatch` is a `&mut self` async method. wasm-bindgen forbids
 * aliasing a `&mut` borrow — if two `dispatch` futures overlap (which a
 * plain `async onmessage` allows, since it yields at every `await`),
 * wasm-bindgen panics with "recursive use of an object" and the command
 * is lost. Fast typing reproduced this as dropped characters.
 *
 * Every INIT and COMMAND is chained onto `queue` so exactly one engine
 * call is ever in flight.
 */
let queue: Promise<unknown> = Promise.resolve();
function enqueue<T>(task: () => Promise<T>): Promise<T> {
    const run = queue.then(task, task);
    queue = run.then(
        () => undefined,
        () => undefined,
    );
    return run;
}

/* Issue #51 — one repaint per REGISTER_PAGE_CANVAS burst, not one per page. */
const canvasRepaint = new CanvasRepaint(enqueue, async () => {
    try {
        await repaintAllPages();
        /* Issue #1389 - the engine names the bars of the pages that have a
           canvas: a page that got one now has its bars from here on. */
        broadcastChangeBars();
        pictures.look();
    } catch (e: unknown) {
        console.error('[worker] page-canvas repaint failed', e);
    }
});

/** Bring every registered page canvas up to date and broadcast the
 *  resulting `Painted`. Runs INSIDE a queue task (the callers hold it). */
async function repaintAllPages(): Promise<void> {
    const evt = await dispatch({
        type: 'REQUEST_PAINT',
        viewport: { x: 0, y: 0, w: 0, h: 0 },
        dirty: undefined,
    });
    /* Issue #906 — a document opened before the shell sent its layout
       config: nothing can paint yet, and the config's own paint shows it. */
    if (evt.type === 'ERROR' && evt.kind === 'NotReady') return;
    notePaintVersion(evt);
    self.postMessage({ evt });
}

async function fetchBytes(url: string): Promise<Uint8Array> {
    const r = await fetch(url);
    if (!r.ok) throw new Error(`fetch ${url}: HTTP ${r.status}`);
    return new Uint8Array(await r.arrayBuffer());
}

/** The `.docx` around a document part that is committed as text. */
async function docxOfFixture(url: string): Promise<Uint8Array> {
    return docxOfDocumentXml(new TextDecoder().decode(await fetchBytes(url)), PICTURE_LOOK);
}

async function dispatch(cmd: Command): Promise<Event> {
    if (!engine) throw new Error('engine not initialized');
    const evt = (await engine.dispatch(cmd)) as Event;
    if (cmd.type === 'SET_RENDER_DATE' && evt.type !== 'ERROR') clockInForce = cmd;
    return evt;
}

async function handleInit(msg: InitMsg): Promise<void> {
    await init({
        module_or_path: new URL(
            '../../../crates/engine-wasm/pkg/engine_wasm_bg.wasm',
            import.meta.url,
        ),
    });
    /* PR #19 cherry-pick: harness path stays Canvas2D-locked by default
       so the root `golden/` corpus is reproducible across machines.
       Opt-in to Vello via the `renderer` field on the INIT envelope
       (visual-diff.ts sets it from `?renderer=vello`); falls back to
       Canvas2D when Vello requested but no WebGPU adapter — that way
       the harness fails closed (mismatch shows up clearly in
       `golden/vello/`) instead of silently emitting Canvas2D pixels
       against Vello goldens. */
    const wantVello = msg.renderer === 'vello';
    if (wantVello && (await detect_backend()) === 'vello') {
        engine = await Engine.with_vello(msg.canvas);
        self.postMessage({ type: 'BOOT_OK', renderer: 'vello' });
    } else {
        engine = new Engine(msg.canvas);
        self.postMessage({ type: 'BOOT_OK', renderer: 'canvas2d' });
    }

    const pong = await dispatch({ type: 'PING' } as Command);
    self.postMessage({ type: 'PING_RESULT', event: pong });

    /* Default (no ?test= param) is the interactive A4 editor. */
    const testCase = msg.testCase || 'interactive';

    /* Per-case font loading. Interactive uses the dual-script Amiri so mixed
       Arabic/English renders. `a4-justified-mixed` loads both single-script
       faces so the engine's FontStack falls back per script (§13.A); the
       remaining test cases are single-script. */
    if (testCase === 'interactive') {
        const e = await dispatch({
            type: 'LOAD_FONT',
            id: DUAL_ID,
            bytes: await fetchBytes(DUAL_URL),
        } as Command);
        self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
    } else if (
        testCase === 'a4-justified-mixed' ||
        testCase === 'rich-text' ||
        testCase === 'rich-text-cs-size' ||
        testCase === 'shading' ||
        testCase === 'cell-text' ||
        testCase === 'row-exceptions' ||
        testCase === 'hyphenation' ||
        testCase === 'hyphenation-off'
    ) {
        const arabic = await dispatch({
            type: 'LOAD_FONT',
            id: ARABIC_ID,
            bytes: await fetchBytes(ARABIC_URL),
        } as Command);
        self.postMessage({ type: 'FONT_LOADED_RESULT', event: arabic });
        const latin = await dispatch({
            type: 'LOAD_FONT',
            id: LATIN_ID,
            bytes: await fetchBytes(LATIN_URL),
        } as Command);
        self.postMessage({ type: 'FONT_LOADED_RESULT', event: latin });
    } else if (testCase === 'theme-fonts') {
        /* Issue #355 — the three shipped faces under their `FontFamily` ids
           (what a theme typeface resolves to: "Liberation Sans" →
           `liberation`, "Noto Naskh Arabic" → `noto-naskh`). */
        for (const [id, url] of [
            ['liberation', LATIN_URL],
            ['amiri', DUAL_URL],
            ['noto-naskh', ARABIC_URL],
        ] as const) {
            const e = await dispatch({
                type: 'LOAD_FONT',
                id,
                bytes: await fetchBytes(url),
            } as Command);
            self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
        }
    } else if (testCase === 'font-substitution' || testCase?.startsWith('charts')) {
        /* Issue #329 — the faces the fixture's families substitute to
           (Carlito for Calibri, Noto Naskh Arabic for Simplified Arabic),
           under their `fonts.json` ids; Carlito is a `public/` asset, so
           it is fetched by its base-relative URL, not imported. The labels
           of the `charts*` goldens are Calibri too. */
        for (const [id, url] of [
            ['liberation', LATIN_URL],
            ['noto-naskh', ARABIC_URL],
            ['carlito', `${import.meta.env.BASE_URL}fonts/Carlito-Regular.ttf`],
        ] as const) {
            const e = await dispatch({
                type: 'LOAD_FONT',
                id,
                bytes: await fetchBytes(url),
            } as Command);
            self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
        }
    } else if (testCase === 'visible-text') {
        /* Issues #861 / #763 — the on-demand faces, as the shell loads them:
           every part of the emoji face (#908) and the first symbols face. */
        const base = import.meta.env.BASE_URL;
        const manifest = await (await fetch(`${base}fonts.json`)).json();
        const onDemand = (manifest.on_demand as OnDemandFont[]).filter(
            ({ id, color }) => color || id === 'noto-symbols2',
        );
        for (const [id, url] of [
            ['liberation', LATIN_URL],
            ['noto-naskh', ARABIC_URL],
            ...onDemand.map((face) => [face.id, `${base}${face.url}`] as const),
        ] as const) {
            const e = await dispatch({
                type: 'LOAD_FONT',
                id,
                bytes: await fetchBytes(url),
            } as Command);
            self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
        }
    } else if (testCase === 'formulas') {
        for (const [id, url] of [
            ['liberation', LATIN_URL],
            ['noto-naskh', ARABIC_URL],
            ['dejavu-math', `${import.meta.env.BASE_URL}fonts/DejaVuMathTeXGyre.ttf`],
        ] as const) {
            const e = await dispatch({
                type: 'LOAD_FONT',
                id,
                bytes: await fetchBytes(url),
            } as Command);
            self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
        }
    } else if (
        testCase === 'hello-arabic' ||
        testCase === 'editing-arabic' ||
        testCase === 'docx-round-trip'
    ) {
        const e = await dispatch({
            type: 'LOAD_FONT',
            id: ARABIC_ID,
            bytes: await fetchBytes(ARABIC_URL),
        } as Command);
        self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
    } else {
        const e = await dispatch({
            type: 'LOAD_FONT',
            id: LATIN_ID,
            bytes: await fetchBytes(LATIN_URL),
        } as Command);
        self.postMessage({ type: 'FONT_LOADED_RESULT', event: e });
    }

    let paintEvt: Event;
    switch (testCase) {
        case 'hello-latin':
            paintEvt = await dispatch({
                type: 'SHAPE_AND_RASTERIZE',
                text: 'hello',
                font_id: LATIN_ID,
                direction: 'LTR',
                px_size: 96,
            } as Command);
            break;

        case 'hello-arabic':
            paintEvt = await dispatch({
                type: 'SHAPE_AND_RASTERIZE',
                text: 'السلام',
                font_id: ARABIC_ID,
                direction: 'RTL',
                px_size: 96,
            } as Command);
            break;

        case 'a4-justified-mixed':
            paintEvt = await dispatch({
                type: 'RENDER_PAGE',
                text: A4_TEXT,
                font_id: ARABIC_ID,
                base_direction: 'RTL',
                px_size: 18,
                line_height: 26,
                align: 'JUSTIFY',
            } as Command);
            break;

        /* Issue #861 — symbols, emoji (a skin tone, a ZWJ sequence, a flag, a
           keycap; the text look with U+FE0E) and characters no face has, in
           both directions and over a highlight. */
        case 'visible-text': {
            const plain = 'Done \u2714 \u27a2 next \u2717, hot \u2600 or \u231a\ufe0e. ';
            const marked = 'Emoji \u{1f600} \u{1f44d}\u{1f3fd} \u2764\ufe0f';
            await dispatch({
                type: 'RENDER_PAGE',
                text:
                    `${plain}${marked} \u{1f469}\u200d\u{1f680} \u{1f1f8}\u{1f1e6} ` +
                    '1\ufe0f\u20e3 \u231a! \u0645\u0631\u062d\u0628\u0627 \u{1f44b} \u0628\u0643 ' +
                    '\u2714 No face: \u4e2d\u6587 \u0e01 end',
                font_id: 'liberation',
                base_direction: 'LTR',
                px_size: 32,
                line_height: 44,
                align: 'START',
            } as Command);
            const at = (text: string) => ({
                path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
                offset: new TextEncoder().encode(text).length,
            });
            paintEvt = await dispatch({
                type: 'APPLY_FORMATTING',
                range: { start: at(plain), end: at(plain + marked) },
                attrs: { bg_color: { r: 180, g: 230, b: 255, a: 255 } },
            } as Command);
            break;
        }

        case 'editing-arabic': {
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'السلام',
                font_id: ARABIC_ID,
                base_direction: 'RTL',
                px_size: 28,
                line_height: 42,
                align: 'START',
            } as Command);
            const e1 = await dispatch({
                type: 'INSERT_TEXT',
                at: undefined,
                text: ' عليكم',
            } as Command);
            self.postMessage({ type: 'EDIT_RESULT', step: 'insert-1', event: e1 });
            const e2 = await dispatch({
                type: 'INSERT_TEXT',
                at: undefined,
                text: ' ورحمة الله',
            } as Command);
            self.postMessage({ type: 'EDIT_RESULT', step: 'insert-2', event: e2 });
            const u1 = await dispatch({ type: 'UNDO' } as Command);
            self.postMessage({ type: 'EDIT_RESULT', step: 'undo', event: u1 });
            const r1 = await dispatch({ type: 'REDO' } as Command);
            self.postMessage({ type: 'EDIT_RESULT', step: 'redo', event: r1 });
            paintEvt = r1;
            break;
        }

        case 'docx-round-trip': {
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'افتح، عدِّل، احفظ.',
                font_id: ARABIC_ID,
                base_direction: 'RTL',
                px_size: 28,
                line_height: 42,
                align: 'START',
            } as Command);
            const saved = await dispatch({ type: 'SAVE_DOCX' } as Command);
            self.postMessage({ type: 'DOCX_RESULT', step: 'save', event: saved });
            if (saved.type === 'DOCUMENT_SAVED') {
                const reloaded = await dispatch({
                    type: 'LOAD_DOCX',
                    bytes: saved.bytes,
                } as Command);
                self.postMessage({ type: 'DOCX_RESULT', step: 'load', event: reloaded });
            }
            /* Issue #53 made `at: undefined` = "at the live caret", and
               LOAD_DOCX seats the caret at (0,0) — an implicit-append
               here would silently PREPEND (caught as a 0.211% golden
               drift). Say what the case means: place the caret at the
               end of the reloaded text, then insert. */
            const endOfText = new TextEncoder().encode('افتح، عدِّل، احفظ.').length;
            const endPos = {
                path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
                offset: endOfText,
            };
            await dispatch({
                type: 'SET_SELECTION',
                range: { start: endPos, end: endPos },
                caret: endPos,
            } as Command);
            paintEvt = await dispatch({
                type: 'INSERT_TEXT',
                at: undefined,
                text: ' تم التعديل',
            } as Command);
            break;
        }

        case 'table-merges': {
            /* Tables epic — a 3×3 grid with a 2×2 rectangular merge
               (gridSpan + vMerge in Word's collapsed shape) plus text in
               the merged cell, a neighbour, and a below-merge cell, so
               the golden pins span widths, continuation-row skipping,
               and border/edge alignment around merges. */
            const cellPos = (r: number, c: number) => ({
                path: {
                    steps: [
                        { kind: 'BLOCK', idx: 1 },
                        { kind: 'CELL', row: r, col: c },
                        { kind: 'BLOCK', idx: 0 },
                    ],
                },
                offset: 0,
            });
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'Merged tables',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 18,
                line_height: 26,
                align: 'START',
            } as Command);
            await dispatch({
                type: 'INSERT_TABLE',
                at: { steps: [{ kind: 'BLOCK', idx: 1 }] },
                rows: 3,
                cols: 3,
            } as Command);
            await dispatch({
                type: 'MERGE_CELLS',
                table_path: { steps: [{ kind: 'BLOCK', idx: 1 }] },
                from_row: 0,
                from_col: 0,
                to_row: 1,
                to_col: 1,
            } as Command);
            /* The engine owns the selection: after the first insert the
               live caret wins over the `at` hint, so each cell hop needs
               an explicit SET_SELECTION (the invariant the interactive
               shell relies on — CLAUDE.md Phase 4). */
            const selectCell = async (r: number, c: number) => {
                await dispatch({
                    type: 'SET_SELECTION',
                    range: { start: cellPos(r, c), end: cellPos(r, c) },
                    caret: cellPos(r, c),
                } as Command);
            };
            await selectCell(0, 0);
            await dispatch({
                type: 'INSERT_TEXT',
                at: cellPos(0, 0),
                text: 'merged 2×2',
            } as Command);
            await selectCell(0, 1);
            await dispatch({
                type: 'INSERT_TEXT',
                at: cellPos(0, 1),
                text: 'C3',
            } as Command);
            await selectCell(2, 1);
            paintEvt = await dispatch({
                type: 'INSERT_TEXT',
                at: cellPos(2, 1),
                text: 'below',
            } as Command);
            break;
        }

        case 'table-styles': {
            /* Issue #864 — Word's built-in table styles, from the gallery's
               own command: Grid Table 4 (as inserted: header row, first
               column, banded rows), List Table 3 with every option on, and
               Plain Table 3 in a right-to-left table (its rule beside the
               first column stands on the left of it). */
            const at = (idx: number, row: number, col: number) => ({
                path: {
                    steps: [
                        { kind: 'BLOCK', idx },
                        { kind: 'CELL', row, col },
                        { kind: 'BLOCK', idx: 0 },
                    ],
                },
                offset: 0,
            });
            paintEvt = await dispatch({
                type: 'RENDER_PAGE',
                text: 'Table styles',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 14,
                line_height: 20,
                align: 'START',
            } as Command);
            const styled = [
                { style_id: 'GridTable4-Accent1', patch: {} },
                {
                    style_id: 'ListTable3-Accent2',
                    patch: {
                        style_options: {
                            header_row: true,
                            total_row: true,
                            banded_rows: true,
                            first_column: true,
                            last_column: true,
                            banded_columns: true,
                        },
                    },
                },
                { style_id: 'PlainTable3', patch: { bidi_visual: true } },
            ];
            for (const [i, { style_id, patch }] of styled.entries()) {
                const idx = 1 + 2 * i;
                const table_path = { steps: [{ kind: 'BLOCK', idx }] };
                await dispatch({ type: 'INSERT_TABLE', at: table_path, rows: 5, cols: 4 } as Command);
                for (const [row, col, text] of [
                    [0, 0, 'Region'],
                    [0, 1, 'Spring'],
                    [0, 2, 'Summer'],
                    [0, 3, 'Year'],
                    [1, 0, 'North'],
                    [2, 0, 'South'],
                    [2, 2, '12'],
                    [3, 0, 'West'],
                    [4, 0, 'Total'],
                    [4, 3, '48'],
                ] as const) {
                    const caret = at(idx, row, col);
                    await dispatch({
                        type: 'SET_SELECTION',
                        range: { start: caret, end: caret },
                        caret,
                    } as Command);
                    await dispatch({ type: 'INSERT_TEXT', at: caret, text } as Command);
                }
                await dispatch({ type: 'APPLY_TABLE_STYLE', table_path, style_id } as Command);
                paintEvt = await dispatch({
                    type: 'SET_TABLE_PROPERTIES',
                    table_path,
                    patch,
                } as Command);
            }
            break;
        }

        case 'rich-text': {
            /* Rich text: a plain RenderPage, then ApplyFormatting spans of
               colour + size over mixed Arabic/English. The 44px size span
               starts at offset 3 — mid-"Hello" — so it splits a shaping run
               purely on a style change; it also overlaps both colour spans. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'Hello أهلا world عالم done.',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 26,
                line_height: 56,
                align: 'START',
            } as Command);
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 14 },
                },
                attrs: { color: { r: 200, g: 30, b: 30, a: 255 } },
            } as Command);
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 14 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 35 },
                },
                attrs: { color: { r: 30, g: 70, b: 200, a: 255 } },
            } as Command);
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 3 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 29 },
                },
                attrs: { font_size: 44 },
            } as Command);
            /* Sprint 6 — exercise the decoration + highlight render paths:
               underline + strikethrough strokes and a background colour. */
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 15 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 20 },
                },
                attrs: { underline: 'Single' },
            } as Command);
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 30 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 35 },
                },
                attrs: { strike: true },
            } as Command);
            paintEvt = await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 6 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 14 },
                },
                attrs: { bg_color: { r: 255, g: 235, b: 120, a: 255 } },
            } as Command);
            break;
        }

        case 'list-bullet-numbered': {
            /* Issue #50 — interactive-path lists: TOGGLE_LIST must produce a
               VISIBLE marker in the hanging gutter plus the stock level
               indent (start 36 pt / hanging 18 pt). Two bullet items (the
               second long enough to wrap, pinning the wrapped-lines-hug-
               the-start-indent rule) and two numbered items pin both
               synthesis kinds. Each range ends INSIDE its last item: one that
               ends at a paragraph's start does not hold it (issue #901). */
            const pos = (idx: number, offset: number) => ({
                path: { steps: [{ kind: 'BLOCK', idx }] },
                offset,
            });
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'First bullet item',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 18,
                line_height: 26,
                align: 'START',
            } as Command);
            await dispatch({ type: 'SPLIT_PARAGRAPH', at: pos(0, 17) } as Command);
            await dispatch({
                type: 'INSERT_TEXT',
                at: pos(1, 0),
                text:
                    'Second bullet item stretched with enough trailing words ' +
                    'that the line wraps and proves wrapped lines hug the ' +
                    'start indent instead of the gutter',
            } as Command);
            await dispatch({ type: 'SPLIT_PARAGRAPH', at: pos(1, 143) } as Command);
            await dispatch({
                type: 'INSERT_TEXT',
                at: pos(2, 0),
                text: 'Numbered item one',
            } as Command);
            await dispatch({ type: 'SPLIT_PARAGRAPH', at: pos(2, 17) } as Command);
            await dispatch({
                type: 'INSERT_TEXT',
                at: pos(3, 0),
                text: 'Numbered item two',
            } as Command);
            await dispatch({
                type: 'TOGGLE_LIST',
                range: { start: pos(0, 0), end: pos(1, 1) },
                kind: 'Bullet',
            } as Command);
            paintEvt = await dispatch({
                type: 'TOGGLE_LIST',
                range: { start: pos(2, 0), end: pos(3, 1) },
                kind: 'Number',
            } as Command);
            break;
        }

        case 'rich-text-caps': {
            /* Issue #37 — <w:caps>/<w:smallCaps> display transform: the
               middle word renders ALL-CAPS, the last word renders in
               0.8x small caps; the leading word stays untouched as the
               control. The document model keeps the original text. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'plain allcaps smallcaps',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 26,
                line_height: 40,
                align: 'START',
            } as Command);
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 6 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 13 },
                },
                attrs: { caps: true },
            } as Command);
            paintEvt = await dispatch({
                type: 'APPLY_FORMATTING',
                range: {
                    start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 14 },
                    end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 23 },
                },
                attrs: { small_caps: true },
            } as Command);
            break;
        }

        case 'rich-text-cs-size': {
            /* Issue #359 — one run, two sizes: the Latin slot is set to 22
               px and the complex-script slot (`font_slot: 'ComplexScript'`,
               OOXML's `<w:szCs>`) to 40 px, so the Arabic words of the SAME
               run render nearly twice as large as the Latin ones and the
               line breaks follow both. */
            const p0 = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
            const text =
                'Latin text at the Latin size مع نص عربي بالحجم المعقد in one run, ' +
                'wrapping across lines حيث يتبع كل سطر الحجمين معا.';
            await dispatch({
                type: 'RENDER_PAGE',
                text,
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 22,
                line_height: 56,
                align: 'START',
            } as Command);
            const whole = {
                start: p0,
                end: { ...p0, offset: new TextEncoder().encode(text).length },
            };
            await dispatch({
                type: 'APPLY_FORMATTING',
                range: whole,
                attrs: { font_size: 22, font_slot: 'Latin' },
            } as Command);
            paintEvt = await dispatch({
                type: 'APPLY_FORMATTING',
                range: whole,
                attrs: { font_size: 40, font_slot: 'ComplexScript' },
            } as Command);
            break;
        }

        case 'tab-stops-center-kind-ltr': {
            /* L2.1 (#6) — Center tab kind at 250 pt. Segment "City"
               sits to the right of a TAB; its midpoint lands at
               column 250 in paragraph-content coords. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'Name\tCity',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 18,
                line_height: 26,
                align: 'START',
            } as Command);
            const wholeRange = {
                start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
                end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
            };
            paintEvt = await dispatch({
                type: 'SET_TAB_STOPS',
                range: wholeRange,
                stops: [{ position_pt: 250, kind: 'Center', leader: undefined }],
            } as Command);
            break;
        }

        case 'tab-stops-right-kind-ltr': {
            /* L2.1 (#6) — Right tab kind at 300 pt. Segment "Total"
               right-edge lands at column 300. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'Year\tTotal',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 18,
                line_height: 26,
                align: 'START',
            } as Command);
            const wholeRange = {
                start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
                end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
            };
            paintEvt = await dispatch({
                type: 'SET_TAB_STOPS',
                range: wholeRange,
                stops: [{ position_pt: 300, kind: 'Right', leader: undefined }],
            } as Command);
            break;
        }

        case 'autofit-long-url-overflow': {
            /* L2.2 (#7) — single-cell autofit table containing a pure-
               letter token (no break opportunities). The column floor
               anchors at the token's min_content, so the table
               overflows the right page margin rather than wrapping
               the token mid-character. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 18,
                line_height: 26,
                align: 'START',
            } as Command);
            await dispatch({
                type: 'INSERT_TABLE',
                at: { steps: [{ kind: 'BLOCK', idx: 1 }] },
                rows: 1,
                cols: 1,
            } as Command);
            const cellStart = {
                path: {
                    steps: [
                        { kind: 'BLOCK', idx: 1 },
                        { kind: 'CELL', row: 0, col: 0 },
                        { kind: 'BLOCK', idx: 0 },
                    ],
                },
                offset: 0,
            };
            paintEvt = await dispatch({
                type: 'INSERT_TEXT',
                at: cellStart,
                text: 'a'.repeat(100),
            } as Command);
            break;
        }

        case 'tab-stops-decimal-kind-ltr': {
            /* L2.1 (#6) — Decimal tab kind at 250 pt. Segment "12.50"
               aligns its `.` separator at column 250. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: 'Price\t12.50',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 18,
                line_height: 26,
                align: 'START',
            } as Command);
            const wholeRange = {
                start: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
                end: { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 },
            };
            paintEvt = await dispatch({
                type: 'SET_TAB_STOPS',
                range: wholeRange,
                stops: [{ position_pt: 250, kind: 'Decimal', leader: undefined }],
            } as Command);
            break;
        }

        case 'theme-fonts': {
            /* Issue #355 — a Word default-template document whose theme
               names faces the editor ships: body Latin in Liberation Sans,
               body Arabic (`+Body CS`, the theme's `Arab` row) in Noto
               Naskh, the heading (`+Headings`, accent1 shaded BF) in Amiri;
               one run naming Amiri explicitly, one Arabic run rebound to
               `majorBidi`, two theme-coloured runs. Without theme
               resolution every run would paint in the stack default.
               Zoom 2 so the 11 pt body text is legible in the golden. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: 'liberation',
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(THEME_DOCX_URL),
            } as Command);
            break;
        }

        case 'soft-hyphen': {
            /* Issue #335 — a justified paragraph whose long words carry
               author-placed soft hyphens (`<w:softHyphen/>`): a line that
               breaks at one ends with a drawn hyphen, every other soft
               hyphen stays invisible; the second paragraph's non-breaking
               hyphens (`<w:noBreakHyphen/>`) render and never split their
               word. Zoom 2 so the 11 pt text is legible in the golden. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(SOFT_HYPHEN_DOCX_URL),
            } as Command);
            break;
        }

        case 'run-content': {
            /* Issue #357 — Symbol / Wingdings `<w:sym>` glyphs drawn
               through their Unicode equivalents (the ✓ no shipped face has
               draws the □ stand-in), a `<w:cr/>` line break, a header-style
               line of two `<w:ptab>`s (centre; right with a dot leader),
               and a `<w:bdo w:val="rtl">` override beside a `<w:dir>`
               embedding. Zoom 2 for legibility. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(RUN_CONTENT_DOCX_URL),
            } as Command);
            break;
        }

        case 'hyphenation':
        case 'hyphenation-off': {
            /* Issue #326 — the same five justified paragraphs with
               `<w:autoHyphenation/>` on / off: on, the English prose breaks
               long words at their en-US patterns (at most two hyphenated
               lines in a row, never its last word); the
               `<w:suppressAutoHyphens/>` copy, the capitals
               (`doNotHyphenateCaps`), the Arabic (Kashida) and the French
               (no patterns) paragraphs lay out identically in both. Zoom 2
               for legibility. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(
                    testCase === 'hyphenation' ? HYPHENATION_ON_DOCX_URL : HYPHENATION_OFF_DOCX_URL,
                ),
            } as Command);
            break;
        }

        case 'page-borders':
        case 'line-numbers':
        case 'cell-paragraph-decor':
        case 'table-lines':
        case 'shading':
        case 'cell-text':
        case 'row-exceptions':
        case 'border-styles':
        case 'page-marks':
        case 'drop-cap': {
            /* Issue #328 — `<w:pgBorders>` / `<w:lnNumType>` /
               `<w:framePr w:dropCap>` fixtures (`tools/roundtrip
               --gen-seed`), A4 at 1:1. Issue #487 — `border-styles`: a
               double page border + one paragraph per line style. Issue
               #988 — `table-lines`: the lines and fills of seven tables. Issue
               #1060 — `shading`: colours of the theme and patterns. Issue
               #1061 — `cell-text`: turned, unwrapped and fitted cells. Issue
               #1062 — `row-exceptions`: rows unlike their table. Issue
               #860 — `page-marks`: a page colour, a diagonal watermark and
               Word's horizontal lines (page 1 of 3). */
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(
                    testCase === 'page-borders'
                        ? PAGE_BORDERS_DOCX_URL
                        : testCase === 'line-numbers'
                          ? LINE_NUMBERS_DOCX_URL
                          : testCase === 'cell-paragraph-decor'
                            ? CELL_DECOR_DOCX_URL
                            : testCase === 'table-lines'
                              ? TABLE_LINES_DOCX_URL
                              : testCase === 'shading'
                              ? SHADING_DOCX_URL
                              : testCase === 'cell-text'
                              ? CELL_TEXT_DOCX_URL
                              : testCase === 'row-exceptions'
                              ? ROW_EXCEPTIONS_DOCX_URL
                              : testCase === 'border-styles'
                                ? BORDER_STYLES_DOCX_URL
                                : testCase === 'page-marks'
                                  ? PAGE_MARKS_DOCX_URL
                                  : DROP_CAP_DOCX_URL,
                ),
            } as Command);
            break;
        }

        case 'picture-framing': {
            /* Issue #191 — one 2 x 1 in frame per framing of the same
               picture: whole, cropped (`<a:srcRect>`), a quarter turn,
               padded (a negative crop), and a floating mirrored one tilted
               by 30 degrees with text around its bounding box. A4 at 1:1. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(FRAMED_PICTURES_DOCX_URL),
            } as Command);
            await decodeForCase();
            paintEvt = await dispatch({
                type: 'REQUEST_PAINT',
                viewport: { x: 0, y: 0, w: 0, h: 0 },
                dirty: undefined,
            });
            break;
        }

        case 'formulas': {
            /* Issue #858 — one line per kind of formula, inline and
               displayed, Latin and Arabic. Zoom 2: a script is 7 pt. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: 'liberation',
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await docxOfFixture(FORMULAS_DOCUMENT_URL),
            } as Command);
            break;
        }

        case 'charts':
        case 'charts-report': {
            /* Issue #859 — ten charts, two in a row: columns, stacked bars
               (an Arabic title), 100 % columns with the legend on the right,
               smooth lines with markers, a pie with percentages, stacked
               areas, a doughnut, a scatter chart, columns with data labels
               over turned names, and a kind that is not drawn (a frame
               naming it). Zoom 2 so the 10 pt labels stay legible.
               `charts-report` (issue #948): columns with a line on a second
               axis, the same from right to left, parts placed by hand, a
               trend line, a data table, single labels, an exploded pie and a
               curve through points. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: 'liberation',
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(
                    testCase === 'charts' ? CHARTS_DOCX_URL : REPORT_CHARTS_DOCX_URL,
                ),
            } as Command);
            break;
        }

        case 'shapes': {
            /* Issue #856 — the reference document's rows of shapes (presets,
               gradient, dashes, a turned rectangle, an arrow, a group at half
               scale, VML, the horizontal line), then text in shapes, a
               freeform, a turned group and two floating shapes. A4 at 1:1. */
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: LATIN_ID,
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await docxOfFixture(SHAPES_DOCUMENT_URL),
            } as Command);
            break;
        }

        case 'font-substitution': {
            /* Issue #329 — a document naming Calibri (Latin) and
               Simplified Arabic (complex script), neither shipped: the
               Latin text paints in Carlito, the Arabic in Noto Naskh
               Arabic, both at Word's font-derived line pitch (Word 2013's
               Normal `w:line="259"`). Zoom 2 so the 11 pt body stays
               legible; `run.mjs` screenshots the top band. */
            await dispatch({ type: 'SET_ZOOM', scale: 2 } as Command);
            await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: 'liberation',
                base_direction: 'LTR',
                px_size: 15,
                line_height: 22,
                align: 'START',
            } as Command);
            paintEvt = await dispatch({
                type: 'LOAD_DOCX',
                bytes: await fetchBytes(SUBSTITUTION_DOCX_URL),
            } as Command);
            break;
        }

        case 'interactive':
            /* Blank A4 page seeded with one empty paragraph. RenderPage
               caches the layout config so subsequent InsertText / Undo /
               Redo commands from the textarea auto-repaint. LTR like the
               editor's own boot document (issue #552). */
            paintEvt = await dispatch({
                type: 'RENDER_PAGE',
                text: '',
                font_id: DUAL_ID,
                base_direction: 'LTR',
                px_size: 24,
                line_height: 36,
                align: 'START',
            } as Command);
            break;

        case 'glyph-a':
        default:
            paintEvt = await dispatch({
                type: 'RASTERIZE_GLYPH',
                font_id: LATIN_ID,
                ch: 'A',
                px_size: 128,
            } as Command);
            break;
    }
    await loadCaseStyles(
        {
            missing: () => engine?.drain_missing_glyphs() as Event | undefined,
            dispatch,
            fetchBytes,
        },
        import.meta.env.BASE_URL,
    );
    self.postMessage({ type: 'PAINT_RESULT', event: paintEvt });
    /* Issue #958 — the picture leaves the worker at the end of its next
       frame; in the frame after that it is out. */
    for (let i = 0; i < 2; i++) await new Promise((r) => self.requestAnimationFrame(r));
    self.postMessage({ type: 'IDLE' });
}

async function handleCommand(msg: CommandMsg): Promise<void> {
    try {
        const result = await dispatch(msg.cmd);
        self.postMessage({ type: 'COMMAND_RESULT', id: msg.id, event: result });
    } catch (e: unknown) {
        const error = e instanceof Error ? e.message : String(e);
        self.postMessage({
            type: 'COMMAND_RESULT',
            id: msg.id,
            event: { type: 'ERROR', message: error } as Event,
        });
    }
}

/* ===================================================================
   Phase 2 §6/§7 — EngineClient (id-routed) message path.

   This runs ALONGSIDE the Phase 1 test-harness path above. A given worker
   instance only ever receives one protocol (the visual-diff harness uses the
   harness path; `EngineClient` uses this path), so they coexist without
   interfering.
   =================================================================== */

/**
 * Reply to an id-routed request with a failure. A WASM trap/panic
 * (`RuntimeError` / `unreachable`) is fatal: flag it and close the worker so
 * the client can spin up a fresh one and recover.
 */
function replyError(id: number, e: unknown): void {
    const error = e instanceof Error ? e.message : String(e);
    if (engineDied(e)) reportDeath(id, error);
    else self.postMessage({ id, ok: false, error });
}

/** Issue #98 — the last message of this worker brings the rows along that the
 *  storage may not have. `id`: the request it died in; the page knows whether
 *  that was answered. */
function reportDeath(id: number | undefined, error: string): void {
    const death = { ...(id === undefined ? {} : { id }), ok: false, error, trap: true };
    try {
        self.postMessage({ ...death, ...ledger.everything() });
    } catch {
        /* No memory for a copy of the rows. The page has most of them. */
        self.postMessage(death);
    }
    self.close();
}

/** An engine runs its commands from microtasks of its own, so it dies in an
 *  uncaught error of this worker, and the command is never answered. */
function watchForDeath(): void {
    self.addEventListener('error', (e) => {
        e.preventDefault();
        console.error('[worker] the engine stopped', e.message);
        reportDeath(answering, e.message || 'worker error');
    });
}

async function handleClientInit(msg: ClientInitMsg): Promise<void> {
    answering = msg.id;
    watchForDeath();
    try {
        await init({
            module_or_path: new URL(
                '../../../crates/engine-wasm/pkg/engine_wasm_bg.wasm',
                import.meta.url,
            ),
        });
        /* Issue #1135 - the files are here: an error from now on is a crash. */
        self.postMessage({ up: true });
        /* Pick the renderer once, before the canvas takes a context:
           transferControlToOffscreen is one-shot, so this choice is permanent
           for the canvas (Backlog #4). Issue #233 — Canvas2D, unless the
           client asks for the GPU: Vello draws the first page only and no
           pictures, so what a computer's browser offers must not decide it. */
        const probed = msg.probeGpu === true;
        const probe = probed
            ? await probeBackend(msg.mockBackend)
            : { renderer: 'canvas2d', mocked: false };
        const renderer = probe.renderer;
        engine = await constructEngine(msg.canvas, probe);
        pageSurfaces.set(0, msg.canvas);
        watchSurface(0, msg.canvas);
        if (msg.logDb) setActiveLogDb(msg.logDb);
        setRowKey(msg.rowKey);
        sweepCopies();
        const logOpen = await openLog(msg.documentId, msg.log);
        cleanMark = { clean: true };
        snap.committedPackageHash = undefined;
        snap.pendingPackage = undefined;
        snap.storedParts.clear();
        /* Issue #268 — the session's first snapshot is its pinned base. */
        snap.pinNextSnapshot = true;
        snap.aloneNextSnapshot = false;
        /* Issue #43 — inject today's date so DATE fields resolve at
           layout time (Word updates DATE on open/print). The engine core
           never reads a wall clock, so native tests and byte-stable
           exports stay deterministic. Issue #793 — this is only the first
           reading: every command that evaluates fields brings its own
           (`handleClientCommand`). */
        await dispatch(renderClock(new Date()));
        /* Report worker-context cross-origin isolation (D2.3) + the chosen
           renderer (Backlog #4) in the reply. */
        self.postMessage({
            id: msg.id,
            ok: true,
            crossOriginIsolated: self.crossOriginIsolated,
            renderer,
            probed,
            logOpen,
        });
    } catch (e: unknown) {
        replyError(msg.id, e);
    }
}

async function handleClientRecover(msg: ClientRecoverMsg): Promise<void> {
    answering = msg.id;
    watchForDeath();
    try {
        const log = withPasswords(msg, msg.passwords);
        await init({
            module_or_path: new URL(
                '../../../crates/engine-wasm/pkg/engine_wasm_bg.wasm',
                import.meta.url,
            ),
        });
        self.postMessage({ up: true });
        if (msg.logDb) setActiveLogDb(msg.logDb);
        setRowKey(msg.rowKey);
        sweepCopies();
        /* Issue #66 — pick the backend exactly as INIT does. The fresh
           canvas has taken no context yet, so Vello is available again
           whenever the GPU is. The engine reports what it ACTUALLY paints
           with on `Event::Recovered.renderer`; that value — never a
           remembered INIT-time one — is what the reply and the shell's
           `__renderer` carry. */
        /* Issue #99 — after a crash loop on the GPU backend the client asks
           for no probe, so a failing WebGPU driver / shader path cannot be
           re-selected and trap this generation too. */
        const probe =
            msg.probeGpu === true
                ? await probeBackend(msg.mockBackend)
                : { renderer: 'canvas2d', mocked: false };
        const probed = probe.renderer;
        engine = await constructEngine(msg.canvas, probe);
        pageSurfaces.set(0, msg.canvas);
        watchSurface(0, msg.canvas);
        /* Resume the event-log sequence past what was already persisted, so
           post-recovery appends don't collide with or shadow prior rows. */
        logSequence = msg.lastSeq;
        ledger.start(msg.lastSeq);
        trapAfterCommands = null;
        if (msg.log === undefined) continueLog(msg.session);
        const logOpen = msg.log === undefined || (await openLog(msg.documentId, msg.log));
        /* Issue #388 - the recovered log keeps its own marker. */
        cleanMark = {
            clean:
                !logOpen ||
                (await within(ANSWER_MS, 'the mark', loadCleanMarker()).catch(() => undefined)) !==
                    false,
        };
        /* Issue #85 — base snapshot + replayed tail, inside the engine.
           Issue #241 — the candidates are tried newest first: a snapshot
           that does not restore (unreadable row) falls back to the next
           older one with its longer tail — every retained snapshot keeps
           its full tail (`persistSnapshot`'s pruning invariant) — and
           finally to the bare log. `Command::Recover` starts from a reset
           engine every time, so a failed attempt leaves nothing behind. */
        /* Issue #268 — candidates are SCORED, not just tried until one
           restores: a readable snapshot whose detached package is gone
           (a `packages` row lost after its snapshot landed — issue #314
           keeps a failed write from producing one, but stored data can
           still be damaged or evicted)
           restores, but saves through the minimal writer — silently
           losing the sibling parts. An older base that still has its
           package (or the complete bare log, which re-opens the file)
           ranks higher; a pinned base restored without its pruned tail
           ranks below any full-tail base. Every attempt starts from a
           reset engine, so the best one is re-dispatched when a later,
           worse attempt left the engine in its state. */
        const attempt = (candidate: RecoveryCandidate): Promise<Event> => {
            /* Issue #1150 — and the pictures it names. */
            for (const name of candidate.parts ?? []) {
                const bytes = msg.parts?.get(name);
                if (bytes) engine?.hand_over_part(name, bytes);
            }
            return dispatch({
                type: 'RECOVER',
                snapshot: candidate.snapshot,
                /* A gapped tail (pruning passed a pinned base) would replay
                   edits out of context: restore the base alone. */
                log_tail:
                    candidate.tailComplete === false
                        ? []
                        : log.commands
                              .filter((c) => c.seq > candidate.seq)
                              .flatMap((c) => replayOf(c.cmd)),
                ...(msg.rendererDowngrade ? { renderer_downgrade: msg.rendererDowngrade } : {}),
                /* Issue #212 — the detached package the snapshot names. */
                ...(candidate.package ? { package: candidate.package } : {}),
            });
        };
        const {
            evt,
            base,
            snapshotFallbacks,
            pinnedFailed,
            packageFallbacks,
        } = await pickRecoveryBase(log.candidates, attempt, (m) => console.warn(m), msg);
        const tailDropped = base.tailComplete === false && base.snapshot.length > 0;
        const journalGap = countJournalGap(base, msg.commands, msg.journalGapSeqs);
        const packageLost = evt.type === 'RECOVERED' && evt.package_lost;
        if (packageLost) {
            console.warn(
                '[worker] recovery: no retained base still has its source package — ' +
                    'the recovered session saves through the minimal-package writer',
            );
        }
        /* The replay tail of the NEXT recovery starts after the base this
           one actually restored (0 = none: the next logged command then
           takes a snapshot straight away — `seq - 0 ≥ SNAPSHOT_EVERY`
           once the log is long). */
        snap.lastSnapshotAt = evt.type === 'RECOVERED' && evt.snapshot_restored ? base.seq : 0;
        /* Issue #212 — the store holds the package the restored snapshot
           named (the engine re-attached it and primed its key), so the
           next snapshot need not ship it again. Anything else ships.
           Issue #268 — unless the engine could not attach it.
           Issue #314 — the bytes were READ from the store, so it is a
           committed package (and `persistSnapshot` re-verifies it). */
        snap.committedPackageHash =
            snap.lastSnapshotAt > 0 && base.package !== undefined && !packageLost
                ? base.packageHash
                : undefined;
        snap.pendingPackage = undefined;
        snap.storedParts = new Set(
            (snap.lastSnapshotAt > 0 && base.parts?.filter((name) => msg.parts?.has(name))) || [],
        );
        /* Issue #268 — re-pin when the pinned base proved unreadable or
           nothing was restored (the document now descends from no
           persisted base). */
        snap.pinNextSnapshot = pinnedFailed || snap.lastSnapshotAt === 0;
        /* Issue #43 — a recovered engine needs the render date again.
           Dispatched AFTER `RECOVER`: its session reset wipes the clock
           half (TIME fields), so an injection ahead of it was lost. */
        await dispatch(renderClock(new Date()));
        /* Issue #446 - a snapshot knows that the document has a password, and
           the page may still know which. */
        passwordId = recoveredPasswordId(base, log.commands);
        const password = passwordId === undefined ? undefined : msg.passwords?.get(passwordId);
        if (password !== undefined && passwordEvent().state === 'Forgotten') {
            await dispatch({ type: 'SET_DOCUMENT_PASSWORD', password });
        }
        notePassword();
        /* What was written before the document got its password, or lost it, is
           still there when the last generation never came to the snapshot that
           takes it out. */
        const { sealed } = sealing();
        const unstored = new Set(msg.unstored);
        snap.aloneNextSnapshot = [
            ...msg.candidates.filter((c) => c.snapshot.length > 0),
            /* One that only the page has is still to be written (`writeRow`). */
            ...msg.commands.map((row) => (unstored.has(row.seq) ? { ...row, ...sealing() } : row)),
        ].some((row) => row.sealed !== sealed);
        const recovered = evt.type === 'RECOVERED' ? evt : undefined;
        /* DEV mock (issue #99): the engine truthfully says `canvas2d`;
           the mocked generation must keep reporting the backend it
           pretends to run, or the crash-loop policy never sees Vello. */
        if (recovered && probe.mocked) recovered.renderer = probe.renderer;
        const renderer = recovered?.renderer ?? probed;
        const restored = recovered?.snapshot_restored === true;
        /* Issue #97 — the engine holds a live session when a snapshot was
           restored OR the replayed tail brought a document of its own (the
           boot RENDER_PAGE, an open: issue #906, with or without a layout
           config). The shell then keeps it instead of re-seeding, so it
           needs the same a11y rebuild as a snapshot restore. */
        const sessionRestored = recovered?.document_restored === true;
        self.postMessage({
            id: msg.id,
            ok: true,
            evt,
            renderer,
            /* Issue #330 - a boot that recovers (carry-over) never saw INIT's reply. */
            crossOriginIsolated: self.crossOriginIsolated,
            logOpen,
            restored,
            appliedCommands: recovered?.applied_commands ?? 0,
            snapshotFallbacks,
            logComplete: msg.logComplete,
            packageFallbacks,
            packageLost,
            pinnedBase: restored && base.pinned === true,
            tailDropped,
            /* Issue #390 - replay-tail commands whose row was never written. */
            journalGap,
            /* Issue #503 - values the restore clamped into Word's limits, and
               replayed commands the argument guards refused (skipped). */
            boundsRepaired: recovered?.bounds_repaired ?? 0,
            refusedCommands: recovered?.refused_commands ?? 0,
            /* Issues #708 / #712 - replayed commands whose effect needed the
               layout the replay lacks (degraded), and errors that changed
               nothing (the live session got them too). */
            layoutDependentCommands: recovered?.layout_dependent_commands ?? 0,
            skippedCommands: recovered?.skipped_commands ?? 0,
            /* Issue #315 — when the restored snapshot was persisted, so
               the shell can say since when edits were lost. */
            ...(restored && base.takenAt !== undefined ? { baseTakenAt: base.takenAt } : {}),
            ...(recovered ? { baseSeq: base.seq } : {}),
        });
        answering = undefined;
        /* Issue #98 — the rows only the page had, and the changes nobody had
           answered yet. */
        if (msg.unsaved === true) noteCleanMark({ clean: false });
        for (const row of msg.commands) if (unstored.has(row.seq)) writeRow(row);
        if (unstored.size > 0) armIdleSnapshot();
        /* §10 — the recovered engine has no a11y cache, so this delta is a
           full `Replace`: the mirror DOM rebuilds from the restored tree
           instead of narrating 200 replayed edits. */
        if (sessionRestored) {
            const delta = await dispatch({ type: 'REQUEST_ACCESSIBILITY_DELTA' });
            if (delta.type === 'ACCESSIBILITY_TREE_DELTA') {
                self.postMessage({ evt: delta });
                noteFirstWords(delta.patches);
                /* Issue #194 — the replace covers every replayed edit. */
                broadcastPageSeq = engine.page_text_seq();
                /* Issue #231 — same idea for the geometry counter: whatever
                   repainting the replay itself triggered is already
                   reflected in the state the shell just rebuilt from. */
                broadcastGeometrySeq = engine.paint_geometry_seq();
                /* Issue #387 — the restored document's comment ranges. */
                broadcastPageMarks();
            }
        }
        /* Issue #268 — a pinned base restored WITHOUT its (pruned) tail:
           the log rows after it describe edits this engine never applied.
           Snapshot the recovered state at the log head straight away, so
           the next recovery replays only what happens from here on.
           Queued (this task holds the queue); it reads `logSequence` when
           it RUNS, so commands queued ahead of it are both applied and
           counted — the stamp matches the state it captures. */
        if ((tailDropped || snap.aloneNextSnapshot) && logSequence > snap.lastSnapshotAt) {
            void enqueue(() => takeSnapshot(logSequence));
        }
    } catch (e: unknown) {
        replyError(msg.id, e);
    }
}

/** Issue #98 — how an engine dies outside a test (see `watchForDeath`). */
function dieInCommand(): Promise<never> {
    queueMicrotask(() => engine!.debug_force_trap());
    return new Promise(() => undefined);
}

/** Issue #837 - what a paste with pictures the clipboard only names asks of this
 *  worker. */
function largePasteIo(running: Engine): LargePasteIo {
    return {
        run: dispatch,
        media: () => running.media_entries() as MediaEntry[],
        kept: async (copy) => {
            await writtenCopy(copy);
            /* Everything typed behind the paste waits for it. */
            const pictures = keptPictures(copy, Date.now());
            return within(2 * ANSWER_MS, 'the pictures of the copy', pictures);
        },
    };
}

async function handleClientCommand(msg: ClientCommandMsg): Promise<void> {
    if (!engine) {
        self.postMessage({ id: msg.id, ok: false, error: 'engine not initialized' });
        return;
    }
    answering = msg.id;
    try {
        const t0 = performance.now();
        /* Issue #467 - a lone UTF-16 surrogate would reach the engine as
           U+FFFD (the wasm string glue substitutes it): refuse it here,
           typed, and leave it out of the log (a replay would insert the
           U+FFFD the live session refused). The engine owns the rest of
           the text table (control characters, U+FFFE / U+FFFF). */
        const refusedText = refuseIllFormedText(msg.cmd);
        /* Issues #793 / #751 - a command that evaluates DATE / TIME fields
           brings the time it was issued: install it first (not a document
           change, so ahead of the revision read). A clock the engine
           refuses (a year past 9999) leaves the previous one in force. */
        const clockBefore = clockInForce;
        const clock =
            refusedText === undefined &&
            msg.clock !== undefined &&
            (await dispatch(msg.clock)).type !== 'ERROR'
                ? msg.clock
                : undefined;
        /* Issue #742 - did THIS command move the engine's document
           revision? Read around the dispatch on the very engine that ran
           it (commands are serialized, so nothing else moves it in
           between). The reply carries the answer so the main thread's
           unsaved-changes fold reads the same signal as the log's marker. */
        const ran = engine;
        const revisionBefore = ran.document_mutation_seq();
        if (trapInside && isJournalled(msg.cmd) && --trapAfterCommands! <= 0) {
            await dieInCommand();
        }
        const large =
            refusedText === undefined && namesPictures(msg.cmd)
                ? await pasteNamedPictures(msg.cmd, largePasteIo(ran))
                : undefined;
        const evt = refusedText ?? large?.evt ?? (await dispatch(msg.cmd));
        const documentChanged = ran.document_mutation_seq() !== revisionBefore;
        const elapsed = performance.now() - t0;
        notePaintVersion(evt);
        if (msg.cmd.type === 'LOAD_FONT') {
            facesChanged = true;
            mathFontAsked = false;
        }
        /* Issues #763 / #858 - ahead of the reply: whoever awaits the command
           (a PDF export) can then wait for the faces it turned out to need. */
        broadcastWantedFaces();
        const brought = evt.type === 'ERROR' ? undefined : msg.passwordId;
        const another = startsNewDocument(msg.cmd) && evt.type !== 'ERROR';
        if (another) noteName(undefined);
        const otherRows = notePassword(brought);
        if (another) ownCopy = undefined;
        if (otherRows && sealing().sealed && ownCopy !== undefined) {
            const copy = ownCopy;
            ownCopy = undefined;
            copyWrites = copyWrites.then(() => forgetCopy(copy)).catch((e: unknown) => {
                console.warn('[clipboard] the pictures of the copy are still kept', e);
            });
        }
        /* Issue #399 - File > New / Close answers a SELECTION_CHANGED, as a
           click does: say here that the document is another one, where an
           open's DOCUMENT_LOADED says it. */
        if (msg.cmd.type === 'CLOSE_DOCUMENT' && evt.type !== 'ERROR') {
            self.postMessage({ evt: { type: 'DOCUMENT_CLOSED' } satisfies Event });
        }
        const logged = refusedText === undefined && isJournalled(msg.cmd, evt.type !== 'ERROR');
        /* Issue #831 - when it recorded its changes, for the row on both sides. */
        const recorded = ran.review_clock();
        /* Issue #1350 - the clock an edit of a date read, for its row. */
        const read = ran.read_clock() ? clockInForce : undefined;
        self.postMessage({
            id: msg.id,
            ok: true,
            evt,
            elapsed,
            documentChanged,
            ...(msg.forFile ? { forFile: true } : {}),
            ...(large && large.leftOut.length > 0 ? { leftOut: large.leftOut } : {}),
            /* Issue #98 - the number of the last row written below. */
            ...(logged ? { row: logSequence + (clock ? 1 : 0) + 1 } : {}),
            ...(recorded !== undefined ? { recorded } : {}),
            ...ledger.news(),
        });
        answering = undefined;
        /* Issue #388 - fold the command into the clean marker (off the
           critical path, queued ahead of this command's log row). */
        noteCleanMark(
            foldReply(cleanMark, msg.cmd, evt, documentChanged, msg.forFile ? msg.id : undefined),
        );
        /* D2.8 backpressure (PHASE_2_BRIDGE_MEMORY.md §12 risk 5): persist to
           the event log OFF the critical path. The RPC response is already
           sent, so event-log latency never throttles command throughput. */
        if (logged) {
            /* Issue #708 - a command resolved against the layout is
               journalled as what it resolved to (the engine's answer, read
               now: nothing else has reached the engine since the reply).
               Issue #751 - the clock it read goes in front of it. */
            const entry = (): Command =>
                readAt(
                    recordedAt(
                        journalEntry(
                            large?.cmd ?? msg.cmd,
                            evt.type !== 'ERROR',
                            (cmd, ok) => engine!.journal_entry(cmd, ok) as Command,
                        ),
                        recorded,
                    ),
                    read,
                );
            const resolved =
                commandMeta(msg.cmd.type).journal !== 'as_sent' || read !== undefined;
            /* Issue #446 - only a password the document really has: one that a
               file did not need opens nothing in a replay. */
            const keeping: RowKeeping =
                brought !== undefined && brought === passwordId ? { passwordId: brought } : {};
            let seq = logSequence;
            for (const row of journalRows([entry()], clock)) {
                seq = logCommand(row, resolved, row === clock ? {} : keeping);
            }
            /* Issue #268 — a new document: its first snapshot is pinned. */
            if (another) snap.pinNextSnapshot = true;
            /* Issue #85 — cadence snapshot, taken HERE (still inside this
               command's queue task, reply already posted) so its bytes
               describe exactly the state after `seq`: a command queued
               behind us cannot slip in between and get replayed twice.
               Issue #446 - at once after a command that brought a password:
               only a page that still knows it can replay that one. And when
               the document has one now, or none any more: what the log says of
               it until here goes. */
            if (
                snapshotDue(snap, seq, SNAPSHOT_EVERY) ||
                keeping.passwordId !== undefined ||
                otherRows
            ) {
                await takeSnapshot(seq);
            }
            armIdleSnapshot();
            if (trapAfterCommands !== null && !trapInside && --trapAfterCommands <= 0) {
                trapAfterCommands = null;
                await pendingLogWrites;
                /* Throws `RuntimeError: unreachable` → the catch below
                   flags `trap: true` and closes the worker. */
                engine.debug_force_trap();
            }
        }
        /* Issue #793 - the clock never moves on without a paint. */
        if (clock !== undefined) {
            const after = clockAfter(msg.cmd, evt.type, documentChanged);
            if (after === 'repaint') await repaintAllPages();
            if (after === 'restore' && clockBefore !== undefined) await dispatch(clockBefore);
        }
        /* Issue #1179 — the pages may show a picture without a bitmap now
           (an open, an insert, an undo, a scroll, a zoom). */
        if (startsNewDocument(msg.cmd) && evt.type !== 'ERROR') pictures.reset();
        pictures.look();
        /* §10 / Backlog #10: after a document mutation, broadcast an
           accessibility delta. The message carries no `id`, so EngineClient
           fans it out to subscribers — the mirror DOM reconciler patches only
           the paragraphs that changed.

           Issue #194 — "was this a mutation?" is the ENGINE's answer, not a
           hand-kept list of command types (that list drifted: styles, lists,
           header/footer + note edits, fields, sections, table properties,
           image moves, TOC… never refreshed the mirror). The engine moves
           `page_text_seq` once per command that changed the text on the
           page; comparing it to the last value we broadcast for also
           catches worker-internal dispatches (boot, render date) that
           restamped the document between client commands. */
        const pageSeq = engine.page_text_seq();
        if (pageSeq !== broadcastPageSeq) {
            broadcastPageSeq = pageSeq;
            await broadcastMirror();
            /* Bug-fix sprint after Phase 8b — every mutating command rendered
               the document but never emitted `Painted`, so the TS shell's
               `documentHeight` signal stuck at 0 and a multi-page document
               got vertically squashed into the original A4 CSS box. Synthesize
               a `Painted` side-channel here from the engine's cached last-
               render dimensions so the canvas grows when the paginator
               emits more pages. */
            broadcastPaintDims();
            broadcastGeometrySeq = engine.paint_geometry_seq();
            /* Issue #387 — the commented ranges moved with the edit. */
            broadcastPageMarks();
        } else {
            /* Issue #231 — `SET_ZOOM` / `SET_DEVICE_SCALE` (and, via
               `ExpandLayout`'s own `RequestPaint`, `EXPAND_LAYOUT`) repaint
               a fresh `page_tops` / `page_heights` / `document_height`
               WITHOUT mutating the document, so the `pageSeq` gate
               above never fires for them and the overlays + page geometry
               stayed stale until the next real edit. `paint_geometry_seq`
               is the engine's own "a repaint just happened" counter,
               independent of `page_text_seq` (see
               `Engine::paint_geometry_seq`); broadcast whenever it moved. */
            const geometrySeq = engine.paint_geometry_seq();
            if (geometrySeq !== broadcastGeometrySeq) {
                broadcastGeometrySeq = geometrySeq;
                /* `REQUEST_PAINT` / `EXPAND_LAYOUT` already answer with a
                   real `Painted` event, which `EngineClient.handle()` fans
                   out to every subscriber same as this synthetic one —
                   broadcasting again here would just be a redundant
                   re-render with identical numbers. */
                if (evt.type !== 'PAINTED') {
                    broadcastPaintDims();
                }
                /* Issue #1068 - a save shows its own date (SAVEDATE), and what
                   stands behind it on its line may have moved, the caret too.
                   Issue #1451 - and a selection that goes on behind the pages
                   shows on the new ones. */
                if (evt.type === 'DOCUMENT_SAVED' || engine.selection_goes_on()) {
                    broadcastSelection();
                }
                /* Issue #387 — a zoom / expand repaint moves every rect. */
                broadcastPageMarks();
                /* Issue #237 — the text is what it was, but footnotes that
                   count anew on each page have their numbers from the pages,
                   and more of them may be laid out now. */
                if (engine.mirror_is_behind()) await broadcastMirror();
            }
        }
        /* Issue #557 — a command that replaced the document without
           answering a SELECTION_CHANGED (OPEN_DOCUMENT answers
           DOCUMENT_LOADED) left the shell's caret / selection mirror on
           the PREVIOUS document's rects: broadcast the new document's
           selection (never a reveal), after its page geometry above. */
        if (startsNewDocument(msg.cmd) && evt.type !== 'ERROR' && evt.type !== 'SELECTION_CHANGED') {
            broadcastSelection();
        }
        /* Issue #763 - a face that arrived while the document is open gives
           text new advances, and the repaint that shows it moves no caret of
           its own: the drawn caret and selection would stay where the boxes
           ended. */
        if (facesChanged && evt.type === 'PAINTED') {
            facesChanged = false;
            broadcastSelection();
        }
        /* Sprint 10 — drain queued aria-live announcements (queued by
           the engine's mutation handlers via `Engine::announce`). Each
           one rides the subscribe path (no `id`) so the
           `Announcements.tsx` aria-live region narrates engine
           actions in dispatch order. */
        broadcastAnnouncements();
    } catch (e: unknown) {
        replyError(msg.id, e);
    }
}

/**
 * What reads differently since the last time, for the screen reader's copy of
 * the document. Issue #204 - a change that reads the same (a shading, the size
 * of a picture) sends nothing. The first words are looked at all the same: when
 * a password goes, they are to be noted again (`notePassword`).
 */
async function broadcastMirror(): Promise<void> {
    const delta = await dispatch({ type: 'REQUEST_ACCESSIBILITY_DELTA' });
    const patches = delta.type === 'ACCESSIBILITY_TREE_DELTA' ? delta.patches : undefined;
    if (patches?.length !== 0) self.postMessage({ evt: delta });
    if (patches) noteFirstWords(patches);
}

/**
 * Side-channel: post a synthetic `Painted` event built from the engine's
 * cached `last_paint_dims`. Called after every mutating command so the
 * TS shell's `documentHeight` signal stays in sync with the paginator's
 * actual page count.
 */
function broadcastPaintDims(): void {
    if (!engine) return;
    try {
        const dims = engine.paint_dims() as {
            document_height: number;
            page_count: number;
            /** Issue #1475 — how many the document has, where that is known. */
            total_pages?: number;
            estimated_document_height: number;
            is_full_layout: boolean;
            page_tops: number[];
            page_heights: number[];
            /** Issue #280 — per-page widths (device px). */
            page_widths: number[];
            image_count: number;
            page_margin_tops: number[];
            page_margin_bottoms: number[];
            page_content_tops: number[];
            page_content_bottoms: number[];
            band_drawings: BandDrawing[];
            layout_degraded: { reason: string; page: number | undefined }[];
            /** Issue #86 — real cost (ms) of the last actual paint, replayed
             *  here since this side-channel doesn't repaint. */
            paint_ms: number;
            /** Issue #194 — the engine's document-mutation counter. */
            mutation_seq: number;
        };
        self.postMessage({
            evt: {
                type: 'PAINTED',
                dirty: { x: 0, y: 0, w: 0, h: 0 },
                version: lastPaintVersion,
                paint_ms: dims.paint_ms,
                document_height: dims.document_height,
                page_count: dims.page_count,
                total_pages: dims.total_pages,
                is_full_layout: dims.is_full_layout,
                estimated_document_height: dims.estimated_document_height,
                page_tops: dims.page_tops,
                page_heights: dims.page_heights,
                /* Issue #280 — the page cards size from these; both
                Painted producers must carry them. */
                page_widths: dims.page_widths ?? [],
                image_count: dims.image_count,
                /* Phase 3 (#39) — the double-click header/footer zone
                gate reads per-page margins; BOTH Painted producers (the
                real paint and this synthetic side-channel) must carry
                them (the #44 image_count gate relearned this the hard
                way). */
                page_margin_tops: dims.page_margin_tops,
                page_margin_bottoms: dims.page_margin_bottoms,
                /* Issue #71 — effective body extents: the zone gate's
                truth once a band intrudes past its margin. */
                page_content_tops: dims.page_content_tops,
                page_content_bottoms: dims.page_content_bottoms,
                band_drawings: dims.band_drawings,
                /* Issue #87 — the last real paint's degradation notes
                ride the synthetic side-channel too, so a consumer never
                sees a degraded paint "heal" on the next mutation. */
                layout_degraded: dims.layout_degraded ?? [],
                /* Issue #194 — same counter the real paint carries. */
                mutation_seq: dims.mutation_seq,
            },
        });
    } catch (e: unknown) {
        console.warn('[worker] paint_dims broadcast failed', e);
    }
}

/**
 * Issue #387 — broadcast the engine's `Event::CommentHighlights` (per-line
 * rects of every commented range) on the subscribe path. The engine
 * answers `undefined` for a document without comments: nothing is posted
 * then, except one empty list right after the last comment went, so the
 * overlay clears.
 */
/** Issue #557 — post the engine's live selection as an id-less
 *  `SELECTION_CHANGED` (see the call site in `handleClientCommand`). */
function broadcastSelection(): void {
    if (!engine) return;
    try {
        const evt = engine.selection_event() as Event;
        /* Issue #1451 - it lays out down to the caret: that page goes first. */
        const geometrySeq = engine.paint_geometry_seq();
        if (geometrySeq !== broadcastGeometrySeq) {
            broadcastGeometrySeq = geometrySeq;
            broadcastPaintDims();
            broadcastPageMarks();
        }
        if (evt.type === 'SELECTION_CHANGED') self.postMessage({ evt });
    } catch (e) {
        console.warn('[worker] selection_event failed', e);
    }
}

function broadcastCommentHighlights(): void {
    if (!engine) return;
    try {
        const evt = engine.comment_highlights() as Event | null | undefined;
        if (evt === null) {
            /* Issue #1163 — every range is where it was posted last. */
            return;
        }
        if (evt) {
            self.postMessage({ evt });
            broadcastHadHighlights = true;
        } else if (broadcastHadHighlights) {
            const cleared: Event = { type: 'COMMENT_HIGHLIGHTS', highlights: [] };
            self.postMessage({ evt: cleared });
            broadcastHadHighlights = false;
        }
    } catch (e: unknown) {
        console.warn('[worker] comment_highlights broadcast failed', e);
    }
}

/** Issue #47 — post the bars beside changed lines (`Event::ChangeBars`), once
 *  more, empty, when the last one goes. */
function broadcastChangeBars(): void {
    if (!engine) return;
    try {
        const evt = engine.change_bars() as Event | undefined;
        if (evt) {
            self.postMessage({ evt });
        } else if (broadcastHadChangeBars) {
            const cleared: Event = { type: 'CHANGE_BARS', bars: [] };
            self.postMessage({ evt: cleared });
        }
        broadcastHadChangeBars = evt !== undefined;
    } catch (e: unknown) {
        console.warn('[worker] change_bars broadcast failed', e);
    }
}

/** What lies over the pages and moves with their text. */
function broadcastPageMarks(): void {
    broadcastCommentHighlights();
    broadcastChangeBars();
}

/** Issue #445 - what the engine says about the document's password. */
function passwordEvent(): Extract<Event, { type: 'DOCUMENT_PASSWORD' }> {
    return engine!.password_event();
}

/** Issue #445 - tell the page when a command changed whether the document has
 *  a password (ahead of its reply, like the faces). `brought`: the id of the one
 *  the command brought and the engine took. Answers whether the log's rows are
 *  written another way from here on (issue #446); the next snapshot is then
 *  alone in it. */
function notePassword(brought?: string): boolean {
    const evt = passwordEvent();
    passwordId = passwordIdNow(passwordId, evt.state, brought);
    if (evt.state === toldPassword) return false;
    const before = sealing().sealed;
    toldPassword = evt.state;
    self.postMessage({ evt });
    if (sealing().sealed === before) return false;
    /* The first words stand there as before. Without a password they are noted
       with the next change: these may be of the document before this one. */
    if (before === undefined && notedWords !== undefined) {
        noteWrite(wordsMark.write({ text: notedWords, ...sealing() }));
    }
    if (before === undefined && documentName !== undefined) noteName(documentName);
    notedWords = undefined;
    snap.aloneNextSnapshot = true;
    return true;
}

/** Issue #763 - a `LOAD_FONT` whose repaint has not run yet. */
let facesChanged = false;

/** Issue #858 - the face for formulas was asked for since a face last came. */
let mathFontAsked = false;

/** Issues #861 / #763 / #858 - tell the shell which faces the document needs:
 *  one for the characters no loaded face draws (`Event::MissingGlyphs`), one
 *  for its formulas (`MATH_FONT_WANTED`), each once per set of loaded faces.
 *  The characters come first: a document just opened is read for them, and
 *  that reading is what finds a formula on a page nobody has scrolled to. */
function broadcastWantedFaces(): void {
    if (!engine) return;
    try {
        /* Issue #1306 - and which ones it brings along. */
        const own = engine.drain_document_fonts() as Event | undefined;
        if (own) self.postMessage({ evt: own });
        const evt = engine.drain_missing_glyphs() as Event | undefined;
        if (evt) self.postMessage({ evt });
        if (engine.take_math_font_wanted() && !mathFontAsked) {
            mathFontAsked = true;
            self.postMessage({ evt: { type: 'MATH_FONT_WANTED' } satisfies Event });
        }
    } catch (e: unknown) {
        console.warn('[worker] the faces the document needs were not asked for', e);
    }
}

/**
 * Sprint 10 — drain every queued `Event::Announcement` from the engine
 * and broadcast each one through the subscribe path so the TS shell's
 * `Announcements.tsx` `aria-live` region narrates it. No-op when the
 * engine's queue is empty.
 */
function broadcastAnnouncements(): void {
    if (!engine) return;
    try {
        const drained = engine.drain_announcements() as Event[];
        for (const evt of drained) {
            self.postMessage({ evt });
        }
    } catch (e: unknown) {
        console.warn('[worker] drain_announcements failed', e);
    }
}

/** A step of the worker's own work, between two commands: the engine can die in
 *  it as well, and nobody waits for an answer that would say so. */
const ownTurn = <T,>(step: () => Promise<T>): Promise<T> =>
    enqueue(async () => {
        try {
            return await step();
        } catch (e: unknown) {
            if (engineDied(e)) reportDeath(undefined, String(e));
            throw e;
        }
    });

/* Issues #506 / #1179 - the pictures of the pages, decoded with the browser's
   own pipeline between the commands (see `media-decode.ts`). */
const pictureIo: PictureLoaderIo<ImageBitmap> = {
    turn: ownTurn,
    wanted: () => (engine?.wanted_pictures() ?? []) as WantedPicture[],
    file: ({ name, width, height }) =>
        engine?.picture_file(name, width, height) as PictureFile | undefined,
    register: ({ name, sign, width, height }, file, bitmap) => {
        const madeFor = file.width > 0 ? ([width, height] as const) : ([0, 0] as const);
        engine?.register_picture(name, sign, ...madeFor, bitmap);
    },
    paint: repaintAllPages,
    decode: ({ mime, bytes, width, height }) => {
        const blob = new Blob([bytes as BlobPart], { type: mime });
        if (width === 0) return createImageBitmap(blob);
        return createImageBitmap(blob, {
            resizeWidth: width,
            resizeHeight: height,
            resizeQuality: 'high',
        });
    },
    now: () => performance.now(),
    warn: (message, error) => console.warn(message, error),
};
const pictures = new PictureLoader(pictureIo);

/** Once the pages show the pictures of every command sent so far. */
const picturesPainted = (): Promise<void> => canvasRepaint.settled(() => pictures.settled());

/** For whoever reads the pixels of a page. */
async function inTurnBehindPictures(task: () => Promise<void>): Promise<void> {
    await picturesPainted();
    await enqueue(task);
}

/** A case of the harness holds the queue, and paints when it is done. */
async function decodeForCase(): Promise<void> {
    const loader = new PictureLoader({
        ...pictureIo,
        turn: async (step) => step(),
        paint: async () => undefined,
    });
    loader.look();
    await loader.settled();
}

/** Issue #388 - persist a change of the document's clean state. */
function noteCleanMark(next: CleanMark): void {
    const { clean } = cleanMark;
    cleanMark = next;
    if (next.clean === clean) return;
    noteWrite(cleanMarker.write(next.clean));
}

const cleanMarker = latestMark(inLog(writeCleanMarker));
/* Issue #446 - the document's own: as secret as it was then, or is by now. */
const wordsMark = latestMark(({ text, ...then }: Pick<RowKeeping, 'sealed'> & { text: string }) =>
    inLog(writeFirstWords)(text, { ...then, ...sealing() }),
);

/** A mark on its way to the log. One that does not arrive is written again with
 *  the next, or when the log works again (`writeMarks`). */
function noteWrite(mark: Promise<void>): void {
    const write = mark.catch((e: unknown) =>
        console.warn('[worker] a mark of the session is not in the log', e),
    );
    pendingLogWrites = pendingLogWrites.then(() => write);
}

function writeMarks(): void {
    noteWrite(cleanMarker.again());
    noteWrite(wordsMark.again());
    noteWrite(nameMark.again());
}

/* Issue #1258 - its name is the page's: a page that brings the document back
   knows neither it nor its file. */
const nameMark = latestMark(
    ({ name, ...then }: Pick<RowKeeping, 'sealed'> & { name: string | undefined }) =>
        inLog(writeDocumentName)(name, { ...then, ...sealing() }),
);
let documentName: string | undefined;

function noteName(name: string | undefined): void {
    if (name === undefined && documentName === undefined) return;
    documentName = name;
    noteWrite(nameMark.write({ name, ...sealing() }));
}

/* Issue #1156 - by its first words the recovery bar names this document, should
   the page go away without a save. */
const firstWords = new FirstWords();
let notedWords: string | undefined;

function noteFirstWords(patches: readonly A11yPatch[]): void {
    const words = firstWords.apply(patches);
    if (words === notedWords) return;
    /* Its password went: the name was not to be read until now. */
    if (notedWords === undefined && documentName !== undefined) noteName(documentName);
    notedWords = words;
    noteWrite(wordsMark.write({ text: words, ...sealing() }));
}

/**
 * Append a command to the durable log without blocking the RPC response.
 * `logSequence` increments synchronously so sequence order is preserved even
 * though the IndexedDB writes settle asynchronously. Returns the row's seq.
 */
function logCommand(cmd: Command, resolved: boolean, keeping: RowKeeping): number {
    /* Issue #345 / #708 — `cmd` is already the journal form
       (`journalEntry`: secrets stripped, layout-resolved moves resolved). */
    const seq = ++logSequence;
    writeRow({ seq, cmd, ...keeping }, resolved);
    return seq;
}

/** Issue #98 — a row in the storage is one the page need not keep. Issue #446 —
 *  one that had to wait is as secret as the document is now. */
async function storeRow({ seq, cmd, ...keeping }: LoggedCommand): Promise<void> {
    await inLog(appendCommand)(seq, cmd, { ...keeping, ...sealing() });
    ledger.written(seq);
}

function writeRow(asked: LoggedCommand, resolved = false): void {
    const row = { ...asked, ...sealing() };
    ledger.add(row, resolved);
    const write = storeRow(row).then(
        () => journal.noteWriteOk(),
        (e: unknown) => {
            console.warn('[worker] event-log append failed', e);
            journal.noteWriteFailed(row.seq, row, e);
        },
    );
    pendingLogWrites = pendingLogWrites.then(() => write);
}

/**
 * Issue #85 — take an engine snapshot at log position `seq` and persist it
 * (`persistSnapshot` prunes to the newest 3 and drops the command rows
 * they make unreachable). Issue #212 — the snapshot is DETACHED: an
 * opened `.docx`'s source package rides beside it only when the log
 * does not hold it yet. Runs on the serial queue with no command in
 * flight — callers are either a command task after its reply, or the
 * queued idle task — so the bytes describe exactly the state after
 * command `seq` and recovery's replay tail starts at `seq + 1`. The
 * `SNAPSHOT` dispatch (≈ one document serialization) is the only
 * synchronous cost; the IndexedDB write settles off the critical path.
 */
async function takeSnapshot(seq: number): Promise<void> {
    /* Issue #446 - this one takes out what was stored before the document got its
       password. If it does not land, that is encrypted where it is. */
    const hides = snap.aloneNextSnapshot && sealing().sealed === true;
    await takeSnapshotFlow(seq, snap, {
        hasEngine: () => engine !== null,
        composing: () => engine?.composing() === true,
        engineSnapshot: (at, known) =>
            dispatch({
                type: 'SNAPSHOT',
                seq: at,
                detach_package: true,
                detach_parts: true,
                ...(known !== undefined ? { known_package_hash: known } : {}),
            }),
        partToStore,
        persist: async (at, bytes, pkg, opts) => {
            await inLog(persistSnapshot)(at, bytes, pkg, {
                ...opts,
                ...sealing(),
                ...(passwordId === undefined ? {} : { passwordId }),
            });
            ledger.covered(at);
        },
        retry: {
            noteOk: () => snapshotRetry.noteOk(),
            noteFailed: (reason) => {
                snapshotRetry.noteFailed(reason);
                if (!hides) return;
                void inLog(sealStored)().catch((e: unknown) => {
                    console.warn('[worker] the older rows could not be encrypted', e);
                });
            },
        },
        track: (write) => {
            pendingLogWrites = pendingLogWrites.then(() => write);
        },
        warn: (m, d) => console.warn(m, d),
    });
}

/** Issue #390 - broadcast the event log's health as a typed
 *  `Event::CheckpointState` (id-less, unsolicited, like the a11y delta).
 *  Every event with `failures > 0` reports exactly one failed attempt. */
function postCheckpointState(failures: number): void {
    if (failures === 0) writeMarks();
    self.postMessage({
        evt: buildCheckpointState({
            snapshotWarned: snapshotRetry.warned,
            journalExhausted: journal.exhausted,
            failures,
            lastError: lastCheckpointError,
        }) satisfies Event,
    });
}

function partToStore(stored: string[]): Required<SnapshotPackage> | undefined {
    const part = engine?.part_to_store(stored) as { name: string; bytes: Uint8Array } | undefined;
    return part && { hash: part.name, bytes: part.bytes };
}

let storingParts: Promise<void> | undefined;

/** Issue #1150 — what the next snapshot will name goes to the log first, a photo
 *  in a turn of its own: nobody who types on waits for fifty of them. */
function partsStored(): Promise<void> {
    storingParts ??= storeParts()
        .catch((e: unknown) => console.warn('[worker] a picture is not in the log yet', e))
        .finally(() => {
            storingParts = undefined;
        });
    return storingParts;
}

async function storeParts(): Promise<void> {
    for (;;) {
        /* The snapshot that takes everything older out brings its own. */
        const part = await ownTurn(async () =>
            snap.aloneNextSnapshot ? undefined : partToStore([...snap.storedParts]),
        );
        if (part === undefined) return;
        await inLog(storePart)(part, sealing());
        snap.storedParts.add(part.hash);
    }
}

/** Issue #85 — (re)arm the idle snapshot timer after a logged command. */
function armIdleSnapshot(): void {
    if (idleSnapshotTimer !== undefined) clearTimeout(idleSnapshotTimer);
    idleSnapshotTimer = setTimeout(() => {
        idleSnapshotTimer = undefined;
        /* Read `logSequence` INSIDE the queued task: commands already
           queued ahead of it advance the sequence before it runs, and the
           snapshot must be stamped with the position it really captures. */
        void partsStored().then(() => enqueue(() => takeSnapshot(logSequence)));
    }, SNAPSHOT_IDLE_MS);
}

self.onmessage = (ev: MessageEvent<Msg>): void => {
    const msg = ev.data;

    /* Phase 2 §7: a bare command request — `{ id, cmd }` — has no `type`. */
    if (!('type' in msg)) {
        void enqueue(() => handleClientCommand(msg));
        return;
    }

    /* Phase 8a — `GET_COMMENTS`: side-channel call into the engine's
       `comments_snapshot()` wasm method. Not a `Command` (the snapshot
       is read-only document metadata, not an event-log mutation).
       Issue #51 — routed through the serial queue: even a `&self` wasm
       call aliases the engine while an in-flight `&mut self` dispatch
       future is parked at an await, and wasm-bindgen panics with
       "recursive use of an object". */
    /* Issue #96 — DEV-only paint probe (test hook). Headless Chrome never
       composites a transferred placeholder `<canvas>` for the full app,
       so a main-thread `drawImage` readback cannot tell a painted page
       from a blank one there. Read the pixels where they actually land —
       the OffscreenCanvas surfaces this worker was handed — and count
       OPAQUE non-white ink per page (an unpainted surface is transparent
       black; alpha > 200 keeps it from counting as ink). `-1` = the
       surface has no 2d context (Vello page 0) or is not registered. */
    if (msg.type === 'PROBE_PAGE_INK') {
        void inTurnBehindPictures(async () => {
            if (!import.meta.env.DEV) {
                self.postMessage({ id: msg.id, ok: false, error: 'PROBE_PAGE_INK is dev-only' });
                return;
            }
            const ink: Record<number, number> = {};
            for (const [idx, surface] of pageSurfaces) {
                ink[idx] = countOpaqueInk(surface);
            }
            self.postMessage({ id: msg.id, ok: true, ink });
        });
        return;
    }

    if (msg.type === 'PROBE_PAGE_PIXELS') {
        void inTurnBehindPictures(async () => {
            if (!import.meta.env.DEV) {
                self.postMessage({ id: msg.id, ok: false, error: 'PROBE_PAGE_PIXELS is dev-only' });
                return;
            }
            const surface = pageSurfaces.get(msg.page);
            if (!surface) {
                self.postMessage({ id: msg.id, ok: false, error: `no page surface ${msg.page}` });
                return;
            }
            self.postMessage({ id: msg.id, ok: true, pixels: readPixels(surface, msg.points) });
        });
        return;
    }

    if (msg.type === 'PICTURES_PAINTED') {
        void picturesPainted().then(() => self.postMessage({ id: msg.id, ok: true }));
        return;
    }

    /* Issue #1458 - a canvas that is given a size, be it the one it has, gets a new
       store, and that one is blank: its page is painted again. */
    if (msg.type === 'RESHOW_PAGES') {
        void enqueue(async () => {
            for (const [idx, surface] of pageSurfaces) {
                /* `false`: a surface of the GPU, which has no such store. */
                if (!engine?.forget_canvas_memo(idx)) continue;
                const { width } = surface;
                surface.width = width;
            }
            canvasRepaint.ask();
            self.postMessage({ id: msg.id, ok: true });
        });
        return;
    }

    if (msg.type === 'FORCE_CONTEXT_LOSS') {
        void enqueue(async () => {
            if (!devHooks) {
                self.postMessage({
                    id: msg.id,
                    ok: false,
                    error: 'FORCE_CONTEXT_LOSS is a dev-hooks capability',
                });
                return;
            }
            const surface = pageSurfaces.get(msg.idx);
            if (!surface) {
                self.postMessage({ id: msg.id, ok: false, error: `no page surface ${msg.idx}` });
                return;
            }
            for (const type of forcedEvents(msg.phase)) {
                if (type === 'contextlost') {
                    /* A restored context is blank: show that. */
                    const ctx = surface.getContext('2d') as OffscreenCanvasRenderingContext2D | null;
                    if (ctx) {
                        ctx.save();
                        ctx.setTransform(1, 0, 0, 1, 0, 0);
                        ctx.clearRect(0, 0, surface.width, surface.height);
                        ctx.restore();
                    }
                }
                surface.dispatchEvent(new globalThis.Event(type));
            }
            self.postMessage({ id: msg.id, ok: true, mode: canvasContext.mode() });
        });
        return;
    }

    if (msg.type === 'GET_COMMENTS') {
        void enqueue(async () => {
            if (!engine) {
                self.postMessage({ id: msg.id, ok: false, error: 'engine not initialized' });
                return;
            }
            try {
                const snapshot = engine.comments_snapshot();
                self.postMessage({ id: msg.id, ok: true, comments: snapshot });
            } catch (e: unknown) {
                replyError(msg.id, e);
            }
        });
        return;
    }

    /* Phase 6c — multi-canvas registration. Engine's `set_page_canvas`
       transfers the OffscreenCanvas to a per-page slot; the next paint
       fills it.

       Issue #51 — two hardening moves over the original shape:
       1. The registration AND its follow-up repaint ride the serial
          queue (the old `void dispatch(...)` bypassed it — overlapping
          an in-flight command triggers wasm-bindgen's "recursive use
          of an object" panic, and a catch-less rejection wedged the
          worker silently).
       2. The repaint is COALESCED: opening a multi-page document
          mounts one canvas per page, and one full repaint per
          registration was O(pages²) page paints. A macrotask-deferred
          flag folds each registration burst into a single repaint. */
    if (msg.type === 'REGISTER_PAGE_CANVAS') {
        void enqueue(async () => {
            if (!engine) {
                self.postMessage({ id: msg.id, ok: false, error: 'engine not initialized' });
                return;
            }
            try {
                /* Issue #96 — a respawned worker receives registrations for
                   pages its restored layout already knows (the shell
                   remounts every page canvas after a trap): the slot is
                   simply (re)filled with the fresh surface. */
                engine.set_page_canvas(msg.idx, msg.canvas);
                pageSurfaces.set(msg.idx, msg.canvas);
                watchSurface(msg.idx, msg.canvas);
                self.postMessage({ id: msg.id, ok: true });
            } catch (e: unknown) {
                replyError(msg.id, e);
                return;
            }
            canvasRepaint.ask();
        });
        return;
    }

    /* Issue #922 — queued behind the registration it takes back. A surface
       without a size holds no pixels, whenever it is collected. */
    if (msg.type === 'RELEASE_PAGE_CANVAS') {
        void enqueue(async () => {
            const surface = pageSurfaces.get(msg.idx);
            canvasContext.unwatch(msg.idx);
            pageSurfaces.delete(msg.idx);
            engine?.release_page_canvas(msg.idx);
            if (surface) {
                surface.width = 0;
                surface.height = 0;
            }
            self.postMessage({ id: msg.id, ok: true });
        });
        return;
    }

    if (msg.type === 'FORGET_PAGES') {
        void enqueue(async () => {
            for (let idx = msg.first; idx <= msg.last; idx++) engine?.forget_canvas_memo(idx);
            self.postMessage({ id: msg.id, ok: true });
        });
        return;
    }

    /* Phase 8b — revisions side-channel mirror of `GET_COMMENTS`;
       queued for the same aliasing reason. */
    if (msg.type === 'GET_REVISIONS') {
        void enqueue(async () => {
            if (!engine) {
                self.postMessage({ id: msg.id, ok: false, error: 'engine not initialized' });
                return;
            }
            try {
                const snapshot = engine.revisions_snapshot();
                self.postMessage({ id: msg.id, ok: true, revisions: snapshot });
            } catch (e: unknown) {
                replyError(msg.id, e);
            }
        });
        return;
    }

    /* Issue #895 - queued: an edit sent before the file was done is folded
       before it, so a file that is older than the document cleans nothing. */
    if (msg.type === 'SAVE_WRITTEN') {
        void enqueue(async () => {
            noteCleanMark(foldWritten(cleanMark, msg.save));
            self.postMessage({ id: msg.id, ok: true });
        });
        return;
    }

    /* Issue #1258 - queued: behind the command that brought the document. */
    if (msg.type === 'DOCUMENT_NAMED') {
        void enqueue(async () => {
            noteName(msg.name);
            self.postMessage({ id: msg.id, ok: true });
        });
        return;
    }

    /* Issue #837 - the pictures are taken in their turn, from the document they
       were copied from; writing them holds nobody up. */
    if (msg.type === 'KEEP_PICTURES') {
        void enqueue(async () => {
            try {
                /* Issue #446 - none of a document with a password: every tab could
                   read them, also once this one is closed. */
                const names = sealing().sealed ? [] : msg.pictures;
                const media = names.length > 0 ? engine?.media_entries() : [];
                const kept = picturesOf(names, (media ?? []) as MediaEntry[]);
                ownCopy = kept.length > 0 ? msg.copy : undefined;
                copyWrites = copyWrites
                    .then(() =>
                        kept.length > 0 ? keepCopy(msg.copy, msg.at, kept) : forgetCopies(msg.at),
                    )
                    .catch((e: unknown) => {
                        console.warn('[clipboard] the pictures of the copy are not kept', e);
                    })
                    .then(() => self.postMessage({ id: msg.id, ok: true }));
            } catch (e: unknown) {
                replyError(msg.id, e);
            }
        });
        return;
    }

    /* Issue #806 - it needs the engine's files, not its document. */
    if (msg.type === 'RTF_PICTURES') {
        void enqueue(async () => {
            try {
                const pictures = readPictures(new RtfPictureReader(), msg.rtf, msg.html);
                const bytes = pictures.map((p) => p.bytes.buffer as ArrayBuffer);
                self.postMessage({ id: msg.id, ok: true, pictures }, bytes);
            } catch (e: unknown) {
                replyError(msg.id, e);
            }
        });
        return;
    }

    /* Issue #1022 - queued, so the copy holds every command sent before. */
    if (msg.type === 'SET_ASIDE') {
        void enqueue(async () => {
            try {
                await logAnswers();
                /* As for a retirement: what is still on its way to the log. */
                await within(SESSION_MS, 'the event log', pendingLogWrites);
                if (journal.size > 0) await journal.drain();
                const copy = archiveLog(undefined, { replaced: true });
                const aside = await within(SESSION_MS, 'the copy of the session', copy);
                self.postMessage({ id: msg.id, ok: true, aside });
            } catch (e: unknown) {
                replyError(msg.id, e);
            }
        });
        return;
    }

    if (msg.type === 'INIT') {
        /* `documentId` distinguishes the EngineClient INIT from the Phase 1
           harness INIT (which carries `testCase`). */
        if ('documentId' in msg) {
            void enqueue(() => handleClientInit(msg));
        } else {
            enqueue(() => handleInit(msg)).catch((e: unknown) => {
                const error = e instanceof Error ? e.message : String(e);
                self.postMessage({ type: 'ERROR', error });
            });
        }
        return;
    }

    if (msg.type === 'RECOVER') {
        void enqueue(() => handleClientRecover(msg));
        return;
    }

    /* Issue #270 — planned retirement. Queued: every command posted
       before it is applied (and logged) first; nothing posted after it
       runs — the worker closes inside this task, and the client settles
       those requests itself. */
    if (msg.type === 'RETIRE') {
        void enqueue(async () => {
            if (idleSnapshotTimer !== undefined) {
                clearTimeout(idleSnapshotTimer);
                idleSnapshotTimer = undefined;
            }
            trapAfterCommands = null;
            snapshotRetry.cancel();
            /* The respawned generation replays from here: snapshot the
               log head so its tail is empty (the commands are logged
               regardless — recovery would replay them without it). */
            if (engine && logSequence > snap.lastSnapshotAt) {
                await takeSnapshot(logSequence);
            }
            /* Every event-log write issued so far has landed (or failed
               and been accounted for) before the worker goes away. */
            await pendingLogWrites;
            /* Issue #390 - one last attempt at rows still waiting for a
               retry, so a planned restart does not leave a gap the store
               would have accepted by now. */
            if (journal.size > 0) await journal.drain();
            if (msg.keepUnlogged && journal.size > 0) {
                armIdleSnapshot();
                const error = 'the event log did not take every edit';
                self.postMessage({ id: msg.id, ok: false, unlogged: true, error });
                return;
            }
            self.postMessage({ id: msg.id, ok: true, ...ledger.news() });
            self.close();
        });
        return;
    }

    /* Issue #85 — fault injection. Not queued: arming must take effect
       before the commands posted right after it. */
    if (msg.type === 'ARM_TRAP') {
        trapAfterCommands = Math.max(1, Math.floor(msg.after_commands));
        trapInside = msg.inside === true;
        self.postMessage({ id: msg.id, ok: true });
        return;
    }

    if (msg.type === 'COMMAND') {
        void enqueue(() => handleCommand(msg));
    }
};
