/**
 * EquationTools — the Equation tab (issue #898), there while the caret is in
 * an equation or one is selected, as in Word: the structures, each with its
 * empty places (`equations.json`), and how the equation stands. A structure
 * goes in at the engine's own caret; what was selected in the equation goes
 * into its first empty place. Tab walks through the places.
 */
import { For, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type EquationAlign,
    type EquationState,
} from '@nge/core';
import { createMenu } from './createMenu';
import { drawnEquation, STRUCTURES, type GalleryGroup } from './equationGallery';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import './Equation.css';

const Structure: Component<{ group: GalleryGroup }> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'insertEquation');

    const insert = (linear: string): void => {
        menu.close({ restoreFocus: false });
        focusEditorInput();
        void cmd.insertEquation(linear);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t(props.group.name)}
                title={gate.title(t(props.group.title))}
                disabled={gate.locked()}
                {...menu.trigger}
            >
                <span class="nge-equation__icon">{drawnEquation(props.group.look)}</span>
                <span class="nge-btn__word">{t(props.group.name)}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu nge-equation__structures" {...menu.list}>
                    <For each={props.group.items}>
                        {(item) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    onClick={() => insert(item.linear)}
                                >
                                    <span class="nge-equation__sample">
                                        {drawnEquation(item.look)}
                                    </span>
                                    <span>{t(item.name)}</span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};

export const EquationStructures: Component = () => (
    <For each={STRUCTURES}>{(group) => <Structure group={group} />}</For>
);

const ALIGNMENTS: readonly { id: EquationAlign; label: string }[] = [
    { id: 'CenterGroup', label: 'Centred as a group' },
    { id: 'Center', label: 'Centred' },
    { id: 'Left', label: 'Left' },
    { id: 'Right', label: 'Right' },
];

/** In the line of the text, or on a line of its own and where on that. */
export const EquationLayoutMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'setEquationLayout');

    const place = (display: boolean, align: EquationAlign): void => {
        menu.close({ restoreFocus: false });
        focusEditorInput();
        void cmd.setEquationLayout(display, align);
    };
    const Row: Component<{ on: boolean; label: string; onChoose: () => void }> = (row) => (
        <li role="none">
            <button
                role="menuitemradio"
                aria-checked={row.on}
                class="nge-menu__item"
                type="button"
                onClick={() => row.onChoose()}
            >
                {row.label}
            </button>
        </li>
    );
    const rows = (now: () => EquationState) => (
        <ul class="nge-menu" {...menu.list}>
            <Row
                on={!now().display}
                label={t('In the line of the text')}
                onChoose={() => place(false, now().align)}
            />
            <Row
                on={now().display}
                label={t('On a line of its own')}
                onChoose={() => place(true, now().align)}
            />
            <Show when={now().display}>
                <li role="separator" class="nge-menu__separator" />
                <For each={ALIGNMENTS}>
                    {(a) => (
                        <Row
                            on={now().align === a.id}
                            label={t(a.label)}
                            onChoose={() => place(true, a.id)}
                        />
                    )}
                </For>
            </Show>
        </ul>
    );

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={t('Place the equation')}
                title={gate.title(t('In the line of the text, or on a line of its own'))}
                disabled={gate.locked()}
                {...menu.trigger}
            >
                <Icon name="align-center" />
                <span class="nge-btn__word">{t('Place')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? state.equation() : undefined}>{(now) => rows(now)}</Show>
        </div>
    );
};
