/* Phase 5 D5.7 — UI telemetry collector, Issue #86 real transport.
 *
 * Subscribes to the engine event stream, accumulates paint / error / font /
 * stats / crash / doc-open samples, and flushes a batch every 60 s (and
 * immediately on a forced crash, plus once more on `visibilitychange` so a
 * batch survives a tab close). The transport is pluggable: `ConsoleTransport`
 * (dev default — no endpoint configured means no network call) or
 * `BeaconTransport` (`navigator.sendBeacon`, batched + retried).
 *
 * Telemetry is opt-in only — see `TelemetryOptions.enabled`. When disabled,
 * NOTHING is collected and NOTHING is sent: the event subscriber and the
 * dispatch-wrapper both no-op, and `flush()` drops any samples still
 * buffered from before the flag flipped off.
 *
 * The batch shape mirrors the canonical Rust schema in
 * `crates/bridge/src/telemetry.rs`. No PII, no document content: `doc_id` is
 * an opaque per-session id; the crash sample's `recent_commands` carries only
 * dispatched `Command.type` tags (e.g. `"INSERT_TEXT"`), never a command's
 * payload (which, for `InsertText`, IS document content). */
import { errorCommand } from '@nge/core';
import type { Command, ErrorKind, Event, ExportNoteKind } from '../engine/types';
import { readWarningCounts, type ReadWarningCount } from './read-warning-counts';
import { saveNoteCounts, type SaveNoteCount } from './save-note-counts';
import { layoutCachesSample, type LayoutCachesSample } from './layout-cache-sample';
import { installDevHook } from '../dev-hooks';

type ErrorCode =
    | 'ENGINE_TRAP'
    | 'DOCUMENT_PARSE'
    | 'FONT_LOAD'
    | 'RPC'
    | 'CHECKPOINT_FAILED'
    | 'JOURNAL_FAILED'
    | 'CANVAS_CONTEXT_LOST'
    | 'UNKNOWN';
/** Issue #461 - every `bridge::ErrorKind` is either folded into the `ERROR`
 *  sample's `kind` ('sampled') or deliberately left out ('not-sampled').
 *  `Record<ErrorKind, ...>` makes `tsc` fail on a new kind; `tools/parity`
 *  is the Rust-side floor (same pattern as `ERROR_KIND_PRESENTATION`).
 *  Every kind is sampled today: a refusal rate per kind is the point. */
export const ERROR_KIND_SAMPLING: Record<ErrorKind, 'sampled' | 'not-sampled'> = {
    PackageTooLarge: 'sampled',
    TrackedDeletionRefused: 'sampled',
    CannotTrackChange: 'sampled',
    OriginalView: 'sampled',
    EncryptedDocument: 'sampled',
    Protected: 'sampled',
    WrongPassword: 'sampled',
    NoSelection: 'sampled',
    NotInParagraph: 'sampled',
    InStory: 'sampled',
    InTableCell: 'sampled',
    NoFieldAtCaret: 'sampled',
    NoSuchTarget: 'sampled',
    NotInHeaderFooter: 'sampled',
    UnsupportedHere: 'sampled',
    OutOfRange: 'sampled',
    EmptyInput: 'sampled',
    NestingTooDeep: 'sampled',
    NotReady: 'sampled',
    Unimplemented: 'sampled',
    Internal: 'sampled',
    InvalidDocument: 'sampled',
    DocumentUnreadable: 'sampled',
    InvalidArgument: 'sampled',
    ControlContentLocked: 'sampled',
    ControlLocked: 'sampled',
    ControlNotTypable: 'sampled',
    FormFieldFull: 'sampled',
    EquationReadOnly: 'sampled',
    PicturesTooLarge: 'sampled',
    StyleNameTaken: 'sampled',
    StyleNameInvalid: 'sampled',
};
type RecoveryOutcome = 'RECOVERED' | 'FAILED' | 'PENDING';
/** Mirror of `bridge::RendererDowngrade` (issue #99). */
interface RendererDowngrade {
    from: string;
    to: string;
    reason: 'CRASH_LOOP';
    consecutive_traps: number;
}
/** Mirror of `bridge::RecoveryFlags` (issue #315; the two counts of #98 are not
 *  in there yet): what the recovery a trap triggered had to give up — booleans
 *  + counts, no content. */
