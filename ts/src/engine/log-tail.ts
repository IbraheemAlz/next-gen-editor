/* Issue #98 - no keystroke is lost between the reply and the storage.
 *
 * The worker answers a command first and writes its log row afterwards
 * (D2.8), so an engine that dies takes the rows with it that were still on
 * their way: up to a dozen letters of fast typing. And the commands that were
 * posted but not run yet were in no log at all.
 *
 * So both sides count rows:
 *   - the WORKER (`createRowLedger`) knows which rows the browser's storage has.
 *     It says so on its next ordinary reply, never in a message of its own;
 *   - the PAGE (`LogTail`) keeps every row until it hears that. It spells them
 *     itself, by the same two functions as the worker (`journalEntry`: no
 *     password; `journalRows`: the clock in front), so a key costs one number on
 *     its reply, in review mode the time of its change beside it (#831). Only what
 *     the engine resolved against the page layout (a click, #708) is told on the
 *     reply after it.
 *
 * A row keeps what it says about the document's password (`RowKeeping`, #446) on
 * its way through both.
 *
 * After a crash `recover()` hands over what the storage does not have
 * (`handOver`): the rows, and behind them the commands the engine never came
 * to. Only the one it died in is not run again.
 *
 * Issue #1370 - a page that goes away takes the same along. It leaves its tail to
 * the next page (`leave`, `page-note.ts`), which goes on with it as if its own
 * engine had died (`takeUp`).
 *
 * Pure (no wasm, no DOM, no storage): both sides import it, vitest covers it. */
import { commandMeta } from '@nge/core/command-meta';
import { JOURNAL_BACKLOG_MAX } from './checkpoint-retry';
import type { LoggedCommand, RecoveryLog, RowKeeping } from './event-log';
import { isJournalled, journalEntry, journalSafe, recordedAt } from './journal-safe';
import { namesPictures } from './large-copy';
import { journalRows, type RenderClock } from './render-clock';
import type { Command } from './types';

/** What a message of the worker says about the log. */
export interface LogNote {
    /** On the reply to a logged command: the number of its (last) row. */
    row?: number;
    /** ... and when it recorded tracked changes or a comment (`recordedAt`). */
    recorded?: string;
    /** Every row up to this one is in the storage, or in a snapshot that is. */
    stored?: number;
    /** Rows the page cannot spell itself. From a dying worker: all that are not
     *  stored. */
    rows?: LoggedCommand[];
}

/* ------------------------------------------------------------------ */
/* The worker's side                                                    */
/* ------------------------------------------------------------------ */

export interface RowLedger {
    /** The next row comes behind `last`: a new session, or a recovery. */
    start(last: number): void;
    /** A row is on its way to the storage. `resolved`: it is not what the page
     *  sent, so the page must be told. */
    add(row: LoggedCommand, resolved?: boolean): void;
    written(seq: number): void;
    /** A snapshot at `seq` is stored: the rows up to it are in it. */
    covered(seq: number): void;
    /** What the page does not know yet, for the next reply. */
    news(): LogNote;
    /** The last words of a dying worker. */
    everything(): LogNote;
}

