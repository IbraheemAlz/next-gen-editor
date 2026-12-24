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
 *   - a group of choices is one stop for both, its chosen one (issue #1371);
 *   - on close, the keys are the document's, whoever opened it (issue #1444);
 *     a box somebody was writing in and a dialog below get them back
 *     (`getsKeysBack`), unless they are gone or out of sight. They stay in a
 *     dialog that opens as this one closes (issue #1058).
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

/** What makes radio buttons one group, and which of them is chosen. */
export interface Choice {
    readonly name: string;
    readonly form: unknown;
    readonly checked: boolean;
}

/** Where the keys come into the group of `choice`: at its chosen one, as with
 *  Tab in the browser, else at its first. `choices` in the order of the page;
 *  one without a name stands alone. */
export function entrance<T extends Choice>(choice: T, choices: readonly T[]): T {
    if (choice.name === '') return choice;
    const group = choices.filter((c) => c.name === choice.name && c.form === choice.form);
    return group.find((c) => c.checked) ?? group[0] ?? choice;
}

/** Who had the focus when the trap closed on it. */
export interface Holder {
    readonly tagName: string;
    readonly type?: string;
    readonly isContentEditable: boolean;
    closest(selector: string): unknown;
}

/** Inputs nobody writes in. */
const NOT_WRITTEN_IN = /^(button|submit|reset|image|checkbox|radio|range|color|file)$/;

/** Does `holder` get the keys back? A box somebody was writing in does, and
 *  whoever stands in a dialog below. A button has done its work: on it the next
 *  letters would be lost, and a space would open the dialog again. */
export function getsKeysBack(holder: Holder): boolean {
    const writes =
        holder.isContentEditable ||
        holder.tagName === 'TEXTAREA' ||
        (holder.tagName === 'INPUT' && !NOT_WRITTEN_IN.test(holder.type ?? 'text'));
    return writes || holder.closest('[aria-modal="true"]') !== null;
}

/** The stop `control` belongs to: itself, or the entrance of its group. */
function stopOf(control: HTMLElement, container: HTMLElement): HTMLElement {
    if (!(control instanceof HTMLInputElement) || control.type !== 'radio') return control;
    const open = 'input[type="radio"]:not([disabled])';
    return entrance(control, [...container.querySelectorAll<HTMLInputElement>(open)]);
}

/** Put focus on the container's starting control (see the module doc). */
export function seedFocus(container: HTMLElement, preferWithin?: string): void {
    const wanted = ['[autofocus]', `${preferWithin ?? ''} :is(${FOCUSABLE})`, FOCUSABLE];
    for (const found of wanted.flatMap((w) => [...container.querySelectorAll<HTMLElement>(w)])) {
        const control = stopOf(found, container);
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
        /* A dialog that reads the document as it opens shows what is chosen
           only behind this round of effects. */
        queueMicrotask(() => {
            const at = document.activeElement;
            if (at instanceof HTMLElement && root?.contains(at)) stopOf(at, root).focus();
        });

        const onTab = (e: KeyboardEvent) => {
            const el = options.container();
            if (e.key !== 'Tab' || !el) return;
            const stops = Array.from(el.querySelectorAll<HTMLElement>(FOCUSABLE))
                .filter((item) => item.offsetParent !== null)
                .map((item) => stopOf(item, el));
            const first = stops[0];
            const last = stops[stops.length - 1];
            if (!first || !last) return;
            const active = document.activeElement;
            const inside = active instanceof Node && el.contains(active);
            const at = active instanceof HTMLElement ? stopOf(active, el) : active;
            if (e.shiftKey && (at === first || !inside)) {
                e.preventDefault();
                last.focus();
            } else if (!e.shiftKey && (at === last || !inside)) {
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
            const holder = prev !== null && getsKeysBack(prev) ? prev : null;
            /* The document's stands at the caret, which one may have scrolled
               away from (issue #510). */
            holder?.focus({ preventScroll: true });
            if (holder === null || document.activeElement !== holder) focusEditorInput();
        });
    });
}
