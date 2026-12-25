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
 * to. Only the one it died in is not run again, and what hangs on it (`without`).
 *
 * Issue #1370 - a page that goes away takes the same along. It leaves its tail to
 * the next page (`leave`, `page-note.ts`), which goes on with it as if its own
 * engine had died (`takeUp`).
 *
 * Issue #1386 - a replay has no pages, so it ends in front of the first click. What
 * was typed behind one belongs where the click went: it waits here (`later`) until the
 * next engine has the pages that were clicked on, and is posted then like anything
 * else somebody does (`EngineClient.pagesStand`).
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
    /** Issue #1465 - this press was a click, not the start of a drag: whoever has it run
     *  again ticks the box it hits. */
    click?: true;
    /** ... and an engine did it, but the page had gone before it heard what was hit. */
    unheard?: true;
    /** Issue #1464 - no engine was given it: it waited in the page for one. */
    held?: true;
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

/** What of `queue` can still be done. `run`: by a replay. It has no layout, so it
 *  ends at the first command that needs one, and does not know the pictures a paste
 *  only names. `later`: the rest, once there are pages. `lost`: the changes among
 *  what is left: another document takes everything behind it along. */
function resumable(queue: readonly SentCommand[]): {
    run: SentCommand[];
    later: SentCommand[];
    lost: number;
} {
    const run: SentCommand[] = [];
    const later: SentCommand[] = [];
    let lost = 0;
    let paged = false;
    for (const [i, sent] of queue.entries()) {
        const { journal, new_document } = commandMeta(sent.cmd.type);
        if (new_document) {
            lost += queue.slice(i).filter(changesDocument).length;
            break;
        }
        /* Of what is gone there is nothing left to look into (`withoutContent`). */
        const gone = sent.moved === true;
        paged ||= journal === 'resolved' || (!gone && namesPictures(sent.cmd));
        /* A picture whose bytes the dead worker took, a paste too large for a note.
           What is typed behind it goes where the caret is without it, too. */
        if (gone) lost += changesDocument(sent) ? 1 : 0;
        else if (isJournalled(sent.cmd)) (paged ? later : run).push(sent);
    }
    return { run, later, lost };
}

/** They move the selection, but not to another place for what is typed. */
const STAYS_PUT: ReadonlySet<Command['type']> = new Set([
    'BEGIN_COMPOSITION',
    'UPDATE_COMPOSITION',
    'SET_FIELD_CODE_VIEW',
    'SET_MARKUP_VIEW',
]);

/** They go where they point to, whatever was in front of them. */
const PRESSES: ReadonlySet<Command['type']> = new Set([
    'PLACE_CARET_AT_POINT',
    'SELECT_WORD_AT',
    'SELECT_PARAGRAPH_AT',
    'SELECT_CELL_AT',
    'SELECT_UNITS_IN_PAGE',
]);

/** They stay in the text that is open. Behind any other move it may be a header or a
 *  note, and there a click goes to another place. */
const STAYS_IN_TEXT: ReadonlySet<Command['type']> = new Set([
    ...PRESSES,
    'MOVE_CARET',
    'EXTEND_SELECTION',
    'EXTEND_SELECTION_TO_POINT',
    'SELECT_ALL',
    'BEGIN_COMPOSITION',
    'UPDATE_COMPOSITION',
]);

/** The engine paints in other pixels behind them. */
const RESCALES: ReadonlySet<Command['type']> = new Set(['SET_DEVICE_SCALE', 'SET_LAYOUT_CONFIG']);

/** Issue #1464 - how somebody went to another place in the text, and no engine followed:
 *  the cursor stands where it stood before. */
export type MissedMove = 'click' | 'move';

const moveOf = ({ type }: Command): MissedMove | undefined => {
    const { mutates_doc, moves_selection } = commandMeta(type);
    if (mutates_doc || !moves_selection || STAYS_PUT.has(type)) return undefined;
    return PRESSES.has(type) ? 'click' : 'move';
};

