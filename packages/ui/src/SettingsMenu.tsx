/**
 * SettingsMenu — the gear at the end of the status bar.
 *
 * Every user finds the list of the keys (issue #1187, also on F1), screen reader
 * support (issue #1322), the language of the interface (issue #454), their name
 * on comments and changes (issue #1169) and the telemetry opt-in here (issue
 * #86). What only somebody working
 * on the editor needs is behind the host's `debugSurfaces` (issue #863): which
 * renderer is active and - issue #428 - the switch to the other one IN PLACE
 * when the engine offers `setRenderer` (`cmd.canSetRenderer`): the #270
 * retire-respawn path restarts the engine as a recovery generation, so the
 * document, selection, undo history and zoom survive and the page never
 * reloads; and the Dev HUD, also on `Ctrl+Shift+D`. The HUD itself owns its
 * visibility signal; the menu fires a `CustomEvent` on `window` that the HUD
 * subscribes to.
 *
 * Issue #682 / #685 - a real `role="menu"` on the shared `createMenu`
 * primitive: the sections are `role="group"`s and the explanatory text is tied
 * to its item with `aria-describedby`. Picking a renderer leaves the menu open
 * (the switch restarts the engine and the user watches the result).
 */
import {
    createSignal,
    createUniqueId,
    onCleanup,
    onMount,
    Show,
    type Component,
} from 'solid-js';
import {
    chordLabel,
    createEditorCommands,
    createEditorState,
    interfaceLanguage,
    useDebugSurfaces,
    useEngine,
    useTelemetryConfig,
} from '@nge/core';
import { CARET_READING_KEY, caretReading, switchCaretReading } from './caretReading';
import { createMenu } from './createMenu';
import { Icon, Tick } from './icons';
import { KEY_LIST_KEY } from './keyList';
import { KeysDialog } from './KeysDialog';
import { chooseLanguage, t } from './language';
import { reviewerName } from './reviewer';
import { ReviewerDialog } from './ReviewerDialog';
import './SettingsMenu.css';

export const SettingsMenu: Component = () => {
    const telemetry = useTelemetryConfig();
    const debug = useDebugSurfaces();
    const menu = createMenu();
    const hint = createUniqueId();
    const [naming, setNaming] = createSignal(false);

    /* Issue #1187 - F1 from anywhere, never the browser's own help. */
    const [keys, setKeys] = createSignal(false);
    onMount(() => {
        const onKey = (e: KeyboardEvent) => {
            if (e.key !== 'F1' || e.ctrlKey || e.metaKey || e.altKey || e.shiftKey) return;
            e.preventDefault();
            if (document.querySelector('[aria-modal="true"]') === null) setKeys(true);
        };
        document.addEventListener('keydown', onKey, true);
        onCleanup(() => document.removeEventListener('keydown', onKey, true));
    });

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Settings')}
                title={t('Settings')}
                {...menu.trigger}
            >
                <Icon name="settings" size={16} />
            </button>
            <Show when={menu.open()}>
                <div class="nge-menu nge-settings__menu" {...menu.list}>
                    <Show when={debug}>
                        <RendererItems />
                        <div class="nge-menu__separator" role="separator" />
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitem"
                            onClick={() => {
                                window.dispatchEvent(new CustomEvent('nge-toggle-hud'));
                                menu.close();
                            }}
                        >
                            <Tick on={false} />
                            Toggle Dev HUD
                            <kbd class="nge-menu__aside">Ctrl+Shift+D</kbd>
                        </button>
                        <div class="nge-menu__separator" role="separator" />
                    </Show>
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitem"
                        onClick={() => {
                            menu.close();
                            setKeys(true);
                        }}
                    >
                        <Tick on={false} />
                        {t('Keyboard shortcuts')}…
                        <kbd class="nge-menu__aside">{chordLabel(KEY_LIST_KEY)}</kbd>
                    </button>
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitemcheckbox"
                        aria-checked={caretReading()}
                        aria-labelledby={`${hint}-reading`}
                        aria-describedby={`${hint}-reads`}
                        onClick={switchCaretReading}
                    >
                        <Tick on={caretReading()} />
                        <span>
                            <span id={`${hint}-reading`}>{t('Screen reader support')}</span>
                            <span class="nge-menu__hint" id={`${hint}-reads`}>
                                {t(
                                    'Says the letter, word or line the caret comes to, what was selected, and where a table, a list or a link begins.',
                                )}
                            </span>
                        </span>
                        <kbd class="nge-menu__aside">{chordLabel(CARET_READING_KEY)}</kbd>
                    </button>
                    <div class="nge-menu__separator" role="separator" />
                    <div role="group" aria-labelledby={`${hint}-language`}>
                        <div class="nge-menu__heading" id={`${hint}-language`}>
                            {t('Language of the interface')}
                        </div>
                        {LANGUAGES.map((language) => (
                            <button
                                class="nge-menu__item"
                                type="button"
                                role="menuitemradio"
                                aria-checked={interfaceLanguage() === language.id}
                                onClick={() => {
                                    chooseLanguage(language.id);
                                    menu.close();
                                }}
                            >
                                <Tick on={interfaceLanguage() === language.id} />
                                <span lang={language.id} dir="auto">
                                    {language.name}
                                </span>
                            </button>
                        ))}
                    </div>
                    <div class="nge-menu__separator" role="separator" />
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitem"
                        title={t('The name on your comments, answers and recorded changes')}
                        onClick={() => {
                            menu.close();
                            setNaming(true);
                        }}
                    >
                        <Tick on={false} />
                        {t('Your name…')}
                        <bdi class="nge-menu__aside">{reviewerName()}</bdi>
                    </button>
                    <div class="nge-menu__separator" role="separator" />
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitemcheckbox"
                        aria-checked={telemetry.enabled()}
                        aria-labelledby={`${hint}-name`}
                        aria-describedby={hint}
                        onClick={() => telemetry.setEnabled(!telemetry.enabled())}
                    >
                        <Tick on={telemetry.enabled()} />
                        <span>
                            <span id={`${hint}-name`}>
                                {t('Share anonymous performance telemetry')}
                            </span>
                            <span class="nge-menu__hint" id={hint}>
                                {t(
                                    'Off until you switch it on. It never carries the text of a document or personal data.',
                                )}
                            </span>
                        </span>
                    </button>
                </div>
            </Show>
            <KeysDialog open={keys()} onClose={() => setKeys(false)} />
            <ReviewerDialog open={naming()} onClose={() => setNaming(false)} />
        </div>
    );
};

