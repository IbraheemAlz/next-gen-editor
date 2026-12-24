/**
 * The View tab's own switches (issue #863): the ruler, and the colours of the
 * controls around the document. The zoom is `ZoomControls`, the headings are
 * `NavigationPane`.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { keep, kept } from './browserStore';
import { createMenu } from './createMenu';
import { Chevron, Icon, Tick, type IconName } from './icons';
import { t } from './language';
import { chooseTheme, themeChoice, type ThemeChoice } from './theme';

const RULER = 'nge.ruler';
const [ruler, setRuler] = createSignal(true);

/** Whether the host shows the ruler. */
export const rulerShown = ruler;

/** Take up what this browser kept; a host calls it once, as it starts. */
export function startRuler(): void {
    setRuler(kept('local', RULER) !== 'off');
}

export const RulerButton: Component = () => (
    <button
        class="nge-btn"
        type="button"
        title={t('The ruler above the page: indents and tab stops')}
        aria-pressed={ruler()}
        data-active={ruler()}
        onClick={() => {
            setRuler(!ruler());
            keep('local', RULER, ruler() ? undefined : 'off');
        }}
    >
        <Icon name="ruler" />
        <span class="nge-btn__word">{t('Ruler')}</span>
    </button>
);

const THEMES: readonly { choice: ThemeChoice; icon: IconName; word: string }[] = [
    { choice: 'light', icon: 'light-mode', word: 'Light' },
    { choice: 'dark', icon: 'dark-mode', word: 'Dark' },
    { choice: 'system', icon: 'system-mode', word: 'Same as system' },
];

export const ThemeMenu: Component = () => {
    const menu = createMenu();
    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={t('Light or dark controls; the page stays white')}
                {...menu.trigger}
            >
                <Icon name="dark-mode" />
                <span class="nge-btn__word">{t('Dark Mode')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={THEMES}>
                        {(theme) => (
                            <li role="none">
                                <button
                                    role="menuitemradio"
                                    aria-checked={themeChoice() === theme.choice}
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => {
                                        menu.close();
                                        chooseTheme(theme.choice);
                                    }}
                                >
                                    <Tick on={themeChoice() === theme.choice} />
                                    <Icon name={theme.icon} />
                                    {t(theme.word)}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
