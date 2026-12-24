/**
 * Issue #445 - the password a document is saved with: what the box asks and
 * what its answers do. Without a DOM, so that it is unit-tested;
 * `FilePasswordDialog.tsx` is the box and `FileMenu.tsx` mounts it.
 *
 * Two questions share the box:
 *  - `change`: File > Encrypt with password..., as in Word.
 *  - `save`: the document has a password that nobody here knows any more. It is
 *    never stored in the browser (issue #446), so the first save after the page
 *    was loaded again asks for it.
 *
 * Both ask twice. What is typed cannot be seen, and a file with a mistyped
 * password is lost.
 */
import { tEngine, type Event } from '@nge/core';
import { t } from './language';
import { stripCommandPrefix } from './openErrorCopy';

export type PasswordQuestion = 'change' | 'save';

/** The open box. */
export interface PasswordBox {
    readonly question: PasswordQuestion;
    /** Why the last answer did not do. */
    readonly error?: string;
}

export interface PasswordFlowDeps {
    /** `SetDocumentPassword`; none takes the password off. */
    set(password: string | undefined): Promise<Event>;
    onBox(box: PasswordBox | undefined): void;
}

export interface PasswordFlow {
    /** Open the box. Resolves when it closes: whether the document is saved
     *  with what the user said, or stays as it was. */
    ask(question: PasswordQuestion): Promise<boolean>;
    /** This is the password. */
    answer(password: string, again: string): Promise<void>;
    /** No password. */
    remove(): Promise<void>;
    /** The user has typed since the last answer. */
    typed(): void;
    cancel(): void;
}

export function createPasswordFlow(deps: PasswordFlowDeps): PasswordFlow {
    interface Asked {
        box: PasswordBox;
        sending: boolean;
        readonly closed: Promise<boolean>;
        close(said: boolean): void;
    }
    let open: Asked | undefined;

    const show = (asked: Asked, error?: string): void => {
        const { question } = asked.box;
        asked.box = error === undefined ? { question } : { question, error };
        deps.onBox(asked.box);
    };
    const finish = (asked: Asked, said: boolean): void => {
        open = undefined;
        deps.onBox(undefined);
        asked.close(said);
    };

    const send = async (password: string | undefined): Promise<void> => {
        const asked = open;
        if (asked === undefined || asked.sending) return;
        asked.sending = true;
        let error: string | undefined;
        try {
            const evt = await deps.set(password);
            if (evt.type === 'ERROR') error = tEngine(stripCommandPrefix(evt.message));
        } catch {
            error = t('Nothing was changed because the editor restarted. Try again.');
        }
        asked.sending = false;
        /* Closed meanwhile: nobody waits for this answer. */
        if (open !== asked) return;
        if (error === undefined) finish(asked, true);
        else show(asked, error);
    };

    return {
        ask(question) {
            /* One box: a second Ctrl+S is about the same question. */
            if (open === undefined) {
                const { promise, resolve } = Promise.withResolvers<boolean>();
                open = { box: { question }, sending: false, closed: promise, close: resolve };
                show(open);
            }
            return open.closed;
        },
        async answer(password, again) {
            if (open === undefined || password === '') return;
            if (password === again) await send(password);
            else if (again === '') show(open, t('Type the password a second time.'));
            else show(open, t('The passwords do not match.'));
        },
        remove: () => send(undefined),
        typed() {
            if (open?.box.error !== undefined) show(open);
        },
        cancel() {
            if (open !== undefined) finish(open, false);
        },
    };
}

/** What the box says above its two boxes. */
export function passwordText(
    question: PasswordQuestion,
    protectedNow: boolean,
    documentName: string | undefined,
): string {
    if (question === 'save') {
        return documentName
            ? t(
                  '“{name}” has a password, and the editor does not keep passwords when the page is ' +
                      'loaded again. Type it to save the document with it.',
                  { name: documentName },
              )
            : t(
                  'This document has a password, and the editor does not keep passwords when the page is ' +
                      'loaded again. Type it to save the document with it.',
              );
    }
    return t(
        protectedNow
            ? 'This document has a password. Type a new one to change it.'
            : 'Nobody can open the saved file without this password.',
    );
}
