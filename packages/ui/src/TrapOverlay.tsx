/**
 * TrapOverlay — full-screen modal that takes over when the engine
 * worker traps (WASM `unreachable` / `RuntimeError`).
 *
 * Subscribes to `Event::Trap { stack }`; when the recovery takes longer than
 * `PATIENCE_MS`, dims the editor surface, shows the stack trace, and offers
 * recovery actions. It goes away on `Event::Recovered`.
 *
 * Issue #98 — not at once: a recovery takes a second, and whoever is typing goes
 * on typing (the host keeps the keys for the next engine). A dialog that opens
 * under the fingers takes the keyboard away, and a space presses its button. A
 * second crash right after the first has no such grace: something is wrong then.
 *
 * Issue #330 — no button here may lose the document. A page reload is a
 * NEW session whose boot clears the IndexedDB event log, so:
 *   - "Reload engine" restarts the engine IN PLACE from the log
 *     (`engine.restartInPlace()` -> fresh canvas generation -> `recover()`);
 *   - "Reload page" first asks the client to carry the document across
 *     the reload (`engine.prepareCarryOver()`; the next boot recovers from
 *     the log once), and is not offered when the client cannot;
 *   - "Discard document" is the only action that drops the log, behind an
 *     explicit confirmation: it reloads WITHOUT a carry-over.
 * Hosts may override any action with the matching prop.
 *
 * Issue #683 — it is `role="alertdialog" aria-modal="true"`, so it behaves
 * like a modal: the `Dialog` focus trap (`focusTrap.ts`) seeds focus on
 * "Reload engine" (the safest action — it loses nothing), cycles Tab inside
 * the card and hands focus back through `focusEditorInput()` once the overlay
 * closes after `RECOVERED`. Escape is deliberately NOT bound: there is no
 * safe dismissal of a dead engine, and it must never reach the destructive
 * action. Arming "Discard document" moves focus back to the safe action, so
 * a held-down Enter cannot run straight through the two-step confirmation.
 */
import {
    createEffect,
    createSignal,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import { Portal } from 'solid-js/web';
import { useEngine } from '@nge/core';
import { createFocusTrap, seedFocus } from './focusTrap';
import { t } from './language';
import './TrapOverlay.css';

export interface TrapOverlayProps {
    /** Host override for "Reload engine". Default: the engine's
     *  `restartInPlace()`; the button is hidden when neither exists. */
    onReload?: () => void | Promise<void>;
    /** Host override for "Reload page". Default: `prepareCarryOver()` then
     *  `location.reload()`; hidden when the engine cannot carry the
     *  document across a reload. */
    onReloadPage?: () => void | Promise<void>;
    /** Host override for "Discard document" (default: a plain page reload,
     *  i.e. a new session, which clears the event log). */
    onDiscard?: () => void | Promise<void>;
}

/** How long a recovery may take before the dialog comes. */
export const PATIENCE_MS = 10_000;

export const TrapOverlay: Component<TrapOverlayProps> = (props) => {
    const engine = useEngine();
    const [stack, setStack] = createSignal<string | null>(null);
    const [busy, setBusy] = createSignal(false);
    const [confirmDiscard, setConfirmDiscard] = createSignal(false);
    let overlayEl: HTMLDivElement | undefined;

    createFocusTrap({
        active: () => stack() !== null,
        container: () => overlayEl,
    });

    /* The discard button is swapped for its confirmation (a different
       element), which drops the focus it held: put it back on the safe
       action rather than on the destructive one. */
    const armDiscard = () => {
        setConfirmDiscard(true);
        if (overlayEl) seedFocus(overlayEl);
    };

    createEffect(() => {
        let soon: ReturnType<typeof setTimeout> | undefined;
        let lastTrap = -Infinity;
        const unsub = engine.subscribe((evt) => {
            if (evt.type === 'TRAP') {
                const show = () => setStack(evt.stack || t('(no stack available)'));
                const again = performance.now() - lastTrap < PATIENCE_MS;
                lastTrap = performance.now();
                clearTimeout(soon);
                if (again) show();
                else soon = setTimeout(show, PATIENCE_MS);
            }
            if (evt.type === 'RECOVERED') {
                clearTimeout(soon);
                setStack(null);
                setConfirmDiscard(false);
            }
        });
        onCleanup(() => {
            unsub();
            clearTimeout(soon);
        });
    });

    const reloadEngine =
        props.onReload ?? (engine.restartInPlace ? () => engine.restartInPlace!() : undefined);
    const reloadPage =
        props.onReloadPage ??
        (engine.prepareCarryOver
            ? async () => {
                  await engine.prepareCarryOver!();
                  window.location.reload();
              }
            : undefined);
    const discard = props.onDiscard ?? (() => window.location.reload());

    const run = (action: () => void | Promise<void>) => async () => {
        setBusy(true);
        try {
            await action();
        } catch (e: unknown) {
            console.error('[trap-overlay] action failed', e);
        } finally {
            setBusy(false);
        }
    };

    const dismiss = () => setStack(null);

    return (
        <Show when={stack() !== null}>
            <Portal>
                <div
                    ref={overlayEl}
                    class="nge-trap"
                    role="alertdialog"
                    aria-modal="true"
                    aria-labelledby="nge-trap-title"
                    aria-describedby="nge-trap-lede"
                >
                    <div class="nge-trap__card">
                        <header class="nge-trap__head">
                            <span class="nge-trap__icon" aria-hidden="true">✕</span>
                            <h2 class="nge-trap__title" id="nge-trap-title">
                                {t('Engine crash')}
                            </h2>
                        </header>
                        <p class="nge-trap__lede" id="nge-trap-lede">
                            {t(
                                'The WASM engine trapped. Your document is kept in the IndexedDB event log and is being restored; nothing is cleared unless you choose to discard it.',
                            )}
                        </p>
                        {/* Focusable so a keyboard user can scroll a long stack. */}
                        <pre class="nge-trap__stack" role="region" tabIndex={0} aria-label={t('Stack trace')}>
                            {stack()}
                        </pre>
                        <footer class="nge-trap__actions">
                            <Show
                                when={confirmDiscard()}
                                fallback={
                                    <button
                                        class="nge-btn"
                                        type="button"
                                        disabled={busy()}
                                        onClick={armDiscard}
                                    >
                                        {t('Discard document')}
                                    </button>
                                }
                            >
                                <button
                                    class="nge-btn"
                                    type="button"
                                    disabled={busy()}
                                    onClick={run(discard)}
                                >
                                    {t('Confirm: discard unsaved changes')}
                                </button>
                            </Show>
                            <button class="nge-btn" type="button" onClick={dismiss}>
                                {t('Dismiss')}
                            </button>
                            <Show when={reloadPage}>
                                {(action) => (
                                    <button
                                        class="nge-btn"
                                        type="button"
                                        disabled={busy()}
                                        onClick={run(action())}
                                    >
                                        {t('Reload page (keeps document)')}
                                    </button>
                                )}
                            </Show>
                            <Show when={reloadEngine}>
                                {(action) => (
                                    <button
                                        class="nge-btn nge-btn--primary"
                                        type="button"
                                        autofocus
                                        disabled={busy()}
                                        onClick={run(action())}
                                    >
                                        {t('Reload engine')}
                                    </button>
                                )}
                            </Show>
                        </footer>
                    </div>
                </div>
            </Portal>
        </Show>
    );
};