export function createRowLedger(max = JOURNAL_BACKLOG_MAX): RowLedger {
    const waiting = new Map<number, LoggedCommand>();
    const resolved = new Set<number>();
    let last = 0;
    let told = 0;
    /* A storage that takes nothing: rows let go of to stay bounded. */
    let droppedFrom: number | undefined;
    let droppedTo = 0;
    const release = (seq: number): void => {
        waiting.delete(seq);
        resolved.delete(seq);
    };
    const stored = (): number => {
        const first = waiting.keys().next();
        return Math.min(droppedFrom ?? Infinity, first.done ? last + 1 : first.value) - 1;
    };
    return {
        start(seq) {
            waiting.clear();
            resolved.clear();
            droppedFrom = undefined;
            last = told = seq;
        },
        add(row, isResolved = false) {
            const { seq } = row;
            last = Math.max(last, seq);
            waiting.set(seq, row);
            if (isResolved) resolved.add(seq);
            if (waiting.size <= max) return;
            const oldest = waiting.keys().next().value!;
            release(oldest);
            droppedFrom ??= oldest;
            droppedTo = oldest;
        },
        written: release,
        covered(seq) {
            for (const waitingSeq of waiting.keys()) {
                if (waitingSeq <= seq) release(waitingSeq);
            }
            if (droppedFrom !== undefined && droppedFrom <= seq) {
                droppedFrom = droppedTo <= seq ? undefined : seq + 1;
            }
        },
        news() {
            const note: LogNote = {};
            const upTo = stored();
            if (upTo > told) note.stored = told = upTo;
            if (resolved.size > 0) {
                note.rows = [...resolved].map((seq) => waiting.get(seq)!);
                resolved.clear();
            }
            return note;
        },
        everything() {
            return {
                stored: stored(),
                rows: [...waiting.values()],
            };
        },
    };
}

/* ------------------------------------------------------------------ */
/* The page's side                                                      */
/* ------------------------------------------------------------------ */

/** A command as it went to the worker. */
export interface SentCommand {
    cmd: Command;
    clock?: RenderClock | undefined;
    /** Issue #446 - what the page keeps the password in it under. */
    passwordId?: string | undefined;
    /** Its bytes were handed over, not copied: the page has them no more. */
    moved?: boolean;
}

/** What the page keeps at most, where the storage takes nothing. The oldest rows
 *  go first. */
const HELD_ROWS_MAX = JOURNAL_BACKLOG_MAX;
const HELD_BYTES_MAX = 64 * 1024 * 1024;

/** Roughly what a command holds on to: pasted HTML, pictures. */
function weigh(value: unknown): number {
    if (typeof value === 'string') return 2 * value.length;
    if (ArrayBuffer.isView(value)) return value.byteLength;
    if (typeof value !== 'object' || value === null) return 8;
    return (Object.values(value) as unknown[]).reduce<number>((sum, v) => sum + weigh(v), 64);
}

export const changesDocument = ({ cmd }: Pick<SentCommand, 'cmd'>): boolean =>
    commandMeta(cmd.type).mutates_doc;

/** A row that has no number yet. */
type Row = RowKeeping & { cmd: Command };

/** The rows of `sent` as the worker spells them. What was resolved against the
 *  layout stands as sent: a replay reports it (`layoutDependentCommands`). */
const rowsOf = ({ cmd, clock, passwordId }: SentCommand, recorded?: string): Row[] =>
    journalRows(
        [recordedAt(journalEntry(cmd, true, (asSent) => asSent), recorded)],
        clock,
    ).map((row) =>
        row === clock || passwordId === undefined ? { cmd: row } : { cmd: row, passwordId },
    );

/** Issue #1370 - what is left of a command that a note cannot take: its place, and
 *  the clock that makes it two rows (`countRan`). */
export const withoutContent = ({ cmd, clock }: SentCommand): SentCommand => ({
    cmd: { type: cmd.type } as Command,
    ...(clock === undefined ? {} : { clock }),
    moved: true,
});

/** What of `queue` a replay can run. It has no layout, so it ends at the first
 *  command that needs one: what is typed behind a click belongs where the click
 *  went. `lost`: the changes among the others. */
function resumable(queue: readonly SentCommand[]): { run: SentCommand[]; lost: number } {
    const run: SentCommand[] = [];
    let lost = 0;
    for (const [i, sent] of queue.entries()) {
        const { journal, new_document } = commandMeta(sent.cmd.type);
        /* Of what is gone there is nothing left to look into (`withoutContent`). */
        const gone = sent.moved === true;
        if (journal === 'resolved' || new_document || (!gone && namesPictures(sent.cmd))) {
            return { run, lost: lost + queue.slice(i).filter(changesDocument).length };
        }
        /* A picture whose bytes the dead worker took, a paste too large for a note.
           What is typed behind it goes where the caret is without it, too. */
        if (gone) lost += changesDocument(sent) ? 1 : 0;
        else if (isJournalled(sent.cmd)) run.push(sent);
    }
    return { run, lost };
}

