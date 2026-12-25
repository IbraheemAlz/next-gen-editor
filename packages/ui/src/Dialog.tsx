/**
 * Dialog — modal primitive built on solid-js/web `<Portal>`.
 *
 * Renders backdrop + chrome at document.body level so the modal is
 * never clipped by the editor surface's z-index stack. ESC dismisses, and so
 * does a press on the backdrop while nothing was entered (issue #1164); pass
 * a tabbable element in the body with `autofocus` for keyboard-first flows.
 *
 * Composition slots:
 *   - `title` (string) — header text + close button row
 *   - `children` — body content
 *   - `footer` (JSX) — action button row pinned to the bottom
 *
 * Strict CSS namespace: `.nge-dialog-overlay` + `.nge-dialog`. Theme
 * tokens drive every visual constant; no external UI library.
 */
import {
    createEffect,
    onCleanup,
    Show,
    type JSX,
    type ParentComponent,
} from 'solid-js';
import { Portal } from 'solid-js/web';
import { keysBehindFor, useEngine } from '@nge/core';
import { choosesSomething } from './dialogEntry';
import { createFocusTrap } from './focusTrap';
import { t } from './language';
import { numberKeys } from './numberKeys';
import './Dialog.css';

export interface DialogProps {
    open: boolean;
    title: string;
    onClose: () => void;
    /** Optional footer slot — pinned action row. */
    footer?: JSX.Element | undefined;
    /** Width preset. `sm` = 320, `md` = 480, `lg` = 640. Default `md`. */
    size?: 'sm' | 'md' | 'lg' | undefined;
    /** Whether ESC closes. Default true. */
    dismissOnEsc?: boolean | undefined;
    /** Whether a press on the backdrop closes. Default: until something is
     *  typed or chosen in the dialog, which a slip of the mouse must not throw
     *  away. */
    dismissOnBackdrop?: boolean | undefined;
    /** ARIA-labelled body description, optional. */
    description?: string | undefined;
}

export const Dialog: ParentComponent<DialogProps> = (props) => {
    const engine = useEngine();
    let dialogEl: HTMLDivElement | undefined;

    /* Focus trap (issues #35/#49): seed focus into the body's `autofocus`
       element (or its first control), keep Tab cycling inside the chrome and
       hand focus back on close. Shared with the crash overlay (issue #683),
       so there is ONE trap — see `focusTrap.ts`. */
    createFocusTrap({
        active: () => props.open,
        container: () => dialogEl,
        preferWithin: '.nge-dialog__body',
        behind: () => keysBehindFor(engine).lend(),
    });

    /* ESC handler. Bound only while the dialog is open. */
    createEffect(() => {
        if (!props.open) return;
        if (props.dismissOnEsc === false) return;
        const handler = (e: KeyboardEvent) => {
            /* While an input method writes, the key is about its letters. */
            if (e.key === 'Escape' && !e.isComposing) {
                e.preventDefault();
                props.onClose();
            }
        };
        window.addEventListener('keydown', handler);
        onCleanup(() => window.removeEventListener('keydown', handler));
    });

    /* Lock body scroll while open so the page behind the modal
     * doesn't drift if the user wheels. */
    createEffect(() => {
        if (!props.open) return;
        const prev = document.body.style.overflow;
        document.body.style.overflow = 'hidden';
        onCleanup(() => {
            document.body.style.overflow = prev;
        });
    });

    let entered = false;
    createEffect(() => {
        if (props.open) entered = false;
    });

    const onBackdropMouseDown = (e: MouseEvent) => {
        /* Only fire when the press starts on the backdrop itself
         * (target === currentTarget) — a click that began inside the
         * chrome but ended outside should NOT close. */
        if (e.target !== e.currentTarget) return;
        if (props.dismissOnBackdrop ?? !entered) props.onClose();
        /* The box one types in keeps the focus. */
        else e.preventDefault();
    };

    const sizeClass = () => `nge-dialog--${props.size ?? 'md'}`;

    return (
        <Show when={props.open}>
            <Portal>
                <div
                    class="nge-dialog-overlay"
                    onMouseDown={onBackdropMouseDown}
                    onBeforeInput={numberKeys}
                    onInput={() => (entered = true)}
                >
                    <div
                        ref={dialogEl}
                        class={`nge-dialog ${sizeClass()}`}
                        role="dialog"
                        aria-modal="true"
                        aria-labelledby="nge-dialog-title"
                        aria-describedby={props.description ? 'nge-dialog-desc' : undefined}
                    >
                        <header class="nge-dialog__head">
                            <h2 class="nge-dialog__title" id="nge-dialog-title">
                                {props.title}
                            </h2>
                            <button
                                class="nge-dialog__close"
                                type="button"
                                aria-label={t('Close dialog')}
                                onClick={props.onClose}
                            >
                                ×
                            </button>
                        </header>
                        <Show when={props.description}>
                            <p class="nge-dialog__desc" id="nge-dialog-desc">
                                {props.description}
                            </p>
                        </Show>
                        <div
                            class="nge-dialog__body"
                            onClick={(e) => {
                                if (choosesSomething(e.target)) entered = true;
                            }}
                        >
                            {props.children}
                        </div>
                        <Show when={props.footer}>
                            <footer class="nge-dialog__footer">{props.footer}</footer>
                        </Show>
                    </div>
                </div>
            </Portal>
        </Show>
    );
};
