/* Issue #388 - "does the document in the engine equal what the user last
 * saved (or opened / seeded)?"
 *
 * ONE pure transition, shared by the worker (which persists the answer in
 * the event log's `meta` store, so a later boot can offer the unsaved
 * session back) and the main-thread `EngineClient` (which answers the
 * synchronous `beforeunload` question). Both fold the same
 * (command, reply, documentChanged) stream through it, so they cannot
 * drift.
 *
 * - a command that starts a new document (`new_document`: the boot seed,
 *   an opened / loaded file, a closed document) leaves the engine equal
 *   to its source: clean;
 * - a `SAVE_DOCX`, or a `SAVE_DOCUMENT` in the `docx` format (what File ->
 *   Save and Ctrl+S send), that answered `DOCUMENT_SAVED` makes it clean
 *   again. An HTML / plain-text `SAVE_DOCUMENT` is an export, not a save of
 *   the document, and a PDF export is its own command: neither cleans;
 * - any other accepted command makes it dirty exactly when the ENGINE says
 *   the document changed (issue #742): `documentChanged` is whether the
 *   engine's own revision (`Engine::document_mutation_seq`, the counter
 *   that moves once per command that changed what a save would write)
 *   moved across the command, measured by the worker around the dispatch
 *   and carried on the reply. The command's class (`meta.mutates_doc`) is
 *   NOT the signal: "may change the document" is not "did" - a Bold
 *   toggle on a collapsed caret, an Undo with no history, a Backspace at
 *   the start of the document and a table command that finds nothing to do
 *   are all accepted and change nothing, yet used to raise the unsaved
 *   prompt and offer the session back after a reload;
 * - refused commands (a reply of `ERROR`) and commands that never reach
 *   the engine's document change nothing.
 *
 * What "clean" means after an Undo: the engine's revision counts history
 * steps taken, forwards or back, and keeps no content hash, so undoing
 * every edit back to the saved text is still a revision the saved file
 * does not have: the document stays unsaved (a spurious prompt is the safe
 * error; a missing one loses an edit). The rule is therefore "clean iff the
 * engine's revision is the one at the last save / open", which a revision
 * that only ever grows reduces to "no accepted command has moved it since".
 * Comparing within ONE reply (before vs after the command) rather than
 * against a remembered revision also makes the fold immune to the counter
 * restarting when the worker is respawned (a recovery, a retirement, a
 * restored session): there is no stale baseline to read "unchanged" across.
 *
 * `documentChanged === undefined` means the reply did not say (a worker
 * that predates the field, a fake in a unit test): fall back to the
 * command's class, conservatively - a spurious prompt, never a lost edit. */
import { commandMeta } from '@nge/core/command-meta';
import type { Command, Event } from './types';

/** Whether `cmd`'s reply `evt` saved the document as a `.docx`. */
function savedDocx(cmd: Command, evt: Event): boolean {
    if (evt.type !== 'DOCUMENT_SAVED') return false;
    if (cmd.type === 'SAVE_DOCX') return true;
    return cmd.type === 'SAVE_DOCUMENT' && cmd.format === 'docx';
}

export function nextCleanState(
    clean: boolean,
    cmd: Command,
    evt: Event,
    documentChanged?: boolean,
): boolean {
    if (evt.type === 'ERROR') return clean;
    if (cmd.type === 'SAVE_DOCX' || cmd.type === 'SAVE_DOCUMENT') {
        return savedDocx(cmd, evt) ? true : clean;
    }
    const meta = commandMeta(cmd.type);
    if (meta.new_document) return true;
    if (documentChanged !== undefined) return documentChanged ? false : clean;
    if (meta.mutates_doc) return false;
    return clean;
}