/** Issue #1370 - a page's tail, as the next page gets it. */
export interface LeftTail {
    /** The last row that was answered. */
    newest: number;
    /** Without `cmd`: a row the page knew of, but could not spell. */
    rows: Array<RowKeeping & { seq: number; cmd?: Command }>;
    /** What nobody answered, in the order it was posted. */
    unrun: SentCommand[];
    firstIsFatal?: true;
    lost: number;
    /** How many engines were given `unrun` and did not come to its end. */
    tries: number;
}

/** So often what never ran is tried. A command in which the engine hangs must not
 *  keep the document from ever coming back. */
const TRIES_MAX = 2;

/** What the next worker recovers from ({@link LogTail.handOver}). */
export interface Handover {
    /** The log's rows with the page's own among them, ascending. */
    commands: LoggedCommand[];
    lastSeq: number;
    /** Rows the storage does not have; the next worker writes them. */
    unstored: number[];
    /** Of these, the commands the dead engine never came to. */
    resumed: LoggedCommand[];
    /** Changes to the document that are gone: the one the engine died in, and
     *  what cannot be run again behind it. */
    lost: number;
    /** The document holds changes nobody has answered yet: it is unsaved. */
    unsaved: boolean;
    /** The page has every row of the session: where the storage cannot be read,
     *  they alone are the document. */
    whole: boolean;
    /** Issue #1427 - see `TailRows.recoveredFrom`. */
    recoveredFrom?: number;
}

export class LogTail {
    /** `undefined`: a row the page knows of but cannot spell. */
    private readonly rows = new Map<number, LoggedCommand | undefined>();
    private bytes = 0;
    private newest = 0;
    private whole = false;
    /** The commands a dead worker never answered, in the order they were posted. */
    private unrun: SentCommand[] = [];
    /** The first of them may be the one the engine died in: nobody said. */
    private firstIsFatal = false;
    private lost = 0;
    /** These three as they were before the last hand-over. */
    private before: { unrun: SentCommand[]; firstIsFatal: boolean; lost: number } | undefined;
    /** See {@link LeftTail.tries}. */
    private tries = 0;
    /** See {@link Handover.recoveredFrom}. */
    private from: number | undefined;

    constructor(
        private readonly rowsMax = HELD_ROWS_MAX,
        private readonly bytesMax = HELD_BYTES_MAX,
    ) {}

    /** Another log: a new session's, which is empty (`fresh`), or one brought
     *  back, of which the page knows nothing yet. */
    reset(fresh: boolean): void {
        this.rows.clear();
        this.bytes = this.newest = this.lost = this.tries = 0;
        this.whole = fresh;
        this.unrun = [];
        this.firstIsFatal = false;
        this.before = undefined;
        this.from = undefined;
    }

    /** Nothing of this session was ever stored: the page has it all. */
    get holdsAll(): boolean {
        return this.whole;
    }

    /** Whether these are all: a row the page cannot spell is one it cannot store. */
    get spelled(): boolean {
        return [...this.rows.values()].every(
            (row) => row !== undefined && !namesPictures(row.cmd),
        );
    }

    /** The rows held, for whoever writes them (`EngineClient.storeTail`). */
    get held(): LoggedCommand[] {
        return [...this.rows.values()].flatMap((row) => row ?? []);
    }

    /** `sent` was answered, and its last row has the number `row`. `keeping`: how
     *  the worker writes it (`sealedFor`). What it changed under review is
     *  `recorded` at that time. */
    answered(
        sent: SentCommand,
        row: number,
        keeping: Pick<RowKeeping, 'sealed'> = {},
        recorded?: string,
    ): void {
        /* One row, or two: the clock the engine took goes in front. */
        const rows = rowsOf(sent, recorded).slice(this.newest - row);
        rows.forEach((spelled, i) => {
            const seq = row - rows.length + 1 + i;
            this.hold(seq, sent.moved === true ? undefined : { ...spelled, ...keeping, seq });
        });
        this.newest = row;
        while (this.rows.size > this.rowsMax || this.bytes > this.bytesMax) {
            this.release(this.rows.keys().next().value!);
        }
    }

