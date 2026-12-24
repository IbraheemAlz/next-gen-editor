/**
 * Issue #399 - may the open document go away?
 *
 * File > New, File > Close and File > Open replace the document in the
 * window. Word asks first when it holds changes nobody saved: Save, Don't
 * save or Cancel. This module is the decision, the wording and what each
 * answer does (`createLeaveFlow`), without a DOM, so all of it is unit-tested;
 * `UnsavedChangesDialog.tsx` is the box and `FileMenu.tsx` mounts both.
 *
 * The answer comes from the client (`EngineClientLike.hasUnsavedChanges`,
 * issue #388), which folds the engine's REPLIES: a key press whose reply is
 * still on its way is not counted yet. A "no" is therefore only believed when
 * nothing is under way; otherwise the question waits for the engine to catch
 * up. Never lose an edit because it was typed 5 ms before the click.
 */
import type { EngineClientLike, Event } from '@nge/core';
import { stripCommandPrefix } from './openErrorCopy';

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

/** The open question, as the box shows it. */
export interface LeaveQuestion {
    readonly reason: LeaveReason;
    /** The save its "Save" started is under way. */
    readonly saving: boolean;
    /** Why that save did not work. */
    readonly error?: string;
}

export interface LeaveFlowDeps {
    /** {@link mustAskBeforeLeaving}. */
    mustAsk(): Promise<boolean>;
    /** Save as .docx; resolves with the engine's reply. */
    save(): Promise<Event>;
    /** The document may go: put a blank one, or `file`, in its place. No
     *  `file` for "open": let the user pick one. */
    replace(reason: LeaveReason, file: File | undefined): Promise<void>;
    /** Say something no open box can say. */
    say(message: string): void;
    onQuestion(question: LeaveQuestion | undefined): void;
}

export interface LeaveFlow {
    /** New, Close or Open was asked for (`file`: a dropped one). */
    request(reason: LeaveReason, file?: File): Promise<void>;
    save(): Promise<void>;
    discard(): Promise<void>;
    cancel(): void;
}

/** Why the document is not saved, given the answer to the save; `undefined`
 *  when it is saved. No answer: the editor restarted under it. */
function saveFailure(evt: Event | undefined): string | undefined {
    if (evt === undefined) {
        return 'The document could not be saved because the editor restarted. Try again.';
    }
    if (evt.type === 'DOCUMENT_SAVED') return undefined;
    const why = evt.type === 'ERROR' ? stripCommandPrefix(evt.message) : '';
    return why
        ? `The document could not be saved: ${why}`
        : 'The document could not be saved. Try again.';
}

export function createLeaveFlow(deps: LeaveFlowDeps): LeaveFlow {
    /* Compared by identity. Cancel does not stop a save that is under way, so
     * New can ask again, about newer text, before the first save has answered:
     * that answer is about the first question, whatever the second one is. */
    let open: { question: LeaveQuestion; readonly file: File | undefined } | undefined;

    const close = () => {
        open = undefined;
        deps.onQuestion(undefined);
    };

    return {
        async request(reason, file) {
            if (!(await deps.mustAsk())) {
                await deps.replace(reason, file);
                return;
            }
            open = { question: { reason, saving: false }, file };
            deps.onQuestion(open.question);
        },
        async save() {
            const asked = open;
            if (asked === undefined || asked.question.saving) return;
            const { reason } = asked.question;
            const show = (question: LeaveQuestion) => {
                asked.question = question;
                deps.onQuestion(question);
            };
            show({ reason, saving: true });
            const evt = await deps.save().catch(() => undefined);
            const failure = saveFailure(evt);
            /* The user went back to the document meanwhile: it stays. */
            if (open !== asked) {
                if (failure !== undefined) deps.say(failure);
                return;
            }
            if (failure !== undefined) {
                show({ reason, saving: false, error: failure });
                return;
            }
            close();
            /* Issue #485 — the save had to repair something, so the file is not
             * quite the document: stay, so that the banner saying so is read.
             * The next New / Close / Open does not ask again, it is saved. */
            if (evt?.type === 'DOCUMENT_SAVED' && evt.notes !== undefined && evt.notes.length > 0) {
                return;
            }
            await deps.replace(reason, asked.file);
        },
        async discard() {
            const asked = open;
            if (asked === undefined) return;
            close();
            await deps.replace(asked.question.reason, asked.file);
        },
        cancel: close,
    };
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
