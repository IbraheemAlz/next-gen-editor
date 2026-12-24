/**
 * Issue #315 — turn a crash-recovery report into user-facing notices.
 *
 * #241 / #268 made every degraded recovery observable on the recovery
 * report, but only the console said so: a document restored from an
 * earlier snapshot, a source package that could not be re-attached, or a
 * log too truncated to rebuild anything all looked like a normal
 * recovery. Honest UX: a loss the user must act on is shown, with what
 * was lost and what to do. A recovery that lost nothing yields no notice
 * — the banner stays silent (a fallback to an older snapshot that still
 * replayed its full tail lost nothing; the Dev HUD shows it instead).
 *
 * Headless and pure: `@nge/ui`'s `RecoveryBanner` renders the list, and a
 * host with its own chrome can render it however it likes.
 */
import type {
    PreviousSessionInfo,
    RecoveryReport,
    RendererChoice,
    RendererDowngrade,
} from './types';

export type RecoveryNoticeKind =
    | 'log-truncated'
    | 'tail-dropped'
    | 'package-lost'
    | 'renderer-downgrade'
    /* Issue #331 - asked for the GPU renderer, no graphics adapter. */
    | 'renderer-unavailable'
    | 'checkpoint-failing'
    | 'journal-failing'
    | 'journal-gap'
    /* Issue #98 - the change the engine crashed in. */
    | 'change-lost'
    /* Issue #503 - restore / replay held to Word's size and point limits. */
    | 'commands-refused'
    /* Issue #708 - replayed edits that needed the page layout. */
    | 'layout-dependent'
    | 'bounds-repaired'
    | 'previous-session'
    /* Issue #646 - the previous unsaved session was reopened in place. */
    | 'session-kept'
    /* Issue #485 - a save that was repaired (`DOCUMENT_SAVED.notes`). */
    | 'save-notes'
    /* Issue #616 - a paste that left pictures behind
       (`SELECTION_CHANGED.pictures_not_pasted`). */
    | 'paste-notes'
    | 'missing-font'
    /* Issue #1306 - fonts inside the document that are not used. */
    | 'document-fonts'
    /* Issue #907 - fonts of the document this computer may have. */
    | 'replaced-fonts'
    /* Issue #1135 - a font of the start that is still asked for. */
    | 'awaited-font'
    /* Issue #190 - a PDF export or a print that left something out
       (`PDF_EXPORTED.notes`). */
    | 'export-notes'
    /* Issue #1058 - another tab has the document's file open. */
    | 'open-elsewhere';

export interface RecoveryNotice {
    kind: RecoveryNoticeKind;
    /** One-line statement of what happened. */
    title: string;
    /** What was lost (or changed), concretely. */
    detail: string;
    /** Issue #485 - one line per item (a save's notes, one per kind),
     *  listed under `detail`; absent for single-sentence notices. */
    lines?: string[];
    /** What the user should do about it, unless the lines say it. */
    action?: string;
}

export interface RecoveryNoticeOptions {
    /** Wall-clock formatter for the snapshot time (default: the locale's
     *  `HH:MM`). */
    formatTime?: (ms: number) => string;
}

function defaultTime(ms: number): string {
    return new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
}

/**
 * The notices a recovery report warrants, most severe first; `[]` for a
 * recovery that lost nothing (and for `undefined` — no recovery yet).
 */
