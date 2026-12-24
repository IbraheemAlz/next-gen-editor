/**
 * AlignmentButtons — left, center, right, justify, and the reading direction
 * of the paragraph.
 *
 * The document's alignment is logical (`Start` / `End`), a button and its key
 * (Ctrl+L / Ctrl+R) are a side of the PAGE: the left one is `Start` in a
 * left-to-right paragraph and `End` in a right-to-left one. The engine decides
 * that for each paragraph (issue #1200: one selection can hold both), and says
 * at which side all of them stand. So the buttons keep their places in a
 * mirrored shell too.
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
    side: Alignment;
    title: string;
    icon: IconName;
    shortcut: FormatShortcutId;
}

const PLACES: readonly Place[] = [
    { side: 'Left', title: 'Align left', icon: 'align-start', shortcut: 'align-left' },
    { side: 'Center', title: 'Center', icon: 'align-center', shortcut: 'align-center' },
    { side: 'Right', title: 'Align right', icon: 'align-end', shortcut: 'align-right' },
    { side: 'Justify', title: 'Justify', icon: 'align-justify', shortcut: 'align-justify' },
];

/** The accessible name says what the paragraphs get, whichever way they read;
 *  where some read one way and some the other, it is the side of the page. */
const nameOf = ({ side, title }: Place, direction: Direction | undefined): string => {
    if (side === 'Center') return t('Align center');
    if (side === 'Justify' || direction === undefined) return t(title);
    return (side === 'Left') === (direction === 'Ltr') ? t('Align start') : t('Align end');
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

    return (
        <div class="nge-align" dir="ltr" role="group" aria-label={t('Paragraph alignment')}>
            <For each={PLACES}>
                {(place) => {
                    const on = () => state.paragraphSpacing().align === place.side;
                    return (
                        <button
                            class="nge-btn nge-btn--icon nge-align__btn"
                            type="button"
                            aria-label={nameOf(place, state.paragraphDirection())}
                            aria-pressed={on()}
                            data-active={on()}
                            title={gate.title(withShortcut(t(place.title), place.shortcut))}
                            disabled={!ready() || gate.locked()}
                            onClick={() => void cmd.setParagraphAlign(place.side)}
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
    const keys = () => writesFromTheRight() || state.paragraphDirection() === 'Rtl';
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
