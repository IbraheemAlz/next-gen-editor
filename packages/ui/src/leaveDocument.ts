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
import type { EngineClientLike } from '@nge/core';
import type { PickedFile } from './fileAccess';
import { t } from './language';
import type { SaveOutcome } from './saveFlow';

/** What is about to replace the document. */
export type LeaveReason = 'new' | 'close' | 'open';

/** The two facts the decision reads. */
export type UnsavedClient = Pick<
    EngineClientLike,
    'hasUnsavedChanges' | 'writesInFlight' | 'editsInFlight'
>;

/** `clean` / `unsaved`: known now. `pending`: "nothing unsaved so far", with
 *  commands still under way. `unknown`: the client keeps no such record. */
export type UnsavedState = 'clean' | 'unsaved' | 'pending' | 'unknown';

/** What the client knows at this moment. `settled`: all that was sent before the
 *  question has been answered. Of what came since only an edit counts: somebody
 *  who scrolls on changes nothing, and never gets quiet (issue #1436). */
export function unsavedState(client: UnsavedClient, settled = false): UnsavedState {
    if (client.hasUnsavedChanges === undefined) return 'unknown';
    if (client.hasUnsavedChanges) return 'unsaved';
    const writes = client.writesInFlight ?? 0;
    const underWay = settled ? (client.editsInFlight ?? writes) : writes;
    return underWay > 0 ? 'pending' : 'clean';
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
        const state = unsavedState(client, round > 0);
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
    /** Another place may take the document: the box offers "Save as...". */
    readonly elsewhere?: true;
}

export interface LeaveFlowDeps {
    /** {@link mustAskBeforeLeaving}. */
    mustAsk(): Promise<boolean>;
    /** Save the document: into its file (`as`: into one to be chosen), or as
     *  a download. */
    save(as: boolean): Promise<SaveOutcome>;
    /** The document may go: put a blank one, or `file`, in its place. No
     *  `file` for "open": let the user pick one. */
    replace(reason: LeaveReason, file: PickedFile | undefined): Promise<void>;
    /** Say something no open box can say. */
    say(message: string): void;
    onQuestion(question: LeaveQuestion | undefined): void;
}

export interface LeaveFlow {
    /** New, Close or Open was asked for (`file`: a dropped one). */
    request(reason: LeaveReason, file?: PickedFile): Promise<void>;
    save(as?: boolean): Promise<void>;
    discard(): Promise<void>;
    cancel(): void;
    /** Issue #1436 - `file` was picked and is read now, which may take a while.
     *  What this returns is asked right before it takes the document's place:
     *  `false` when another one was picked or a question was asked meanwhile, or
     *  when the document has changes by now that nobody was asked about (the
     *  question is open then). */
    turn(file: PickedFile): () => Promise<boolean>;
}

export function createLeaveFlow(deps: LeaveFlowDeps): LeaveFlow {
    /* Compared by identity. Cancel does not stop a save that is under way, so
     * New can ask again, about newer text, before the first save has answered:
     * that answer is about the first question, whatever the second one is. */
    let open: { question: LeaveQuestion; readonly file: PickedFile | undefined } | undefined;

    /* Issue #1436 - the latest document that is on its way, and whether the user
     * has just answered for the one that goes. */
    let newest = 0;
    let answered = false;

    const close = () => {
        open = undefined;
        deps.onQuestion(undefined);
    };
    const ask = (reason: LeaveReason, file: PickedFile | undefined) => {
        /* It is about the document on the page: a file that is still being read
         * must not take that away under it. */
        newest += 1;
        open = { question: { reason, saving: false }, file };
        deps.onQuestion(open.question);
    };
    const replace = (reason: LeaveReason, file: PickedFile | undefined) => {
        /* An Open counts from the file on: the box for it may be cancelled. */
        if (reason !== 'open') newest += 1;
        return deps.replace(reason, file);
    };

    return {
        async request(reason, file) {
            answered = false;
            if (!(await deps.mustAsk())) {
                await replace(reason, file);
                return;
            }
            ask(reason, file);
        },
        turn(file) {
            const mine = ++newest;
            const settled = answered;
            answered = false;
            return async () => {
                if (mine !== newest) return false;
                if (settled) return true;
                const must = await deps.mustAsk();
                if (mine !== newest) return false;
                if (must) ask('open', file);
                return !must;
            };
        },
        async save(as = false) {
            const asked = open;
            if (asked === undefined || asked.question.saving) return;
            const { reason } = asked.question;
            const show = (question: LeaveQuestion) => {
                asked.question = question;
                deps.onQuestion(question);
            };
            show({ reason, saving: true });
            const outcome = await deps.save(as);
            /* The user went back to the document meanwhile: it stays. */
            if (open !== asked) {
                if (outcome.kind === 'not-saved') deps.say(outcome.why);
                return;
            }
            /* A cancelled box, a refused permission, a full disk (issues #895 /
             * #1022): the document is in no file, so it does not go. */
            if (outcome.kind === 'not-saved') {
                show({
                    reason,
                    saving: false,
                    error: outcome.why,
                    ...(outcome.elsewhere ? { elsewhere: true } : {}),
                });
                return;
            }
            close();
            /* Issue #485 — the save had to repair something, so the file is not
             * quite the document: stay, so that the banner saying so is read.
             * The next New / Close / Open does not ask again, it is saved. */
            if (outcome.repaired) return;
            answered = true;
            await replace(reason, asked.file);
        },
        async discard() {
            const asked = open;
            if (asked === undefined) return;
            close();
            answered = true;
            await replace(asked.question.reason, asked.file);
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
    const state = documentName
        ? t(
              known
                  ? '“{name}” has changes that are not saved.'
                  : '“{name}” may have changes that are not saved.',
              { name: documentName },
          )
        : t(
              known
                  ? 'This document has changes that are not saved.'
                  : 'This document may have changes that are not saved.',
          );
    const next = t(
        reason === 'new'
            ? 'The new document takes its place in this window.'
            : reason === 'open'
              ? 'The file you open takes its place in this window.'
              : 'Closing it leaves an empty document in this window.',
    );
    return `${state} ${next} ${t('If you don’t save, the changes are lost.')}`;
}
