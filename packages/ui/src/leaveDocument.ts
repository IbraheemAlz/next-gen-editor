/**
 * Issue #399 - may the open document go away?
 *
 * File > New, File > Close and File > Open replace the document in the
 * window. Word asks first when it holds changes nobody saved: Save, Don't
 * save or Cancel. This module is the decision and the wording, without a DOM,
 * so both are unit-tested; `UnsavedChangesDialog.tsx` is the box and
 * `FileMenu.tsx` acts on the answer.
 *
 * The answer comes from the client (`EngineClientLike.hasUnsavedChanges`,
 * issue #388), which folds the engine's REPLIES: a key press whose reply is
 * still on its way is not counted yet. A "no" is therefore only believed when
 * nothing is under way; otherwise the question waits for the engine to catch
 * up. Never lose an edit because it was typed 5 ms before the click.
 */
import type { EngineClientLike } from '@nge/core';

/** What is about to replace the document. */
export type LeaveReason = 'new' | 'close' | 'open';

/** The two facts the decision reads. */
export type UnsavedClient = Pick<EngineClientLike, 'hasUnsavedChanges' | 'writesInFlight'>;

/** `clean` / `unsaved`: known now. `pending`: "nothing unsaved so far", with
 *  commands still under way. `unknown`: the client keeps no such record. */
export type UnsavedState = 'clean' | 'unsaved' | 'pending' | 'unknown';

/** What the client knows at this moment. */
export function unsavedState(client: UnsavedClient): UnsavedState {
    if (client.hasUnsavedChanges === undefined) return 'unknown';
    if (client.hasUnsavedChanges) return 'unsaved';
    return (client.writesInFlight ?? 0) > 0 ? 'pending' : 'clean';
}

/** Each round waits for everything sent before it. More than one is needed
 *  only while the user types on; after these the user is asked, which is
 *  always safe. */
const SETTLE_ROUNDS = 4;

/**
 * Must the user be asked before the document is replaced? `settle` resolves
 * once the engine has answered every command sent before it (a stats request:
 * the worker answers in order). A client that keeps no record, or a `settle`
 * that fails (the engine is restarting), means "ask".
 */
export async function mustAskBeforeLeaving(
    client: UnsavedClient,
    settle: () => Promise<unknown>,
): Promise<boolean> {
    for (let round = 0; ; round++) {
        const state = unsavedState(client);
        if (state === 'clean') return false;
        if (state !== 'pending' || round === SETTLE_ROUNDS) return true;
        try {
            await settle();
        } catch {
            return true;
        }
    }
}

export const LEAVE_TITLE = 'Save your changes?';

/** The question: which document, what is about to happen to it, what is
 *  lost. `known: false` when the client cannot say whether anything is
 *  unsaved. */
export function leaveQuestion(
    reason: LeaveReason,
    documentName: string | undefined,
    known = true,
): string {
    const subject = documentName ? `“${documentName}”` : 'This document';
    const state = known ? 'has changes that are not saved.' : 'may have changes that are not saved.';
    const next =
        reason === 'new'
            ? 'The new document takes its place in this window.'
            : reason === 'open'
              ? 'The file you open takes its place in this window.'
              : 'Closing it leaves an empty document in this window.';
    return `${subject} ${state} ${next} If you don’t save, the changes are lost.`;
}