/** What is left of `queue` when `gone`, the command in front of it, is not run
 *  again, and how many changes are lost with that one. Without the document that was
 *  opened it is nothing. Without the click nobody knows where the words behind it
 *  belong, or from where a drag selects: both go, up to the next click. Not what waited
 *  in the page (#1464): that is typed where the cursor stood, and `missed` says so. */
function without(
    gone: SentCommand,
    queue: readonly SentCommand[],
): { queue: SentCommand[]; lost: number; missed?: MissedMove | undefined } {
    const { mutates_doc, new_document } = commandMeta(gone.cmd.type);
    if (new_document) return { queue: [], lost: 1 + queue.filter(changesDocument).length };
    let missed = moveOf(gone.cmd);
    if (missed === undefined) return { queue: [...queue], lost: mutates_doc ? 1 : 0 };
    const left: SentCommand[] = [];
    let lost = 0;
    let sameText = STAYS_IN_TEXT.has(gone.cmd.type);
    for (const [i, sent] of queue.entries()) {
        const { type } = sent.cmd;
        const { mutates_doc, moves_selection, new_document } = commandMeta(type);
        const pressed = sameText && PRESSES.has(type);
        if (new_document || pressed || sent.held) {
            if (pressed) missed = undefined;
            left.push(...queue.slice(i));
            break;
        }
        if (mutates_doc) lost += 1;
        else if (moves_selection) sameText &&= STAYS_IN_TEXT.has(type);
        else left.push(sent);
    }
    return { queue: left, lost, missed };
}

/** Whether `cmd` leads to the same place from wherever the cursor is. */
const findsPlace = (cmd: Command): boolean =>
    PRESSES.has(cmd.type) ||
    ['SELECT_ALL', 'UNDO', 'REDO'].includes(cmd.type) ||
    (cmd.type === 'MOVE_CARET' &&
        !cmd.extend &&
        (cmd.direction === 'DocHome' || cmd.direction === 'DocEnd'));

/** Issue #1464 - an engine is given `cmds` while the cursor is not where somebody went
 *  (`missed`). `astray`: something is typed there. `missed`: still, or one of them found
 *  a place of its own. `undefined` in `cmds`: nobody can say what it does. */
