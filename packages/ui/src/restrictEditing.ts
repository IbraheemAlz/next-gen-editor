/**
 * Issues #447 / #1343 - the "Restrict Editing" box: what its buttons do.
 * Without a DOM, so that it is unit-tested; `RestrictEditing.tsx` is the box.
 *
 * Nothing on the page says whether a protection has a password. So "Stop
 * protection" tries without one, and the engine's answer brings up the box for
 * it, as in Word:
 *
 *     Stop protection ─► no password ─► done
 *                     └► `WrongPassword` ─► asks for it ─► done, or why not
 *
 * Nothing typed here is kept: the flow hands it on and forgets it.
 */
import { tEngine, type Event, type ProtectionMode } from '@nge/core';
import { t } from './language';
import { stripCommandPrefix } from './openErrorCopy';

/** The open box. */
export interface RestrictBox {
    /** The protection has a password. */
    readonly asksPassword: boolean;
    /** Why the last answer did not do. */
    readonly error?: string;
}

export interface RestrictFlowDeps {
    stop(password: string | undefined): Promise<Event>;
    protect(mode: ProtectionMode, password: string | undefined): Promise<Event>;
    onBox(box: RestrictBox | undefined): void;
}

export interface RestrictFlow {
    open(): void;
    stop(password: string): Promise<void>;
    protect(mode: ProtectionMode, password: string, again: string): Promise<void>;
    /** The user has typed since the last answer. */
    typed(): void;
    close(): void;
}

export function createRestrictFlow(deps: RestrictFlowDeps): RestrictFlow {
    let box: RestrictBox | undefined;
    let sending = false;
    let opened = 0;

    const show = (next: RestrictBox | undefined): void => {
        box = next;
        deps.onBox(next);
    };
    const say = (error?: string): void => {
        if (box === undefined) return;
        const { asksPassword } = box;
        show(error === undefined ? { asksPassword } : { asksPassword, error });
    };

    const send = async (command: () => Promise<Event>): Promise<void> => {
        if (box === undefined || sending) return;
        const { asksPassword } = box;
        const mine = opened;
        sending = true;
        let answer: Event | undefined;
        try {
            answer = await command();
        } catch {
            /* The engine died in it. */
        }
        /* Closed meanwhile: nobody waits for this answer. */
        if (box === undefined || mine !== opened) return;
        sending = false;
        if (answer === undefined) {
            say(t('Nothing was changed because the editor restarted. Try again.'));
        } else if (answer.type !== 'ERROR') {
            show(undefined);
        } else if (answer.kind === 'WrongPassword') {
            if (asksPassword) say(t('That password is incorrect. Try again.'));
            else show({ asksPassword: true });
        } else {
            say(tEngine(stripCommandPrefix(answer.message)));
        }
    };

    return {
        open() {
            if (box !== undefined) return;
            opened += 1;
            sending = false;
            show({ asksPassword: false });
        },
        async stop(password) {
            if (box?.asksPassword && password === '') say(t('Type the password.'));
            else await send(() => deps.stop(password === '' ? undefined : password));
        },
        async protect(mode, password, again) {
            if (password === again) {
                await send(() => deps.protect(mode, password === '' ? undefined : password));
            } else if (again === '') say(t('Type the password a second time.'));
            else say(t('The passwords do not match.'));
        },
        typed() {
            if (box?.error !== undefined) say();
        },
        close() {
            show(undefined);
        },
    };
}
