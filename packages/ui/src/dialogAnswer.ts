/**
 * The two talks a dialog has with the engine, for the dialogs that share them.
 *
 * `createAnswer` — what its OK sends, and what is said about it. One at a time
 * (a second Enter must not do it twice); the dialog closes when it is done, and
 * stays, saying why, when the engine refuses or restarts, or when a box refused
 * its entry on the very key or press that also means OK (`refuse`: the user has
 * not seen yet that the value went back; `newPress` belongs on the form's keys
 * and the button's). While the engine is asked, the keys are the document's
 * (issue #1493).
 *
 * `createQuestion` — what it asks as it opens, and once more when the editor
 * restarted under it.
 */
import { createEffect, createSignal, on } from 'solid-js';
import { createEditorState, type Event, type GiveBack } from '@nge/core';
import { refusalText } from './ErrorToast';
import { lendKeys } from './focusTrap';
import { t } from './language';

/** What is said when the engine stopped before it answered. */
export const restarted = (): string =>
    t('Nothing was changed because the editor restarted. Try again.');

export function createAnswer(close: () => void) {
    /** What the dialog says; empty for nothing. */
    const [problem, say] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    let refused = false;
    const newPress = (): void => {
        refused = false;
    };
    const refuse = (why: string): void => {
        refused = true;
        say(why);
    };
    /** `ask` answers `undefined` when there is nothing to change, `false` when
     *  the dialog has to stay. */
    const send = async (
        ask: () => Promise<Event | false | undefined> | false | undefined,
    ): Promise<void> => {
        if (refused || busy()) return;
        let giveBack: GiveBack | undefined;
        let gone = false;
        setBusy(true);
        say('');
        try {
            const asked = ask();
            if (asked) giveBack = lendKeys();
            const evt = await asked;
            if (evt === false) return;
            if (evt?.type === 'ERROR') say(refusalText(evt));
            else {
                gone = true;
                close();
            }
        } catch {
            say(restarted());
        } finally {
            setBusy(false);
            giveBack?.(gone);
        }
    };
    return { problem, say, refuse, newPress, busy, send };
}

/** The answer to `read`, asked whenever the dialog opens: OK waits for it, for
 *  Enter can come before it. */
export function createQuestion(
    open: () => boolean,
    read: () => Promise<void>,
): () => Promise<void> {
    const state = createEditorState();
    let answered = Promise.resolve();
    const ask = (): void => {
        /* An engine that stops does not answer; the recovered one is asked. */
        if (open()) answered = read().catch(() => undefined);
    };
    createEffect(on(open, ask));
    createEffect(on(state.lastRecovery, ask, { defer: true }));
    return () => answered;
}