    /** What a message of the worker says about earlier rows. */
    heard({ stored, rows }: LogNote): void {
        for (const row of rows ?? []) this.hold(row.seq, row);
        if (stored !== undefined) this.release(stored);
    }

    /** Issue #1370 - the page goes, and its worker with it: what is left to the next
     *  one. `waiting`: as in {@link died}. Nothing changes here, the page may stay.
     *  A hand-over that is under way is handed on, but not without end. No password
     *  is named, and nothing the worker took; of what is meant for another document,
     *  which may be a secret one, only the number. */
    leave(waiting: Iterable<SentCommand>): LeftTail {
        const { unrun, firstIsFatal, lost } = this.before ?? {
            unrun: this.unrun,
            firstIsFatal: this.firstIsFatal,
            lost: this.lost,
        };
        const again = this.before === undefined || this.tries < TRIES_MAX;
        const queue = [...(again ? unrun : []), ...waiting];
        const opens = queue.findIndex(({ cmd }) => commandMeta(cmd.type).new_document);
        return {
            newest: this.newest,
            rows: [...this.rows].map(([seq, row]) => ({ ...row, seq })),
            unrun: queue.map((sent, i) =>
                sent.moved === true || (opens >= 0 && i >= opens)
                    ? withoutContent(sent)
                    : { ...sent, cmd: journalSafe(sent.cmd) },
            ),
            ...(again && firstIsFatal ? { firstIsFatal } : {}),
            lost: lost + (again ? 0 : unrun.filter(changesDocument).length),
            tries: this.tries,
        };
    }

    /** The tail of the page that wrote the log which is about to come back. */
    takeUp(left: LeftTail): void {
        this.reset(false);
        for (const { seq, cmd, ...keeping } of left.rows) {
            this.hold(seq, cmd && { ...keeping, seq, cmd });
        }
        this.newest = left.newest;
        this.unrun = [...left.unrun];
        this.firstIsFatal = left.firstIsFatal === true;
        this.lost = left.lost;
        this.tries = left.tries;
    }

    /** The worker is gone. `waiting`: the commands it never answered. `fatal`:
     *  the one it died in; `'first'`: nobody could say, so it is the first it had
     *  not run; `undefined`: none, it was stopped between two commands. `ran`:
     *  its files had come. One that never ran (#1135) has tried nothing of what it
     *  was handed: that is still to be handed over, and what waited behind it. */
    died(
        waiting: Iterable<SentCommand>,
        fatal: SentCommand | 'first' | undefined,
        ran = true,
    ): void {
        if (!ran && this.before) {
            this.unrun = this.before.unrun;
            this.firstIsFatal = this.before.firstIsFatal;
            this.lost = this.before.lost;
        }
        this.before = undefined;
        if (!ran) {
            this.unrun.push(...waiting);
            return;
        }
        this.unrun = [...waiting];
        this.tries = 0;
        this.firstIsFatal = fatal === 'first';
        if (typeof fatal === 'object' && changesDocument(fatal)) this.lost += 1;
    }