interface RecoveryFlags {
    snapshot_restored: boolean;
    pinned_base: boolean;
    tail_dropped: boolean;
    package_lost: boolean;
    log_truncated: boolean;
    snapshot_fallbacks: number;
    package_fallbacks: number;
    /** Issue #427 - journal rows that never landed (#390). */
    journal_gap: number;
    /** Issue #98 - commands run again, and changes that are gone. */
    replayed_commands: number;
    lost_commands: number;
}
/** Issue #315 — the recovery-report fields the CRASH sample reads (a
 *  structural subset of `EngineClient`'s `RecoveryInfo` and of
 *  `@nge/core`'s `RecoveryReport`). */
export interface TelemetryRecoveryReport {
    restored: boolean;
    pinnedBase: boolean;
    tailDropped: boolean;
    packageLost: boolean;
    logTruncated: boolean;
    snapshotFallbacks: number;
    packageFallbacks: number;
    /** Issue #390 - absent = 0. */
    journalGap?: number;
    appliedCommands: number;
    /** Issue #98 - absent = 0. */
    lostCommands?: number;
    rendererDowngrade: RendererDowngrade | undefined;
}

function recoveryFlags(r: TelemetryRecoveryReport): RecoveryFlags {
    return {
        snapshot_restored: r.restored,
        pinned_base: r.pinnedBase,
        tail_dropped: r.tailDropped,
        package_lost: r.packageLost,
        log_truncated: r.logTruncated,
        snapshot_fallbacks: r.snapshotFallbacks,
        package_fallbacks: r.packageFallbacks,
        journal_gap: r.journalGap ?? 0,
        replayed_commands: r.appliedCommands,
        lost_commands: r.lostCommands ?? 0,
    };
}

type TelemetryKind =
    | {
          type: 'PAINT_TIMING';
          p50: number;
          p95: number;
          p99: number;
          /** Issue #500 - the engine's layout caches (bytes, entries, hit
           *  ratio) as of this batch's stats read; omitted when the engine
           *  did not answer, like the Rust `skip_serializing_if`. */
          layout_caches?: LayoutCachesSample;
      }
    | { type: 'COMMAND_TIMING'; kind: string; p50: number; p95: number }
    | {
          type: 'ENGINE_STATS';
          wasm_heap_bytes: number;
          document_tree_bytes: number;
          glyph_cache_entries: number;
          undo_stack_depth: number;
          fonts_resident: number;
          last_paint_ms: number;
          last_command_ms: number;
      }
    | {
          type: 'ERROR';
          code: ErrorCode;
          recoverable: boolean;
          kind?: ErrorKind;
          command?: string;
      }
    | { type: 'FONT_FALLBACK'; script: string; requested: string; fallback: string }
    /* Issue #87 — one sample per `Painted.layout_degraded` note. */
    | { type: 'LAYOUT_DEGRADED'; reason: string; page: number | undefined }
    | {
          type: 'CRASH';
          trap_message: string;
          recent_commands: string[];
          recovery_outcome: RecoveryOutcome;
          /** Issue #99 — present when the recovery this trap triggered was
           *  forced off Vello after a crash loop (omitted otherwise, like
           *  the Rust `skip_serializing_if`). */
          renderer_downgrade?: RendererDowngrade;
          /** Issue #315 — present on a `RECOVERED` sample when the client
           *  reports its recovery outcome (omitted otherwise, like the
           *  Rust `skip_serializing_if`). */
          recovery?: RecoveryFlags;
      }
    | {
          type: 'DOC_OPEN';
          size_bytes: number;
          page_count: number;
          open_ms: number;
          backend: string;
          /** Issue #329 — how many (family, slot) font substitutions the
           *  opened document's layout makes (`DOCUMENT_LOADED.substituted`);
           *  a count, never the family names. Omitted when none, like the
           *  Rust `skip_serializing_if`. */
          font_substitutions?: number;
          /** Issue #406 — per-kind reader-warning counts of a degraded open
           *  (kinds ascending, like the Rust `read_warning_counts`); omitted
           *  on a clean open, like the Rust `skip_serializing_if`. Codes and
           *  counts only — never a warning's detail. */
          read_warnings?: ReadWarningCount[];
      }
    /* Issue #485 - a save that carried write notes (a REPAIRED file): per-kind
       counts (kinds ascending, like the Rust `save_note_counts`) and the
       saved file's byte length. Only degraded saves sample. */
    | { type: 'DOC_SAVE'; size_bytes: number; save_notes: SaveNoteCount[] }
    /* Issue #190 - a PDF export or a print that left something out of the
       PDF: one count per kind (the engine sends each kind once), never a
       format name. A complete export samples nothing. */
    | {
          type: 'DOC_EXPORT';
          size_bytes: number;
          pages: number;
          export_notes: { kind: ExportNoteKind; count: number }[];
      };

