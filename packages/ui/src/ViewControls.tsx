/**
 * The View tab's own switches (issue #863): the ruler, the formatting marks,
 * hidden text and the colours of the controls around the document. The zoom is
 * `ZoomControls`, the headings are `NavigationPane`.
 */
import { createEffect, createSignal, For, on, onCleanup, Show, type Component } from 'solid-js';
import { createEditorCommands, onUiRequest, useEngine, withShortcut } from '@nge/core';
import { keep, kept } from './browserStore';
import { createMenu } from './createMenu';
import {
    formattingMarksShown,
    hiddenTextShown,
    nameBreaksAgain,
    turnFormattingMarks,
    turnHiddenText,
} from './formattingMarks';
import { Chevron, Icon, Tick, type IconName } from './icons';
import { interfaceLanguage, t } from './language';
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

/** Issue #1261 — its key asks for it too. */
export const FormattingMarksButton: Component = () => {
    const cmd = createEditorCommands();
    const turn = (): void => void turnFormattingMarks(cmd);
    onCleanup(onUiRequest(useEngine(), 'formatting-marks', turn));
    /* The names of the breaks stand on the page. */
    createEffect(on(interfaceLanguage, () => void nameBreaksAgain(cmd), { defer: true }));
    return (
        <button
            class="nge-btn"
            type="button"
            title={withShortcut(
                t('Breaks, spaces, tabs, paragraph ends and hidden text on the page; never printed'),
                'formatting-marks',
            )}
            aria-pressed={formattingMarksShown()}
            data-active={formattingMarksShown()}
            onClick={turn}
        >
            <Icon name="formatting-marks" />
            <span class="nge-btn__word">{t('Formatting Marks')}</span>
        </button>
    );
};

/** Issue #910 — hidden text without the marks. With them it shows anyway, and
 *  the button says so. */
export const HiddenTextButton: Component = () => {
    const cmd = createEditorCommands();
    return (
        <button
            class="nge-btn"
            type="button"
            title={
                formattingMarksShown()
                    ? t('Hidden text shows with the formatting marks')
                    : t('Hidden text on the page, over a dotted line; never printed')
            }
            aria-pressed={hiddenTextShown()}
            data-active={hiddenTextShown()}
            disabled={formattingMarksShown()}
            onClick={() => void turnHiddenText(cmd)}
        >
            <Icon name="hidden-text" />
            <span class="nge-btn__word">{t('Hidden Text')}</span>
        </button>
    );
};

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
