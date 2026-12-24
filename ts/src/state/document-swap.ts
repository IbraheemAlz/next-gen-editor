/* Issues #51 / #399 - the document in the window was replaced.
 *
 * The shell keeps view state that belongs to ONE document: how far down it is
 * scrolled, how deep its lazy layout was asked to go. An open answers
 * `DOCUMENT_LOADED`, but File > New / Close answers an ordinary
 * `SELECTION_CHANGED`, which no event listener can tell from a click. The
 * command can: `bridge::meta` marks every command that replaces the document
 * (`new_document`), so this asks the (command, reply) pair and no list of
 * events is kept by hand. */
import { commandMeta } from '@nge/core/command-meta';
import type { Command, Event } from '../engine/types';

/** The part of `EngineClient` this needs. */
export interface RepliesSource {
    onCommandReply(fn: (cmd: Command, evt: Event) => void): () => void;
}

/** Calls `fn` whenever a command replaced the document, in the task that
 *  delivers its reply. A refused command replaced nothing. Returns the
 *  unsubscribe. */
export function onDocumentSwap(client: RepliesSource, fn: () => void): () => void {
    return client.onCommandReply((cmd, evt) => {
        if (evt.type !== 'ERROR' && commandMeta(cmd.type).new_document) fn();
    });
}