interface TelemetryEvent {
    doc_id: string;
    kind: TelemetryKind;
    timestamp_ms: number;
}

interface TelemetryBatch {
    events: TelemetryEvent[];
    sent_at_ms: number;
}

/** Duck-typed subset of `EngineClient` telemetry actually needs — matches
 *  both the concrete `EngineClient` (`ts/src/engine/engine-client.ts`) and
 *  `@nge/core`'s `EngineHandle`, so either can drive this pipeline. */
export interface TelemetryClient {
    dispatch(cmd: Command, transfer?: Transferable[]): Promise<Event>;
    subscribe(fn: (e: Event) => void): () => void;
    readonly renderer: string;
    /** Issue #315 — optional: completed-recovery feed (fires after the
     *  client folded the worker reply into its report). Without it the
     *  CRASH sample settles on the bare `RECOVERED` event, flag-less. */
    onRecovery?(fn: (report: TelemetryRecoveryReport) => void): () => void;
    /** Issue #333 - optional: fires once per failed event-log snapshot
     *  write; the collector counts each as an `ERROR / CHECKPOINT_FAILED`
     *  sample (no document content, only the fact). */
    onCheckpointFailure?(fn: (failures: number) => void): () => void;
}

const FLUSH_INTERVAL_MS = 60_000;
/** Bounded breadcrumb trail for `CRASH.recent_commands` — enough to
 *  reconstruct what led to a trap without unbounded growth. Every
 *  dispatched command's `type` tag lands here, including internal polling
 *  (`REQUEST_STATS`) — that's still zero PII, just occasionally low signal. */
const MAX_RECENT_COMMANDS = 20;
/** How long to wait for `Event::Recovered` after a trap before a `CRASH`
 *  sample's `recovery_outcome` gives up and reports `FAILED`. */
const RECOVERY_TIMEOUT_MS = 8_000;
/** How long a `DOC_OPEN` sample waits for the confirming `PAINTED` broadcast
 *  that carries `page_count` before giving up on the correlation. */
const DOC_OPEN_CORRELATION_MS = 5_000;

function percentile(samples: number[], p: number): number {
    if (!samples.length) return 0;
    const sorted = [...samples].sort((a, b) => a - b);
    const rank = Math.ceil((p / 100) * sorted.length) - 1;
    return sorted[Math.min(sorted.length - 1, Math.max(0, rank))]!;
}

/** Pluggable sink for a finished `TelemetryBatch`. */
export interface TelemetryTransport {
    send(batch: TelemetryBatch): void | Promise<void>;
    /** Optional: re-attempt anything the transport couldn't send the first
     *  time (e.g. the browser's `sendBeacon` queue was momentarily full).
     *  Called on `visibilitychange` in addition to the normal flush. */
    retry?(): void;
}

/** Dev-safe default: no network call, ever. Used when no `endpoint` and no
 *  explicit `transport` is configured — opting in locally during dev never
 *  fires a real request by accident. */
export class ConsoleTransport implements TelemetryTransport {
    send(batch: TelemetryBatch): void {
        console.log(`[telemetry] batch (console transport, ${batch.events.length} events):`, JSON.stringify(batch));
    }
}

/** Production default once an `endpoint` is configured. `navigator.sendBeacon`
 *  queues the request and survives page unload — the reason beacons exist —
 *  but the browser caps the number of in-flight beacons per origin, so a
 *  rejected `sendBeacon` call keeps its batch queued for the next `send` or
 *  `retry()` instead of dropping it. */
export class BeaconTransport implements TelemetryTransport {
    private queue: TelemetryBatch[] = [];

    constructor(private endpoint: string) {}

    send(batch: TelemetryBatch): void {
        this.queue.push(batch);
        this.retry();
    }

    retry(): void {
        if (typeof navigator === 'undefined' || typeof navigator.sendBeacon !== 'function') {
            /* No `sendBeacon` in this environment (non-browser test runner,
               or a very old browser) — nothing else can carry a batch past
               page unload, so drop rather than buffer forever. */
            this.queue.length = 0;
            return;
        }
        while (this.queue.length) {
            const batch = this.queue[0]!;
            const body = new Blob([JSON.stringify(batch)], { type: 'application/json' });
            const accepted = navigator.sendBeacon(this.endpoint, body);
            if (!accepted) break; // browser's beacon queue is full — retry later
            this.queue.shift();
        }
    }
}

