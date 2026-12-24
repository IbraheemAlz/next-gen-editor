/**
 * focusTrap — the modal focus trap shared by `Dialog` (issues #35/#49) and
 * `TrapOverlay` (issue #683): one implementation of "focus goes in when it
 * opens, Tab cycles inside, focus is handed back when it closes".
 *
 * While `active()`:
 *   - focus moves into the container: its `[autofocus]` element, else the
 *     first control inside `preferWithin` (a dialog's body — seeding on the
 *     header's × is valid but useless for keyboard-first forms), else the
 *     first focusable;
 *   - Tab / Shift+Tab cycle inside the container (and pull a focus that
 *     strayed outside back in);
 *   - on close, focus returns to whatever held it before opening, with
 *     `focusEditorInput()` as the fallback when that element is gone or out of
 *     sight (a folded ribbon), or nothing held it (a menu that closed as it
 *     opened the dialog). It stays in a dialog that opens as this one closes
 *     (issue #1058).
 *
 * Escape is NOT handled here: whether Escape dismisses is the owner's call
 * (`Dialog` closes on it; the crash overlay must never bind it).
 */
import { createEffect, onCleanup, type Accessor } from 'solid-js';
import { focusEditorInput } from './focus';

/* Everything a Tab press can land on inside the trapped chrome. */
export const FOCUSABLE =
    'a[href], button:not([disabled]), input:not([disabled]), ' +
    'select:not([disabled]), textarea:not([disabled]), ' +
    '[tabindex]:not([tabindex="-1"])';

export interface FocusTrapOptions {
    /** Is the trap armed (the modal open)? */
    active: Accessor<boolean>;
    /** The modal's chrome. Read when the trap arms, i.e. after the render. */
    container: () => HTMLElement | undefined;
    /** A selector inside the container whose first control is preferred over
     *  the chrome's own (a dialog's body over its header). */
    preferWithin?: string;
}

/** Put focus on the container's starting control (see the module doc). */
export function seedFocus(container: HTMLElement, preferWithin?: string): void {
    const wanted = ['[autofocus]', `${preferWithin ?? ''} :is(${FOCUSABLE})`, FOCUSABLE];
    for (const control of wanted.flatMap((w) => [...container.querySelectorAll<HTMLElement>(w)])) {
        control.focus();
        /* One that is closed or out of sight takes no focus: the keys would go
           on into the document under the dialog. */
        if (document.activeElement === control) return;
    }
}

export function createFocusTrap(options: FocusTrapOptions): void {
    createEffect(() => {
        if (!options.active()) return;
        const prev =
            document.activeElement instanceof HTMLElement
                ? document.activeElement
                : null;
        /* The effect runs post-render, so a Portal's DOM exists. */
        const root = options.container();
        if (root) seedFocus(root, options.preferWithin);

        const onTab = (e: KeyboardEvent) => {
            const el = options.container();
            if (e.key !== 'Tab' || !el) return;
            const items = Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(
                (item) => item.offsetParent !== null,
            );
            const first = items[0];
            const last = items[items.length - 1];
            if (!first || !last) return;
            const active = document.activeElement;
            const inside = active instanceof Node && el.contains(active);
            if (e.shiftKey && (active === first || !inside)) {
                e.preventDefault();
                last.focus();
            } else if (!e.shiftKey && (active === last || !inside)) {
                e.preventDefault();
                first.focus();
            }
        };
        window.addEventListener('keydown', onTab);
        onCleanup(() => {
            window.removeEventListener('keydown', onTab);
            /* Another dialog took this one's place: the focus is in it. This
               one may still stand there itself: a popup that is dropped whole
               is taken off the page after its clean-up. */
            const modal = document.activeElement?.closest('[aria-modal="true"]');
            if (modal && modal !== root) return;
            const holder = prev === document.body ? null : prev;
            holder?.focus();
            if (holder === null || document.activeElement !== holder) focusEditorInput();
        });
    });
}
