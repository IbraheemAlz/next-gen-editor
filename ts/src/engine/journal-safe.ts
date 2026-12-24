/* What of a command may reach the durable event log.
 *
 * Issues #345 / #445 - a document's password must never be persisted: the
 * worker journals every logged command to IndexedDB, and a plaintext password
 * there would outlive the session. The row of an open leaves it out, the row
 * of a password that was set says only that there is one (`withheld`). How a
 * replay gets it back is `file-passwords.ts`.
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
    return cmd;
}

/**
 * Whether the log keeps `cmd`, which the engine has just answered (`ok`: not
 * with an `ERROR`). Recovery replays the tail through `dispatch`, so anything
 * that moves engine state a later logged command depends on must be kept —
 * document mutations, selection/caret moves (caret-relative edits like
 * `INSERT_TEXT` at `undefined` replay wrong without them), composition, font
 * loads, and view state. Pure read-back queries are skipped: they replay as
 * no-ops, and the per-pointermove `HIT_TEST` alone would grow the commands
 * store without bound; the recovery primitives (`SNAPSHOT` / `RECOVER`, issue
 * #85) are never part of the history they persist / restore. `PING` stays
 * logged — the D2.6 exit gate (e2e/event-log-replay.spec.ts) drives the
 * sequence with it. Issue #342 — which is which is `CommandMeta.logged`,
 * generated from the one list in `crates/bridge/src/meta.rs`.
 *
 * A refused command replays as the same refusal, but for one: a password the
 * engine did not take is not in the row, so the replay would not refuse it and
 * forget the one the document has (issue #445).
 */
export function isJournalled(cmd: Command, ok: boolean): boolean {
    return commandMeta(cmd.type).logged && (ok || cmd.type !== 'SET_DOCUMENT_PASSWORD');
}

/** The engine's resolved form of a command it has just applied
 *  (`Engine.journal_entry(cmd, ok)`). */
export type ResolveJournalEntry = (cmd: Command, ok: boolean) => Command;

/**
 * Issue #708 - the row the event log records for `cmd`, which the engine
 * has JUST applied (`ok`: its reply was not an `ERROR`): the engine's
 * resolved form when `CommandMeta.journal` is `'resolved'`, else `cmd`
 * itself - secrets stripped either way (#345). Must run before any other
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
    if (commandMeta(cmd.type).journal !== 'resolved') return journalSafe(cmd);
    try {
        return journalSafe(resolve(cmd, ok));
    } catch (e: unknown) {
        console.warn('[worker] journal entry not resolved; logging the command as sent', e);
        return journalSafe(cmd);
    }
}
