/**
 * ShapesMenu - Insert > Shapes (issue #1305): a line, an arrow, a rectangle …
 * goes in at the caret, 5 x 2.5 cm, in front of the text, and is selected: its
 * handles, Wrap Text and the Shape tab take over from there, and Enter lets
 * somebody write in it.
 *
 * In the body, a table cell, a header and a footer; where none can stand the
 * button says why.
 */
import { createMemo, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState, type ShapePreset } from '@nge/core';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { Chevron, Icon, type IconName } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

/** Word's own order: lines, rectangles, the basic shapes, callouts. */
const SHAPES: readonly {
    readonly id: ShapePreset;
    readonly label: string;
    readonly icon: IconName;
}[] = [
    { id: 'line', label: 'Line', icon: 'shape-line' },
    { id: 'arrow', label: 'Arrow', icon: 'shape-arrow' },
    { id: 'rectangle', label: 'Rectangle', icon: 'shape-rectangle' },
    { id: 'rounded_rectangle', label: 'Rounded Rectangle', icon: 'shape-rounded-rectangle' },
    { id: 'ellipse', label: 'Oval', icon: 'shape-ellipse' },
    { id: 'speech_bubble', label: 'Speech Bubble', icon: 'shape-speech-bubble' },
];

export const ShapesMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'insertShape');

    const why = createMemo((): string | undefined => {
        const area = state.editingStory()?.area;
        if (area === 'TextBox') {
            return t('Close the text box first: a shape stands beside it, not in it');
        }
        if (area === 'Footnote' || area === 'Endnote') {
            return t('Return to the document body first');
        }
        /* A paragraph in a table in a table is five steps away. */
        if ((state.selection()?.end.path.steps.length ?? 0) > 3) {
            return t('A table inside a table cannot hold a shape yet');
        }
        return undefined;
    });
    const closed = () =>
        state.selection() === undefined || why() !== undefined || gate.locked();

    const insert = async (shape: ShapePreset) => {
        menu.close();
        await cmd.insertShape(shape);
        focusEditorInput();
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(why() ?? t('Insert a shape at the caret'))}
                disabled={closed()}
                {...menu.trigger}
            >
                <Icon name="shapes" />
                <span class="nge-btn__word">{t('Shapes')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={SHAPES}>
                        {(s) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    data-nge-command="INSERT_SHAPE"
                                    onClick={() => void insert(s.id)}
                                >
                                    <Icon name={s.icon} />
                                    <span>{t(s.label)}</span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </div>
    );
};