/** Each in its own words, so everybody finds theirs. */
const LANGUAGES = [
    { id: 'en', name: 'English' },
    { id: 'ar', name: 'العربية' },
] as const;

const RENDERERS = [
    { target: 'vello', name: 'Vello' },
    { target: 'canvas2d', name: 'Canvas2D' },
] as const;

const RendererItems: Component = () => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [switching, setSwitching] = createSignal(false);
    const ids = { heading: createUniqueId(), hint: createUniqueId() };

    const switchTo = async (target: 'vello' | 'canvas2d') => {
        setSwitching(true);
        try {
            await cmd.setRenderer(target);
        } catch (e: unknown) {
            console.error('[settings] renderer switch failed', e);
        } finally {
            setSwitching(false);
        }
    };

    /* Reads the engine's live value (the editor-state signal is seeded at
     * mount, possibly before INIT answered) but also tracks that signal and
     * `switching`, so the buttons re-evaluate on the `RECOVERED` re-report
     * and when an in-place switch settles. */
    const active = () => {
        state.renderer();
        switching();
        return engine.renderer === 'vello' ? 'vello' : 'canvas2d';
    };

    return (
        <div role="group" aria-labelledby={ids.heading}>
            <div class="nge-menu__heading" id={ids.heading}>
                Active renderer: {active() === 'vello' ? 'Vello (WebGPU)' : 'Canvas2D'}
            </div>
            <Show when={cmd.canSetRenderer}>
                {RENDERERS.map((renderer) => (
                    <button
                        class="nge-menu__item"
                        type="button"
                        role="menuitem"
                        aria-describedby={ids.hint}
                        data-nge-renderer-target={renderer.target}
                        disabled={active() === renderer.target || switching()}
                        onClick={() => void switchTo(renderer.target)}
                    >
                        <Tick on={active() === renderer.target} />
                        Switch to {renderer.name}…
                    </button>
                ))}
                <div class="nge-menu__hint nge-settings__note" id={ids.hint}>
                    Restarts the engine in place; the document, the selection and the undo
                    history are kept. The next start uses the same renderer.
                </div>
            </Show>
            <div class="nge-menu__hint nge-settings__note">
                Cross-origin isolated: {engine.crossOriginIsolated ? 'yes' : 'no'}
            </div>
        </div>
    );
};
