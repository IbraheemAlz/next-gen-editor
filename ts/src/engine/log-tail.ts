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
 * Pure (no wasm, no DOM, no storage): both sides import it, vitest covers it. */
import { commandMeta } from '@nge/core/command-meta';
import { JOURNAL_BACKLOG_MAX } from './checkpoint-retry';
import type { LoggedCommand, RecoveryLog, RowKeeping } from './event-log';
import { isJournalled, journalEntry, recordedAt } from './journal-safe';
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

const changesDocument = (sent: SentCommand): boolean => commandMeta(sent.cmd.type).mutates_doc;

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

    constructor(
        private readonly rowsMax = HELD_ROWS_MAX,
        private readonly bytesMax = HELD_BYTES_MAX,
    ) {}

    /** Another log: a new session's, which is empty (`fresh`), or one brought
     *  back, of which the page knows nothing yet. */
    reset(fresh: boolean): void {
        this.rows.clear();
        this.bytes = this.newest = this.lost = 0;
        this.whole = fresh;
        this.unrun = [];
        this.firstIsFatal = false;
        this.before = undefined;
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
            gone ||= cmd === undefined;
            blind ||= cmd === undefined || namesPictures(cmd);
            if (blind || row === undefined) {
                if (cmd && changesDocument({ cmd })) unspelled += 1;
                continue;
            }
            rows.set(seq, row);
            unstored.push(seq);
        }

        /* The rest is run by the replay, which has no layout: it ends at the
           first command that needs one, since what is typed behind a click
           belongs where the click went. */
        const resumed: LoggedCommand[] = [];
        let lastSeq = Math.max(log.lastSeq, this.newest);
        let changes = 0;
        while (queue.length > 0 && !blind) {
            const meta = commandMeta(queue[0]!.cmd.type);
            if (meta.journal === 'resolved' || meta.new_document) break;
            if (namesPictures(queue[0]!.cmd)) break; // A replay has not got them.
            const sent = queue.shift()!;
            if (!isJournalled(sent.cmd)) continue;
            for (const row of rowsOf(sent)) resumed.push({ ...row, seq: ++lastSeq });
            if (meta.mutates_doc) changes += 1;
        }
        this.lost += queue.filter(changesDocument).length;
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
        };
    }

    /** The next worker has it all, and writes what is not stored. A row that
     *  could not be handed over is gone: what is typed now does not hang on it. */
    handedOver({ commands, lastSeq, resumed }: Handover): void {
        this.before = undefined;
        this.lost = 0;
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