export function typedAstray(
    missed: MissedMove | undefined,
    cmds: ReadonlyArray<Command | undefined>,
): { missed: MissedMove | undefined; astray: MissedMove | undefined } {
    let astray: MissedMove | undefined;
    for (const cmd of cmds) {
        if (missed === undefined) break;
        if (cmd !== undefined && findsPlace(cmd)) missed = undefined;
        else if (cmd === undefined || changesDocument({ cmd })) astray = missed;
    }
    return { missed, astray };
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
    /** How many engines that were up had `unrun` and did not come to its end; of
     *  what waited for the pages, not to the end of its first command. */
    tries: number;
    /** Issue #1464 - see {@link LogTail.missed}. */
    missed?: MissedMove;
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
    /** Issue #1386 - and what of them needs the pages. */
    later: SentCommand[];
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
    /** These three, `tries` and `missed`, as they were before the last hand-over. */
    private before:
        | {
              unrun: SentCommand[];
              firstIsFatal: boolean;
              lost: number;
              tries: number;
              missed: MissedMove | undefined;
          }
        | undefined;
    /** Issue #1386 - what the engine that is up now still has to be given. */
    private later: SentCommand[] = [];
    /** ... and the first of what it was given last. */
    private given: Command | undefined;
    /** See {@link LeftTail.tries}. */
    private tries = 0;
    /** Issue #1464 - the last move is lost, and none came behind it: what is typed next
     *  goes where the cursor stood before it. */
    private missed: MissedMove | undefined;
    /** ... and something was. */
    private astray: MissedMove | undefined;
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
        this.later = [];
        this.firstIsFatal = false;
        this.before = this.given = this.from = undefined;
        this.missed = this.astray = undefined;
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
        if (sent.cmd === this.given) this.tries = 0;
        if (commandMeta(sent.cmd.type).new_document) this.missed = undefined;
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
     *  one. `waiting`, `ran`: as in {@link died}; `typed`: what was not even posted.
     *  Nothing changes here, the page may stay. A hand-over that is under way is handed
     *  on, but not without end, and so is a command in which the engine hangs again. No
     *  password is named, and nothing the worker took; of what is meant for another
     *  document, which may be a secret one, only the number. */
    leave(
        waiting: Iterable<SentCommand>,
        typed: readonly SentCommand[] = [],
        ran = true,
    ): LeftTail {
        const asked = this.before ?? {
            unrun: this.unrun,
            firstIsFatal: this.firstIsFatal,
            lost: this.lost,
            tries: this.tries,
            missed: this.missed,
        };
        const { unrun, firstIsFatal, lost, missed } = asked;
        const tries = ran ? this.tries : asked.tries;
        const again = this.before === undefined || tries < TRIES_MAX;
        const queue = [...(again ? unrun : []), ...waiting, ...this.later, ...typed];
        const stuck = tries >= TRIES_MAX && queue[0] && queue[0].cmd === this.given;
        const opens = queue.findIndex(({ cmd }) => commandMeta(cmd.type).new_document);
        return {
            newest: this.newest,
            rows: [...this.rows].map(([seq, row]) => ({ ...row, seq })),
            unrun: queue.map((sent, i) =>
                sent.moved === true || (opens >= 0 && i >= opens)
                    ? withoutContent(sent)
                    : { ...sent, cmd: journalSafe(sent.cmd) },
            ),
            ...((again && firstIsFatal) || stuck ? { firstIsFatal: true } : {}),
            lost: lost + (again ? 0 : unrun.filter(changesDocument).length),
            /* What still waits for the pages this engine has not tried. */
            tries: !again || stuck ? 0 : tries - (this.waits && !this.given ? 1 : 0),
            ...(missed === undefined ? {} : { missed }),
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
        this.missed = left.missed;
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
            this.tries = this.before.tries;
            this.missed = this.before.missed;
        }
        this.before = undefined;
        if (!ran) {
            this.unrun.push(...waiting);
            return;
        }
        this.unrun = [...waiting, ...this.later.splice(0)];
        this.tries = 0;
        this.firstIsFatal = fatal === 'first';
        if (typeof fatal === 'object') this.unrun = this.goOnWithout(fatal, this.unrun);
    }

    private goOnWithout(gone: SentCommand, behind: readonly SentCommand[]): SentCommand[] {
        const { queue, lost, missed } = without(gone, behind);
        this.lost += lost;
        this.missed = missed ?? this.missed;
        return queue;
    }

    /** What the next worker gets, with what the storage has. The commands the
     *  dead engine never came to get ONE try: should the replay die of them, the
     *  next one goes without. `readable`: `log` is what is stored, and does not
     *  stand in for a storage that cannot be read. */
    handOver(log: RecoveryLog, readable = true): Handover {
        let queue = this.unrun.splice(0);
        this.before = {
            unrun: [...queue],
            firstIsFatal: this.firstIsFatal,
            lost: this.lost,
            tries: this.tries,
            missed: this.missed,
        };
        if (queue.length > 0) this.tries += 1;
        let unsaved = false;
        let last: SentCommand | undefined;
        if (readable) {
            /* Terminated from outside, a worker may have run (and logged)
               commands whose answers never arrived. */
            const ran = queue.splice(0, this.countRan(queue, log.lastSeq));
            unsaved = ran.some(changesDocument);
            last = ran.at(-1);
        }
        const [first, ...behind] = queue;
        if (this.firstIsFatal && first) queue = this.goOnWithout(first, behind);
        this.firstIsFatal = false;
        /* Issue #1465 - it is asked once more, unless something is typed there. */
        const next = queue.find(({ cmd }) => isJournalled(cmd));
        if (last?.click && (!next || PRESSES.has(next.cmd.type))) {
            queue.unshift({ ...last, unheard: true });
        }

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
            ? { run: [], later: [], lost: queue.filter(changesDocument).length }
            : resumable(queue);
        let lastSeq = Math.max(log.lastSeq, this.newest);
        const resumed = rest.run
            .flatMap((sent) => rowsOf(sent))
            .map((row): LoggedCommand => ({ ...row, seq: ++lastSeq }));
        const changes = [...rest.run, ...rest.later].filter(changesDocument).length;
        this.lost += rest.lost;
        const lost = this.lost + unspelled;
        this.lost += changes; // Until `handedOver` says that it went well.
        return {
            commands: [...rows.values()].sort((a, b) => a.seq - b.seq).concat(resumed),
            lastSeq,
            unstored: unstored.concat(resumed.map((row) => row.seq)),
            resumed,
            later: rest.later,
            lost,
            unsaved: unsaved || changes > 0,
            whole: this.whole && !gone,
            ...(this.from === undefined ? {} : { recoveredFrom: this.from }),
        };
    }

    /** The next worker has it all, and writes what is not stored. A row that
     *  could not be handed over is gone: what is typed now does not hang on it.
     *  `from`: the base it chose. */
    handedOver({ commands, lastSeq, resumed, later }: Handover, from?: number): void {
        this.before = undefined;
        this.from = from;
        this.lost = 0;
        this.newest = lastSeq;
        const there = new Set(commands.map((row) => row.seq));
        for (const seq of this.rows.keys()) if (!there.has(seq)) this.drop(seq);
        for (const row of resumed) this.hold(row.seq, row);
        this.runs(resumed.map(({ cmd }) => cmd));
        this.later = later;
        this.given = undefined;
        if (later.length === 0) this.tries = 0;
    }

    /** Issue #1464 - whether some of `cmds` is typed where the cursor stood before a move
     *  that is lost. */
    strays(cmds: ReadonlyArray<Command | undefined>): boolean {
        return typedAstray(this.missed, cmds).astray !== undefined;
    }

    private runs(cmds: ReadonlyArray<Command | undefined>): void {
        const { missed, astray } = typedAstray(this.missed, cmds);
        this.missed = missed;
        this.astray = astray ?? this.astray;
    }

    /** Issue #1464 - the engine is given the keys that waited for it, and goes on from
     *  there. How the place was missed they were meant for, if any of them, or of what was
     *  run again before them, is typed where the cursor stood. */
    keysGo(typed: ReadonlyArray<Command | undefined>): MissedMove | undefined {
        this.runs(typed);
        const { astray } = this;
        this.missed = this.astray = undefined;
        return astray;
    }

    /** Issue #1386 - whether something waits for the pages. */
    get waits(): boolean {
        return this.later.length > 0;
    }

    /** ... and may turn the page to other pixels. */
    get rescales(): boolean {
        return this.later.some(({ cmd }) => RESCALES.has(cmd.type));
    }

    /** The pages are there: this is posted now, in this order. Issue #1465 - no further
     *  than to the next click: what it does is done in front of the rest. */
    give(): SentCommand[] {
        const click = this.later.findIndex((sent) => sent.click);
        const part = this.later.splice(0, click < 0 ? this.later.length : click + 1);
        this.given = part[0]?.cmd;
        this.runs(part.map(({ cmd }) => cmd));
        return part;
    }

    /** They are not, or are others: nobody knows any more where it belongs. How many
     *  changes are lost with it. */
    giveUp(): number {
        this.tries = 0;
        const gone = this.later.splice(0);
        for (const { cmd, unheard } of gone) {
            if (!unheard) this.missed = moveOf(cmd) ?? this.missed;
        }
        return gone.filter(changesDocument).length;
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
export function missingIn({ unrun, firstIsFatal, lost }: LeftTail): number {
    const [first, ...behind] = unrun;
    const next = firstIsFatal && first ? without(first, behind) : { queue: unrun, lost: 0 };
    return lost + next.lost + resumable(next.queue).lost;
}