    /** What the next worker gets, with what the storage has. The commands the
     *  dead engine never came to get ONE try: should the replay die of them, the
     *  next one goes without. `readable`: `log` is what is stored, and does not
     *  stand in for a storage that cannot be read. */
    handOver(log: RecoveryLog, readable = true): Handover {
        const queue = this.unrun.splice(0);
        this.before = { unrun: [...queue], firstIsFatal: this.firstIsFatal, lost: this.lost };
        if (queue.length > 0) this.tries += 1;
        let unsaved = false;
        if (readable) {
            /* Terminated from outside, a worker may have run (and logged)
               commands whose answers never arrived. */
            const ran = queue.splice(0, this.countRan(queue, log.lastSeq));
            unsaved = ran.some(changesDocument);
        }
        if (this.firstIsFatal && queue.length > 0) {
            if (changesDocument(queue.shift()!)) this.lost += 1;
        }
        this.firstIsFatal = false;

        const rows = new Map(log.commands.map((row) => [row.seq, row]));
        const inSnapshot = Math.max(0, ...log.candidates.map(({ seq }) => seq));
        const unstored: number[] = [];
        let gone = false;
        let blind = false;
        let unspelled = 0;
        for (const [seq, row] of this.rows) {
            if (rows.has(seq)) continue;
            const cmd = row?.cmd;
            /* A document whose bytes the dead worker took, before it was stored:
               what was typed in it does not belong in the one before it. Nor is
               there a way past a paste whose pictures only that worker had. */
            const unspellable = cmd === undefined || namesPictures(cmd);
            if (unspellable && seq <= inSnapshot) continue;
            gone ||= cmd === undefined;
            blind ||= unspellable;
            if (blind || row === undefined) {
                if (cmd && changesDocument({ cmd })) unspelled += 1;
                continue;
            }
            rows.set(seq, row);
            unstored.push(seq);
        }

        /* The rest is run by the replay, as far as it can. */
        const rest = blind
            ? { run: [], lost: queue.filter(changesDocument).length }
            : resumable(queue);
        let lastSeq = Math.max(log.lastSeq, this.newest);
        const resumed = rest.run
            .flatMap((sent) => rowsOf(sent))
            .map((row): LoggedCommand => ({ ...row, seq: ++lastSeq }));
        const changes = rest.run.filter(changesDocument).length;
        this.lost += rest.lost;
        const lost = this.lost + unspelled;
        this.lost += changes; // Until `handedOver` says that it went well.
        return {
            commands: [...rows.values()].sort((a, b) => a.seq - b.seq).concat(resumed),
            lastSeq,
            unstored: unstored.concat(resumed.map((row) => row.seq)),
            resumed,
            lost,
            unsaved: unsaved || changes > 0,
            whole: this.whole && !gone,
            ...(this.from === undefined ? {} : { recoveredFrom: this.from }),
        };
    }

    /** The next worker has it all, and writes what is not stored. A row that
     *  could not be handed over is gone: what is typed now does not hang on it.
     *  `from`: the base it chose. */
    handedOver({ commands, lastSeq, resumed }: Handover, from?: number): void {
        this.before = undefined;
        this.from = from;
        this.lost = this.tries = 0;
        this.newest = lastSeq;
        const there = new Set(commands.map((row) => row.seq));
        for (const seq of this.rows.keys()) if (!there.has(seq)) this.drop(seq);
        for (const row of resumed) this.hold(row.seq, row);
    }

    /** How many of `queue` have run: their rows are in a log that ends at `last`. */
    private countRan(queue: readonly SentCommand[], last: number): number {
        let row = this.newest;
        let ran = 0;
        queue.forEach((sent, i) => {
            if (!isJournalled(sent.cmd)) return;
            row += rowsOf(sent).length;
            if (row <= last) ran = i + 1;
        });
        return ran;
    }

    private hold(seq: number, row: LoggedCommand | undefined): void {
        if (this.rows.has(seq)) this.bytes -= weigh(this.rows.get(seq)?.cmd);
        this.rows.set(seq, row);
        this.bytes += weigh(row?.cmd);
    }

    private drop(seq: number): void {
        this.bytes -= weigh(this.rows.get(seq)?.cmd);
        this.rows.delete(seq);
    }

    private release(upTo: number): void {
        for (const seq of this.rows.keys()) {
            if (seq > upTo) continue;
            this.drop(seq);
            this.whole = false;
        }
    }
}

/** Issue #1370 - the changes in `left` that cannot be brought back, as far as the
 *  page can say: the log may know more by then. */
export function missingIn({ unrun, lost }: LeftTail): number {
    return lost + resumable(unrun).lost;
}
