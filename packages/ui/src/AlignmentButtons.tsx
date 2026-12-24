/**
 * AlignmentButtons — left, center, right, justify, and the reading direction
 * of the paragraph.
 *
 * The engine's alignment is logical (`Start` / `End`), a button and its key
 * (Ctrl+L / Ctrl+R) are a side of the PAGE: the left one is `Start` in a
 * left-to-right paragraph and `End` in a right-to-left one. So the buttons
 * keep their places in a mirrored shell too.
 */
import { For, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    withDirectionKey,
    withShortcut,
    writesFromTheRight,
    type Alignment,
    type Direction,
    type FormatShortcutId,
} from '@nge/core';
import { Icon, type IconName } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './AlignmentButtons.css';

interface Place {
    title: string;
    icon: IconName;
    shortcut: FormatShortcutId;
    /** What it is in a left-to-right paragraph, and in a right-to-left one. */
    value: (rtl: boolean) => Alignment;
}

const PLACES: readonly Place[] = [
    {
        title: 'Align left',
        icon: 'align-start',
        shortcut: 'align-left',
        value: (rtl) => (rtl ? 'End' : 'Start'),
    },
    { title: 'Center', icon: 'align-center', shortcut: 'align-center', value: () => 'Center' },
    {
        title: 'Align right',
        icon: 'align-end',
        shortcut: 'align-right',
        value: (rtl) => (rtl ? 'Start' : 'End'),
    },
    { title: 'Justify', icon: 'align-justify', shortcut: 'align-justify', value: () => 'Justify' },
];

/** Accessible names say what the paragraph gets, whichever way it reads. */
const NAMES: Partial<Record<Alignment, string>> = {
    Start: 'Align start',
    Center: 'Align center',
    End: 'Align end',
    Justify: 'Justify',
};

const DIRECTIONS: readonly { value: Direction; label: string; icon: IconName }[] = [
    { value: 'Ltr', label: 'Left to right', icon: 'ltr' },
    { value: 'Rtl', label: 'Right to left', icon: 'rtl' },
];

export const AlignmentButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const ready = () => state.selection() !== undefined;
    /* Issue #449 - refused by every protection mode. */
    const gate = protectionGate(state, 'setParagraphAlign');
    const rtl = () => state.paragraphDirection() === 'Rtl';

    return (
        <div class="nge-align" dir="ltr" role="group" aria-label={t('Paragraph alignment')}>
            <For each={PLACES}>
                {(place) => {
                    const value = () => place.value(rtl());
                    const on = () => state.paragraphAlignment() === value();
                    return (
                        <button
                            class="nge-btn nge-btn--icon nge-align__btn"
                            type="button"
                            aria-label={t(NAMES[value()] ?? place.title)}
                            aria-pressed={on()}
                            data-active={on()}
                            title={gate.title(withShortcut(t(place.title), place.shortcut))}
                            disabled={!ready() || gate.locked()}
                            onClick={() => void cmd.setParagraphAlign(value())}
                        >
                            <Icon name={place.icon} />
                        </button>
                    );
                }}
            </For>
        </div>
    );
};

export const DirectionButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'setParagraphDirection');
    /* The keys are there only for somebody who writes from right to left. */
    const keys = () =>
        writesFromTheRight(navigator.languages) || state.paragraphDirection() === 'Rtl';
    const title = (label: string, to: Direction): string =>
        gate.title(keys() ? withDirectionKey(label, to) : label);

    return (
        <div class="nge-align" dir="ltr" role="group" aria-label={t('Paragraph direction')}>
            <For each={DIRECTIONS}>
                {(direction) => {
                    const on = () => state.paragraphDirection() === direction.value;
                    return (
                        <button
                            class="nge-btn nge-btn--icon nge-align__btn"
                            type="button"
                            aria-label={t(direction.label)}
                            aria-pressed={on()}
                            data-active={on()}
                            title={title(t(direction.label), direction.value)}
                            disabled={state.selection() === undefined || gate.locked()}
                            onClick={() => void cmd.setParagraphDirection(direction.value)}
                        >
                            <Icon name={direction.icon} />
                        </button>
                    );
                }}
            </For>
        </div>
    );
};
