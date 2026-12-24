/* What of a command may reach the durable event log.
 *
 * Issue #345 - `OPEN_DOCUMENT.password` (the key of an encrypted `.docx`)
 * must never be persisted: the worker journals every logged command to
 * IndexedDB, and a plaintext password there would outlive the session. A
 * replay of the stripped command answers `EncryptedDocument`; recovery
 * restores the document from the snapshot pinned right after the open
 * instead.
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

/** `cmd` as it may be persisted: secrets stripped, everything else (the
 *  same object when nothing needed stripping) untouched. */
export function journalSafe(cmd: Command): Command {
    if (cmd.type === 'OPEN_DOCUMENT' && cmd.password !== undefined) {
        const { password: _password, ...rest } = cmd;
        return rest;
    }
    return cmd;
}

/** The engine's resolved form of a command it has just applied
 *  (`Engine.journal_entry(cmd, ok)`). */
export type ResolveJournalEntry = (cmd: Command, ok: boolean) => Command;

/**
 * Issue #708 - the row the event log records for `cmd`, which the engine
 * has JUST applied (`ok`: its reply was not an `ERROR`): `cmd` itself when
 * `CommandMeta.journal` is `'as_sent'`, else the engine's form of it, resolved
 * against the layout or (issue #430, `'named'`) with its font by name -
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