export function recoveryNotices(
    report: RecoveryReport | undefined,
    options: RecoveryNoticeOptions = {},
): RecoveryNotice[] {
    if (!report) return [];
    const formatTime = options.formatTime ?? defaultTime;
    const notices: RecoveryNotice[] = [];
    if (report.cause === 'session-kept') {
        notices.push({
            kind: 'session-kept',
            title: 'Your unsaved changes were reopened',
            detail:
                'The page was closed or reloaded with unsaved changes, and the editor could ' +
                'not set them aside (the browser storage may be full), so it reopened them ' +
                'instead of starting a new document.',
            action: 'Save your work now; free browser storage to keep earlier sessions aside.',
        });
    }
    if (report.logTruncated) {
        notices.push({
            kind: 'log-truncated',
            title: 'Your document could not be recovered',
            detail:
                'The editor crashed and none of its recovery points could be read, so it ' +
                'started over with a new document. Changes since you last saved are lost.',
            action: 'Open your last saved copy to continue working.',
        });
    }
    if (report.tailDropped) {
        const when =
            report.baseSnapshotAt !== undefined
                ? `as it was at ${formatTime(report.baseSnapshotAt)}`
                : 'as it was at an earlier recovery point';
        notices.push({
            kind: 'tail-dropped',
            title: 'Recovered an earlier version of your document',
            detail:
                `The editor crashed and could only restore the document ${when}; ` +
                'changes made after that were lost.',
            action: 'Review the document and redo your most recent edits before saving.',
        });
    }
    if (report.packageLost) {
        notices.push({
            kind: 'package-lost',
            title: 'Parts of the original file could not be restored',
            detail:
                'After the crash, the original file’s styles, headers, settings and embedded ' +
                'files could not be re-attached. Saving now writes a minimal document ' +
                'without them.',
            action:
                'Use Save As to keep this version as a new file instead of overwriting the ' +
                'original, which still has them.',
        });
    }
    if (report.journalGap !== undefined && report.journalGap > 0) {
        const n = report.journalGap;
        notices.push({
            kind: 'journal-gap',
            title: 'Some of your latest edits could not be restored',
            detail:
                `The editor could not record ${n} recent ${n === 1 ? 'change' : 'changes'} ` +
                'before it crashed (browser storage was failing), so the recovered document ' +
                'is missing them.',
            action: 'Review the document and redo your most recent edits before saving.',
        });
    }
    if (report.lostCommands !== undefined && report.lostCommands > 0) {
        const n = report.lostCommands;
        notices.push({
            kind: 'change-lost',
            title: n === 1 ? 'Your last change was lost' : `Your last ${n} changes were lost`,
            detail:
                `The editor crashed before it had made ${n === 1 ? 'it' : 'them'}, so the ` +
                `recovered document is missing ${n === 1 ? 'it' : 'them'}.`,
            action: 'Look at the place where you were working and repeat what is missing.',
        });
    }
    if (report.refusedCommands !== undefined && report.refusedCommands > 0) {
        const n = report.refusedCommands;
        notices.push({
            kind: 'commands-refused',
            title: 'Some edits could not be replayed',
            detail:
                `${n} logged ${n === 1 ? 'edit' : 'edits'} outside Word’s limits ` +
                `${n === 1 ? 'was' : 'were'} skipped while recovering, so the recovered ` +
                'document does not include them.',
            action: 'Review the document and redo any edit you expected to see.',
        });
    }
    if (report.layoutDependentCommands !== undefined && report.layoutDependentCommands > 0) {
        const n = report.layoutDependentCommands;
        notices.push({
            kind: 'layout-dependent',
            title: 'Some edits may have been restored differently',
            detail:
                `${n} logged ${n === 1 ? 'edit depends' : 'edits depend'} on the page layout ` +
                '(a click position, page numbers, a table of contents), which recovery ' +
                'cannot rebuild, so the recovered document may differ where ' +
                `${n === 1 ? 'it' : 'they'} applied.`,
            action:
                'Review the document around your latest edits and update fields (F9) ' +
                'before saving.',
        });
    }
    if (report.boundsRepaired !== undefined && report.boundsRepaired > 0) {
        const n = report.boundsRepaired;
        notices.push({
            kind: 'bounds-repaired',
            title: 'Some values were adjusted during recovery',
            detail:
                `${n} ${n === 1 ? 'value' : 'values'} outside Word’s limits ` +
                `${n === 1 ? 'was' : 'were'} clamped (font sizes to 1–1638 pt; margins, ` +
                'indents, spacing, tab stops, picture and table sizes to 22 in). ' +
                'Formatting, pictures and comments that pointed outside their text ' +
                'count too: they were trimmed, or removed when nothing was left.',
            action: 'Check sizes and spacing in the recovered document.',
        });
    }
    if (report.rendererDowngraded && report.rendererDowngrade) {
        const d = report.rendererDowngrade;
        notices.push({
            kind: 'renderer-downgrade',
            title: 'Switched to the compatibility renderer',
            detail:
                `The ${d.from} renderer failed ${d.consecutive_traps} times in a row, so the ` +
                `editor now draws with ${d.to}. Your document is intact.`,
            action: RETRY_RENDERER,
        });
    }
    if (report.rendererUnavailable) {
        notices.push({
            kind: 'renderer-unavailable',
            title: 'The GPU renderer is not available here',
            detail:
                'This browser has no graphics adapter for it, so the editor goes on drawing ' +
                `with ${report.renderer}. Your document is intact.`,
            action: 'Check whether the browser has graphics acceleration switched on.',
        });
    }
    return notices;
}

const RETRY_RENDERER =
    'Drawing may be slower. Retry starts the engine with the GPU renderer again and keeps ' +
    'the document.';

/** Issue #331 - the GPU renderer was chosen, and the page started without it. */
export function rendererNotice(
    choice: RendererChoice,
    downgrade: RendererDowngrade | undefined,
): RecoveryNotice[] {
    if (choice.fallback !== 'failed-before' || downgrade === undefined) return [];
    return [
        {
            kind: 'renderer-downgrade',
            title: 'Running on the compatibility renderer',
            detail:
                `The ${downgrade.from} renderer had failed ${downgrade.consecutive_traps} times ` +
                `in a row, so the editor started with ${downgrade.to}.`,
            action: RETRY_RENDERER,
        },
    ];
}

