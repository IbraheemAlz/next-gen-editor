/**
 * SettingsMenu — gear-icon popover with engine lifecycle controls.
 *
 * Active renderer (Canvas2D / Vello) is shown, and - issue #428 - switchable
 * IN PLACE when the engine offers `setRenderer` (`cmd.canSetRenderer`): the
 * #270 retire-respawn path restarts the engine as a recovery generation, so
 * the document, selection, undo history and zoom survive and the page never
 * reloads. (The old `?renderer=` URL toggle was never honoured by the
 * interactive app and is gone.) An engine without `setRenderer` shows the
 * active renderer only.
 *
 * Toggle Dev HUD action mirrors the `Ctrl+Shift+D` shortcut so the
 * keyboard-averse can still find it. The HUD itself owns its
 * visibility signal; the SettingsMenu fires a `CustomEvent` on
 * `window` that the HUD subscribes to.
 *
 * Issue #682 / #685 - a real `role="menu"` on the shared `createMenu`
 * primitive: the trigger announces `aria-haspopup="menu"`, every action is
 * a `menuitem` (the telemetry opt-in a `menuitemcheckbox`, so it is
 * operable like the rest instead of a form field inside a menu), the
 * sections are `role="group"`s and the explanatory text is tied to its
 * item with `aria-describedby`. Picking a renderer leaves the menu open (the
 * switch restarts the engine and the user watches the result).
 */
import { createSignal, createUniqueId, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, useEngine, useTelemetryConfig } from '@nge/core';
import { createMenu } from './createMenu';
import './SettingsMenu.css';

export const SettingsMenu: Component = () => {
    const engine = useEngine();
    const telemetry = useTelemetryConfig();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [switching, setSwitching] = createSignal(false);
    const menu = createMenu();
    const ids = {
        renderer: createUniqueId(),
        rendererCurrent: createUniqueId(),
        rendererHint: createUniqueId(),
        diagnostics: createUniqueId(),
        coi: createUniqueId(),
        telemetry: createUniqueId(),
        telemetryHint: createUniqueId(),
    };

    const switchRenderer = async (target: 'vello' | 'canvas2d') => {
        setSwitching(true);
        try {
            await cmd.setRenderer(target);
        } catch (e: unknown) {
            console.error('[settings] renderer switch failed', e);
        } finally {
            setSwitching(false);
        }
    };

    const toggleHud = () => {
        window.dispatchEvent(new CustomEvent('nge-toggle-hud'));
        menu.close();
    };

    /* Reads the engine's live value (the editor-state signal is seeded at
     * mount, possibly before INIT answered) but also tracks that signal and
     * `switching`, so the buttons re-evaluate on the `RECOVERED` re-report
     * and when an in-place switch settles. */
    const isVello = () => {
        state.renderer();
        switching();
        return engine.renderer === 'vello';
    };

    return (
        <div class="nge-settings">
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label="Settings"
                title="Settings"
                {...menu.trigger}
            >
                ⚙
            </button>
            <Show when={menu.open()}>
                <div class="nge-settings__menu" {...menu.list}>
                    <div
                        class="nge-settings__section"
                        role="group"
                        aria-labelledby={ids.renderer}
                    >
                        <div class="nge-settings__heading" id={ids.renderer}>
                            Renderer
                        </div>
                        <div class="nge-settings__row">
                            <span class="nge-settings__current" id={ids.rendererCurrent}>
                                Active: <strong>{isVello() ? 'Vello (WebGPU)' : 'Canvas2D'}</strong>
                            </span>
                        </div>
                        <Show when={cmd.canSetRenderer}>
                            <div class="nge-settings__row" role="none">
                                <button
                                    class="nge-btn nge-settings__action"
                                    type="button"
                                    role="menuitem"
                                    aria-describedby={`${ids.rendererCurrent} ${ids.rendererHint}`}
                                    data-nge-renderer-target="vello"
                                    disabled={isVello() || switching()}
                                    onClick={() => void switchRenderer('vello')}
                                >
                                    Switch to Vello…
                                </button>
                                <button
                                    class="nge-btn nge-settings__action"
                                    type="button"
                                    role="menuitem"
                                    aria-describedby={`${ids.rendererCurrent} ${ids.rendererHint}`}
                                    data-nge-renderer-target="canvas2d"
                                    disabled={!isVello() || switching()}
                                    onClick={() => void switchRenderer('canvas2d')}
                                >
                                    Switch to Canvas2D…
                                </button>
                            </div>
                            <div class="nge-settings__hint" id={ids.rendererHint}>
                                Switching restarts the engine in place; your
                                document, selection and undo history are kept.
                            </div>
                        </Show>
                    </div>

                    <div class="nge-settings__separator" role="separator" />

                    <div
                        class="nge-settings__section"
                        role="group"
                        aria-labelledby={ids.diagnostics}
                    >
                        <div class="nge-settings__heading" id={ids.diagnostics}>
                            Diagnostics
                        </div>
                        <div class="nge-settings__row" role="none">
                            <button
                                class="nge-btn nge-settings__action"
                                type="button"
                                role="menuitem"
                                aria-describedby={ids.coi}
                                onClick={toggleHud}
                            >
                                Toggle Dev HUD (Ctrl+Shift+D)
                            </button>
                        </div>
                        <div class="nge-settings__hint" id={ids.coi}>
                            COI: <strong>{engine.crossOriginIsolated ? 'on' : 'off'}</strong>
                        </div>
                    </div>

                    <div class="nge-settings__separator" role="separator" />

                    <div
                        class="nge-settings__section"
                        role="group"
                        aria-labelledby={ids.telemetry}
                    >
                        <div class="nge-settings__heading" id={ids.telemetry}>
                            Telemetry
                        </div>
                        <div class="nge-settings__row" role="none">
                            <button
                                class="nge-btn nge-settings__action nge-settings__check"
                                type="button"
                                role="menuitemcheckbox"
                                aria-checked={telemetry.enabled()}
                                aria-describedby={ids.telemetryHint}
                                onClick={() => telemetry.setEnabled(!telemetry.enabled())}
                            >
                                <span class="nge-settings__box" aria-hidden="true">
                                    {telemetry.enabled() ? '☑' : '☐'}
                                </span>
                                <span>Share anonymous performance telemetry</span>
                            </button>
                        </div>
                        <div class="nge-settings__hint" id={ids.telemetryHint}>
                            Opt-in only, off by default. Never carries document
                            content or personal data — see Issue #86.
                        </div>
                    </div>
                </div>
            </Show>
        </div>
    );
};
