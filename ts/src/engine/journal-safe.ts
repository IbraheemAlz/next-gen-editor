/* What of a command may reach the durable event log.
 *
 * Issues #345 / #445 - a document's password must never be persisted: the
 * worker journals every logged command to IndexedDB, and a plaintext password
 * there would outlive the session. The row of an open leaves it out, the row
 * of a password that was set says only that there is one (`withheld`). How a
 * replay gets it back is `file-passwords.ts`. Issue #447 - the password of a
 * protection nobody gets back: the engine says in the row what became of it
 * (`protection_commands.rs`). Where it could not, a replay protects nothing that
 * nobody could unlock, and unlocks nothing.
 *
 * Issue #708 - a command resolved against the LAID-OUT document (a click's
 * pixel point, an arrow key over the line geometry, the page a header band
 * belongs to) is journalled as the engine's resolved effect, never as sent:
 * recovery replays the journal with no layout, where the raw command
 * answers `NotReady`, the caret stays put and the typing after it lands
 * elsewhere. Which commands is `CommandMeta.journal` (`bridge::meta`, ONE
 * classification); what they resolved to is the engine's answer
 * (`Engine.journal_entry`).
 *
 * Issue #831 - the row of a command that recorded tracked changes or a comment
 * says when (`recordedAt`). A change is named by a hash of its author, time,
 * text and place, so a decision in the same tail of the log finds its change
 * again only when the replay records it at that time (`replayOf`).
 *
 * A pure module (no wasm, no DOM) so the worker imports it and vitest
 * covers it. */
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';
import { commandMeta } from '@nge/core/command-meta';
import { passwordOf } from './file-passwords';

/** `cmd` as it may be persisted: secrets stripped, everything else (the
 *  same object when nothing needed stripping) untouched. */
export function journalSafe(cmd: Command): Command {
    if (cmd.type === 'OPEN_DOCUMENT' && cmd.password !== undefined) {
        const { password: _password, ...rest } = cmd;
        return rest;
    }
    if (cmd.type === 'SET_DOCUMENT_PASSWORD' && cmd.password !== undefined) {
        return passwordOf(cmd) === undefined ? { type: cmd.type } : { type: cmd.type, withheld: true };
    }
    if (cmd.type === 'STOP_PROTECTION' && cmd.password !== undefined) return { type: cmd.type };
    if (cmd.type === 'PROTECT_DOCUMENT' && cmd.password !== undefined) {
        return { type: cmd.type, mode: cmd.mode, withheld: true };
    }
    return cmd;
}

/** Issue #909 - what the page tells every engine anew, the one after a crash too
 *  (`setupEngine`), and no document holds. A row of each put the font files into
 *  the browser's storage: 3 MB per session, 11 for the first emoji. */
const TOLD_ANEW: ReadonlySet<Command['type']> = new Set([
    'LOAD_FONT',
    'SET_FONT_PRIORITY',
    'SET_FORMATTING_MARKS',
]);

/**
 * Whether the log keeps a command the engine has run (`ok`: and not answered with
 * an `ERROR`). Recovery replays the tail,
 * so anything that moves engine state a later command depends on is kept:
 * document changes, moves of the selection (what is typed goes where the caret
 * is), compositions, view state. Read-back queries are not (one `HIT_TEST` per
 * pointer move would grow the log without bound), nor are the recovery's own
 * `SNAPSHOT` / `RECOVER` (issue #85). `PING` is: the D2.6 gate counts with it.
 * Which is which says `CommandMeta.logged`, the one list in
 * `crates/bridge/src/meta.rs` (issue #342).
 *
 * A refused command replays as the same refusal, but for one: a password the
 * engine did not take is not in the row, so the replay would not refuse it and
 * forget the one the document has (issue #445).
 */
export function isJournalled(cmd: Command, ok = true): boolean {
    if (cmd.type === 'SET_DOCUMENT_PASSWORD' && !ok) return false;
    return commandMeta(cmd.type).logged && !TOLD_ANEW.has(cmd.type);
}

/** The engine's resolved form of a command it has just applied
 *  (`Engine.journal_entry(cmd, ok)`). */
export type ResolveJournalEntry = (cmd: Command, ok: boolean) => Command;

/**
 * Issue #708 - the row the event log records for `cmd`, which the engine
 * has JUST applied (`ok`: its reply was not an `ERROR`): `cmd` itself when
 * `CommandMeta.journal` is `'as_sent'`, else the engine's form of it: resolved
 * against the layout, with its font by name (issue #430, `'named'`), or as no
 * step where Undo and Redo had none to take (issue #1428, `'step'`) -
 * secrets stripped either way (#345). Must run before any other
 * command reaches the engine (the resolved form reads its live state); the
 * worker calls it right after posting the reply (D2.8). A resolver that
 * throws keeps the command as sent (a replay then reports it as
 * layout-dependent rather than losing it).
 */
export function journalEntry(
    cmd: Command,
    ok: boolean,
    resolve: ResolveJournalEntry,
): Command {
    if (commandMeta(cmd.type).journal === 'as_sent') return journalSafe(cmd);
    try {
        return journalSafe(resolve(cmd, ok));
    } catch (e: unknown) {
        console.warn('[worker] journal entry not resolved; logging the command as sent', e);
        return journalSafe(cmd);
    }
}

/** A command in the journal, when it recorded something, and the clock of an
 *  edit that read it. */
type Row = Command & { recorded_at?: string; read_clock?: Command };

/** The row of `cmd`, which recorded something at `time` (`Engine.review_clock`;
 *  `undefined`: nothing). One command stays one row: both sides count them
 *  (`log-tail.ts`). */
export function recordedAt(cmd: Command, time: string | undefined): Command {
    if (time === undefined) return cmd;
    const row: Row = { ...cmd, recorded_at: time };
    return row;
}

/** Issue #1350 - the row of an edit that put today's date into the document
 *  (`Engine.read_clock`): the clock that was in force, which it brought not
 *  itself (`clockFor`). `undefined`: it read none. */
export function readAt(cmd: Command, clock: Command | undefined): Command {
    if (clock === undefined) return cmd;
    const row: Row = { ...cmd, read_clock: clock };
    return row;
}

/** What a replay runs for the row `cmd`. */
export function replayOf(cmd: Command): Command[] {
    const { recorded_at: date, read_clock: clock, ...own } = cmd as Row;
    if (date === undefined && clock === undefined) return [cmd];
    const before: Command[] = clock === undefined ? [] : [clock];
    if (date !== undefined) {
        before.push({ type: 'SET_REVIEW_IDENTITY', author: '', date, next_only: true });
    }
    return [...before, own as Command];
}