export interface TelemetryOptions {
    /** Reactive opt-in flag, checked on every event and every flush tick —
     *  a toggle takes effect within one flush cycle, no pipeline restart
     *  needed. Defaults to permanently disabled: telemetry is opt-in only
     *  (Issue #86). When `false`, nothing is collected and nothing is sent. */
    enabled?: () => boolean;
    /** Collector URL for the default `BeaconTransport`. With no endpoint and
     *  no explicit `transport`, samples fall back to `ConsoleTransport`.
     *  Typed `| undefined` (not just optional) so a caller can forward an
     *  already-optional value — e.g. a `URLSearchParams` lookup — without
     *  fighting `exactOptionalPropertyTypes`. */
    endpoint?: string | undefined;
    transport?: TelemetryTransport;
}

/**
 * Start the telemetry pipeline. Returns a teardown that stops the flush
 * timer, the `visibilitychange` listener, and the event subscription, and
 * restores the client's original `dispatch`. Exposes
 * `window.__telemetryFlush()` to force a flush without waiting for the
 * interval (debug + e2e hook).
 */
export function startTelemetry(client: TelemetryClient, options: TelemetryOptions = {}): () => void {
    const isEnabled = options.enabled ?? ((): boolean => false);
    const transport: TelemetryTransport =
        options.transport ?? (options.endpoint ? new BeaconTransport(options.endpoint) : new ConsoleTransport());

    /* Opaque per-session identifier — never PII, never a document title. */
    const docId = `anon-${Math.random().toString(36).slice(2, 10)}`;
    const paintSamples: number[] = [];
    const pending: TelemetryEvent[] = [];
    /* Issue #87 — the synthetic paint side-channel replays the last real
       paint's degradation notes verbatim; sample a note set once. */
    let lastDegradedKey = '[]';
    /* Issue #390 - one JOURNAL_FAILED sample per exhausted-journal run. */
    let journalFailedReported = false;
    /* Issue #502 - `Event::CanvasContext.losses` already sampled. */
    let canvasLossesReported = 0;
    const recentCommands: string[] = [];
    let pendingDocOpen: {
        sizeBytes: number;
        openMs: number;
        deadlineMs: number;
        substitutions: number;
        readWarnings: ReadWarningCount[];
    } | null = null;

    const sample = (kind: TelemetryKind): TelemetryEvent => ({
        doc_id: docId,
        kind,
        timestamp_ms: performance.now(),
    });

    const queueAndFlush = (kind: TelemetryKind): void => {
        if (!isEnabled()) return;
        pending.push(sample(kind));
        void flush();
    };

    /** Issue #86 — a WASM trap can't build its own telemetry (the crashed
     *  module is the thing that would build it), so this synthesizes a
     *  `CRASH` sample from the bridge-shaped `Event::Trap`, the same way
     *  `EngineClient.onTrap` synthesizes `Event::Trap` itself. Emits
     *  immediately with `PENDING` (so a sample reaches the sink without
     *  waiting on recovery), then races `Event::Recovered` against a
     *  timeout to emit a corrected follow-up. */
    const armCrashSample = (trapMessage: string): void => {
        const recentCommandsSnapshot = [...recentCommands];
        const emit = (
            outcome: RecoveryOutcome,
            downgrade?: RendererDowngrade,
            recovery?: RecoveryFlags,
        ): void => {
            queueAndFlush({
                type: 'CRASH',
                trap_message: trapMessage,
                recent_commands: recentCommandsSnapshot,
                recovery_outcome: outcome,
                ...(downgrade ? { renderer_downgrade: downgrade } : {}),
                ...(recovery ? { recovery } : {}),
            });
        };
        emit('PENDING');
        if (!isEnabled()) return;
        let settled = false;
        /* Issue #315 — prefer the client's completed-recovery feed: it
           carries the degradation flags (pinned base, dropped tail, lost
           package, truncated log…) the bare event does not. */
        const offRecovered = client.onRecovery
            ? client.onRecovery((report) => {
                  if (settled) return;
                  settled = true;
                  window.clearTimeout(timer);
                  offRecovered();
                  emit('RECOVERED', report.rendererDowngrade, recoveryFlags(report));
              })
            : client.subscribe((e2: Event) => {
                  if (settled || e2.type !== 'RECOVERED') return;
                  settled = true;
                  window.clearTimeout(timer);
                  offRecovered();
                  /* Issue #99 — the recovered engine echoes the crash-loop
                     downgrade the shell forced on this generation. */
                  emit('RECOVERED', e2.renderer_downgrade);
              });
        const timer = window.setTimeout(() => {
            if (settled) return;
            settled = true;
            offRecovered();
            emit('FAILED');
        }, RECOVERY_TIMEOUT_MS);
    };

    const offCheckpoint = client.onCheckpointFailure?.(() => {
        if (!isEnabled()) return;
        pending.push(sample({ type: 'ERROR', code: 'CHECKPOINT_FAILED', recoverable: true }));
    });

    const unsubscribe = client.subscribe((e: Event) => {
        if (!isEnabled()) return;
        if (e.type === 'PAINTED') {
            paintSamples.push(e.paint_ms);
            /* Issue #87 — a degraded paint is a telemetry event in its
               own right: it says the layout watchdog fired in the field. */
            const notes = e.layout_degraded ?? [];
            const key = JSON.stringify(notes);
            if (key !== lastDegradedKey) {
                lastDegradedKey = key;
                for (const note of notes) {
                    pending.push(
                        sample({ type: 'LAYOUT_DEGRADED', reason: note.reason, page: note.page }),
                    );
                }
            }
            if (pendingDocOpen) {
                if (performance.now() <= pendingDocOpen.deadlineMs) {
                    pending.push(
                        sample({
                            type: 'DOC_OPEN',
                            size_bytes: pendingDocOpen.sizeBytes,
                            page_count: e.page_count,
                            open_ms: pendingDocOpen.openMs,
                            backend: client.renderer,
                            ...(pendingDocOpen.substitutions > 0
                                ? { font_substitutions: pendingDocOpen.substitutions }
                                : {}),
                            ...(pendingDocOpen.readWarnings.length > 0
                                ? { read_warnings: pendingDocOpen.readWarnings }
                                : {}),
                        }),
                    );
                }
                pendingDocOpen = null;
            }
        } else if (e.type === 'CHECKPOINT_STATE') {
            /* Issue #390 - the command journal gave up after its bounded
               retries: a recovery would now miss commands. The per-attempt
               failures are already counted by `onCheckpointFailure`. */
            if (!e.ok && e.journal_failing) {
                if (!journalFailedReported) {
                    journalFailedReported = true;
                    pending.push(sample({ type: 'ERROR', code: 'JOURNAL_FAILED', recoverable: true }));
                }
            } else {
                journalFailedReported = false;
            }
        } else if (e.type === 'CANVAS_CONTEXT') {
            /* Issue #502 - one ERROR sample per page canvas context LOSS (a
               restore is the recovery, not a failure); the worker repaints
               the page when the context comes back, and the Dev HUD shows
               a page whose restore never arrived. */
            const losses = e.losses ?? 0;
            for (let n = canvasLossesReported; n < losses; n++) {
                pending.push(
                    sample({ type: 'ERROR', code: 'CANVAS_CONTEXT_LOST', recoverable: true }),
                );
            }
            canvasLossesReported = losses;
        } else if (e.type === 'RECOVERED') {
            /* A respawned worker generation counts its losses from zero. */
            canvasLossesReported = 0;
        } else if (e.type === 'DOCUMENT_SAVED') {
            /* Issue #485 - only a REPAIRED save samples: kind counts and the
               byte length, never the notes' text. */
            const notes = e.notes ?? [];
            if (notes.length > 0) {
                pending.push(
                    sample({
                        type: 'DOC_SAVE',
                        size_bytes: e.size,
                        save_notes: saveNoteCounts(notes),
                    }),
                );
            }
        } else if (e.type === 'PDF_EXPORTED') {
            const notes = e.notes ?? [];
            if (notes.length > 0) {
                pending.push(
                    sample({
                        type: 'DOC_EXPORT',
                        size_bytes: e.bytes.byteLength,
                        pages: e.pages,
                        export_notes: notes.map(({ kind, count }) => ({ kind, count })),
                    }),
                );
            }
        } else if (e.type === 'FONT_MISSING') {
            pending.push(
                sample({
                    type: 'FONT_FALLBACK',
                    script: e.script,
                    requested: e.requested,
                    fallback: 'system-fallback',
                }),
            );
        } else if (e.type === 'TRAP') {
            armCrashSample(e.stack);
        } else if (e.type === 'ERROR') {
            /* Issue #461 - a typed refusal carries its kind (the code stays
               UNKNOWN: the kind IS the classification); an untyped error is
               UNKNOWN with no kind. */
            const kind = e.kind;
            /* Issue #469 - the refused command's wire name (the field, else
               the legacy message prefix): refusals per command x kind. */
            const command = errorCommand(e);
            if (kind !== undefined && ERROR_KIND_SAMPLING[kind] === 'not-sampled') return;
            pending.push(
                sample({
                    type: 'ERROR',
                    code: 'UNKNOWN',
                    recoverable: true,
                    ...(kind !== undefined ? { kind } : {}),
                    ...(command !== undefined ? { command } : {}),
                }),
            );
        }
    });

    /* Issue #86 — instrument `dispatch` in place (rather than wrapping the
       client in a new object) so every other holder of this SAME client
       reference — `createEditorCommands`, the toolbar, `App.tsx` itself —
       transparently gets the instrumented version too. Never records a
       command's payload, only its `type` tag: an `InsertText.text` field IS
       document content. */
    const originalDispatch = client.dispatch.bind(client);
    client.dispatch = (async (cmd: Command, transfer?: Transferable[]) => {
        if (isEnabled()) {
            recentCommands.push(cmd.type);
            if (recentCommands.length > MAX_RECENT_COMMANDS) recentCommands.shift();
        }
        let openStart = 0;
        let openSizeBytes = 0;
        const isOpen = cmd.type === 'OPEN_DOCUMENT';
        if (cmd.type === 'OPEN_DOCUMENT') {
            openStart = performance.now();
            openSizeBytes = cmd.bytes.byteLength;
        }
        const result = await originalDispatch(cmd, transfer);
        if (isOpen && isEnabled() && result.type === 'DOCUMENT_LOADED') {
            pendingDocOpen = {
                sizeBytes: openSizeBytes,
                openMs: performance.now() - openStart,
                deadlineMs: performance.now() + DOC_OPEN_CORRELATION_MS,
                substitutions: result.substituted?.length ?? 0,
                readWarnings: readWarningCounts(result.warnings ?? []),
            };
        }
        return result;
    }) as typeof client.dispatch;

    const flush = async (): Promise<void> => {
        if (!isEnabled()) {
            /* Opt-out: drop anything buffered from before the flag flipped
               off. Nothing is ever sent while disabled. */
            paintSamples.length = 0;
            pending.length = 0;
            return;
        }
        const events: TelemetryEvent[] = pending.splice(0, pending.length);

        /* Always sample EngineStats so a window's batch is never empty.
           Read BEFORE the paint sample is built (issue #500): the layout
           caches ride on it. */
        let stats: Event | undefined;
        try {
            stats = await originalDispatch({ type: 'REQUEST_STATS' });
        } catch {
            /* Engine unavailable (e.g. mid-crash) — skip the stats sample. */
        }

        if (paintSamples.length) {
            const layoutCaches = stats?.type === 'STATS' ? layoutCachesSample(stats) : undefined;
            events.push(
                sample({
                    type: 'PAINT_TIMING',
                    p50: percentile(paintSamples, 50),
                    p95: percentile(paintSamples, 95),
                    p99: percentile(paintSamples, 99),
                    ...(layoutCaches === undefined ? {} : { layout_caches: layoutCaches }),
                }),
            );
            paintSamples.length = 0;
        }

        if (stats?.type === 'STATS') {
            events.push(
                sample({
                    type: 'ENGINE_STATS',
                    wasm_heap_bytes: stats.wasm_heap_bytes,
                    document_tree_bytes: stats.document_tree_bytes,
                    glyph_cache_entries: stats.glyph_cache_entries,
                    undo_stack_depth: stats.undo_stack_depth,
                    fonts_resident: stats.fonts_resident,
                    last_paint_ms: stats.last_paint_ms,
                    last_command_ms: stats.last_command_ms,
                }),
            );
        }

        if (!events.length) return;
        await transport.send({ events, sent_at_ms: performance.now() });
    };

    const onVisibilityChange = (): void => {
        if (document.visibilityState !== 'hidden') return;
        void flush();
        transport.retry?.();
    };
    document.addEventListener('visibilitychange', onVisibilityChange);

    const timer = window.setInterval(() => void flush(), FLUSH_INTERVAL_MS);
    installDevHook('__telemetryFlush', flush);

    return () => {
        window.clearInterval(timer);
        document.removeEventListener('visibilitychange', onVisibilityChange);
        unsubscribe();
        offCheckpoint?.();
        client.dispatch = originalDispatch;
    };
}
