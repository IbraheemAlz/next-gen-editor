/**
 * createPopover — the box of mixed controls that hangs from a button (colours,
 * symbols, table styles, a comment draft): a `role="dialog"` that is not
 * modal, the way `createMenu` is the one menu and `Dialog` the one modal.
 *
 *   - the trigger carries `aria-haspopup="dialog"` / `aria-expanded`;
 *   - the box stays inside the window (`keepInWindow`), also while that changes;
 *   - Escape closes it wherever the focus is: opened with the mouse, the
 *     document kept it, and there Escape would leave the header instead. What
 *     is open inside the box closes first;
 *   - a press outside closes it and decides itself where the focus goes;
 *   - it goes with the row of the ribbon it hangs from (`popupHost.ts`).
 *
 * Usage — spread both onto the elements you own, and name the box:
 *
 *   const popover = createPopover();
 *   <button class="…" {...popover.trigger}>…</button>
 *   <Show when={popover.open()}>
 *     <div class="nge-popover" aria-label="…" {...popover.box}>…</div>
 *   </Show>
 */
import { createEffect, createSignal, onCleanup, untrack, type Accessor } from 'solid-js';
import { focusEditorInput } from './focus';
import { keepInWindow } from './keepInWindow';
import { closeWithHost } from './popupHost';

/** Who has the focus once the box is gone; `leave`: whoever has it. */
export type FocusAfter = 'document' | 'trigger' | 'leave';

export interface PopoverOptions {
    /** The box is there: put the focus into it. */
    onOpen?: (box: HTMLElement) => void;
    /** Whom Escape gives the focus of the box to. Default: the document. */
    escapeTo?: FocusAfter;
}

export interface PopoverController {
    readonly open: Accessor<boolean>;
    show(): void;
    /** Default: the document has the focus afterwards. */
    close(focus?: FocusAfter): void;
    toggle(): void;
    readonly trigger: {
        ref: (el: HTMLElement) => void;
        'aria-haspopup': 'dialog';
        readonly 'aria-expanded': boolean;
        onClick: () => void;
    };
    readonly box: {
        ref: (el: HTMLElement) => void;
        role: 'dialog';
    };
}

export function createPopover(options: PopoverOptions = {}): PopoverController {
    const [open, setOpen] = createSignal(false);
    let trigger: HTMLElement | undefined;
    let box: HTMLElement | undefined;

    const show = () => setOpen(true);
    const close = (focus: FocusAfter = 'document') => {
        if (!untrack(open)) return;
        setOpen(false);
        if (focus === 'document') focusEditorInput();
        else if (focus === 'trigger') trigger?.focus();
    };
    const toggle = () => (open() ? close() : show());
    closeWithHost(() => close('leave'));

    createEffect(() => {
        if (!open() || !box) return;
        const shown = box;
        const place = () => keepInWindow(shown);
        place();
        untrack(() => options.onOpen?.(shown));
        const onPointerDown = (e: PointerEvent) => {
            const at = e.target;
            if (at instanceof Node && (shown.contains(at) || trigger?.contains(at))) return;
            close('leave');
        };
        const onKey = (e: KeyboardEvent) => {
            if (e.key !== 'Escape' || e.isComposing || e.defaultPrevented) return;
            const at = e.target instanceof Element ? e.target : document.body;
            /* A list in the box, or a dialog over the page, has its own Escape. */
            const own = at.closest('[role="menu"], [role="dialog"]');
            if (own !== null && own !== shown) return;
            e.preventDefault();
            e.stopPropagation();
            close(shown.contains(at) ? options.escapeTo : 'leave');
        };
        document.addEventListener('pointerdown', onPointerDown, true);
        /* On the window: before the "…" box of the ribbon this one may be in. */
        window.addEventListener('keydown', onKey, true);
        window.addEventListener('resize', place);
        onCleanup(() => {
            document.removeEventListener('pointerdown', onPointerDown, true);
            window.removeEventListener('keydown', onKey, true);
            window.removeEventListener('resize', place);
        });
    });

    return {
        open,
        show,
        close,
        toggle,
        trigger: {
            ref: (el) => (trigger = el),
            'aria-haspopup': 'dialog',
            get 'aria-expanded'() {
                return open();
            },
            onClick: toggle,
        },
        box: {
            ref: (el) => (box = el),
            role: 'dialog',
        },
    };
}