/** Issue #315 — whether a recovery report describes a degraded recovery
 *  (anything `recoveryNotices` would show). */
export function recoveryDegraded(report: RecoveryReport | undefined): boolean {
    return recoveryNotices(report).length > 0;
}

/**
 * Issue #333 - the warning for event-log checkpoints that stopped
 * landing (the worker's bounded snapshot-write retries are exhausted):
 * nothing is lost yet, but a crash now would replay a long tail or lose
 * work, so the user is told to save. `[]` while checkpoints are fine.
 */
export function checkpointNotices(failing: boolean, journalFailing = false): RecoveryNotice[] {
    if (!failing && !journalFailing) return [];
    if (journalFailing) {
        /* Issue #390 - the worse case: even the per-command journal is not
           being written, so a crash now loses the edits since the last
           checkpoint rather than replaying them. */
        return [
            {
                kind: 'journal-failing',
                title: 'Your edits are not being recorded',
                detail:
                    'The editor could not write its recovery journal (the browser storage ' +
                    'may be full or blocked). If the editor crashes now, recovery will miss ' +
                    'your recent edits.',
                action: 'Save your work now.',
            },
        ];
    }
    return [
        {
            kind: 'checkpoint-failing',
            title: 'Changes are not being checkpointed',
            detail:
                'The editor could not write its automatic recovery points (the browser ' +
                'storage may be full or blocked). If the editor crashes now, recent edits ' +
                'may be lost.',
            action: 'Save your work now.',
        },
    ];
}

/**
 * Issue #388 - the offer to bring back a previous page generation's
 * unsaved session (a plain reload starts a new session, which would
 * otherwise have dropped it). Non-destructive until the user decides:
 * Recover swaps it in, Discard throws it away; ignoring the banner keeps
 * it for the next boot.
 */
export function previousSessionNotice(
    info: PreviousSessionInfo | readonly PreviousSessionInfo[] | undefined,
    options: RecoveryNoticeOptions = {},
): RecoveryNotice[] {
    const list: readonly PreviousSessionInfo[] =
        info === undefined ? [] : 'archivedAt' in info ? [info] : info;
    const newest = list[0];
    if (!newest) return [];
    const formatTime = options.formatTime ?? defaultTime;
    const when = formatTime(newest.lastEditAt ?? newest.archivedAt);
    if (list.length > 1) {
        /* Issue #653 - nobody is left to wonder where the fourth one is. */
        const gone = list.reduce((sum, s) => sum + (s.gaveWay ?? 0), 0);
        const waiting = newest.waiting ?? 0;
        return [
            {
                kind: 'previous-session',
                title: 'Recover a previous document?',
                detail:
                    `${list.length} earlier documents were kept aside ` +
                    `(the newest: last edit around ${when}).` +
                    (waiting > 0
                        ? ` ${waiting === 1 ? 'An older one is' : `${waiting} older ones are`} kept, ` +
                          'too, and offered when you have decided on one of these.'
                        : '') +
                    (gone > 0
                        ? ` ${gone === 1 ? 'An older one is' : `${gone} older ones are`} gone: ` +
                          'only the latest are kept.'
                        : ''),
                action: 'Recover the one you want to carry on with, or discard them.',
            },
        ];
    }
    /* Issue #1022 - the browser does not say how a download ended. */
    if (newest.replaced) {
        return [
            {
                kind: 'previous-session',
                title: 'Recover previous document?',
                detail:
                    `The document you had open (last edit around ${when}) was saved as a download. ` +
                    'If that download was cancelled, its changes are in no file.',
                action: 'Recover it if you do not have the file, or discard it.',
            },
        ];
    }
    return [
        {
            kind: 'previous-session',
            title: 'Recover previous document?',
            detail:
                `The page was closed or reloaded with unsaved changes (last edit around ${when}). ` +
                'They have been kept aside; this new session starts from a blank document.',
            action: 'Recover them to carry on where you left off, or discard them.',
        },
    ];
}

/** Issue #1058 - the document's file (`name`) is open in another tab too. */
export function openElsewhereNotice(name: string | undefined): RecoveryNotice[] {
    if (name === undefined) return [];
    return [
        {
            kind: 'open-elsewhere',
            title: `“${name}” is also open in another tab.`,
            detail: 'What you change there does not appear here, nor the other way round.',
            action:
                'Work in one of the two. If you save in both, you are asked before one ' +
                'replaces the other.',
        },
    ];
}

/**
 * Issue #895 - whether the window holds the same document as before the
 * recovery, with nothing of it lost. Only then may a save write into the file
 * the document came from: that file may hold more than what came back.
 */
export function recoveredWhole(report: RecoveryReport): boolean {
    return (
        report.cause !== 'session-restore' &&
        recoveryNotices(report).every((n) => n.kind === 'renderer-downgrade')
    );
}
