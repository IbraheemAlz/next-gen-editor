/**
 * ColumnsMenu — Word's Layout > Columns (issue #705): One, Two, Three, Left,
 * Right, then "More Columns" (`ColumnsDialog`). A choice lays out every section
 * the selection touches, a caret's own (`Command::SetColumns`, issue #998); the
 * "Line between" each has stays. The checked item is what they have, read back
 * from the engine; none while they differ.
 */
import { createMemo, createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import {
    applyPreset,
    COLUMN_PRESETS,
    columnsCommand,
    presetFits,
    presetOf,
    sectionColumns,
    type ColumnPreset,
} from './columnsModel';
import { ColumnsDialog } from './ColumnsDialog';
import { createMenu } from './createMenu';
import { Chevron } from './icons';
import { t } from './language';
import { ColumnsIcon } from './layoutIcons';
import { differ, sectionWords } from './pageSetupModel';
import { protectionGate } from './protectionGate';
import './LayoutMenu.css';

export interface ColumnsMenuProps {
    /** The space (pt) between the columns of a preset. Default 36 pt. */
    gutterPt?: number | undefined;
}

export const ColumnsMenu: Component<ColumnsMenuProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const [dialogOpen, setDialogOpen] = createSignal(false);
    const gate = protectionGate(state, 'setColumnsAtCaret');

    /* A section command needs a caret, and is refused while a header, a
       note or a text box is edited. */
    const columns = createMemo(() => {
        const geometry = state.sectionGeometry();
        return state.editingStory() === undefined && geometry
            ? sectionColumns(geometry)
            : undefined;
    });
    const rtl = () => state.sectionGeometry()?.direction === 'Rtl';
    const current = createMemo(() => {
        const c = columns();
        return c && !differ(state.sectionGeometry(), 'Columns') ? presetOf(c, rtl()) : undefined;
    });

    const choose = async (preset: ColumnPreset) => {
        const c = columns();
        menu.close();
        if (!c) return;
        const space = props.gutterPt === undefined ? {} : { space: props.gutterPt };
        const next = columnsCommand(applyPreset(c, preset, { rtl: rtl(), ...space }));
        /* The line between is not the preset's to say. */
        delete next.options.separator;
        await cmd.setColumnsAtCaret(next.count, next.gutterPt, next.options);
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(
                    t('Lay {sections} out in columns', {
                        sections: sectionWords(state.sectionGeometry()),
                    }),
                )}
                disabled={columns() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <ColumnsIcon columns={current() ?? 'more'} size={20} />
                <span class="nge-btn__word">{t('Columns')}</span>
                <Chevron />
            </button>
            <Show when={menu.open() ? columns() : undefined}>
                {(c) => (
                    <ul class="nge-menu" {...menu.list}>
                        <For each={COLUMN_PRESETS}>
                            {(p) => {
                                const fits = () => presetFits(c().textWidth, p.count);
                                return (
                                    <li role="none">
                                        <button
                                            role="menuitemradio"
                                            aria-checked={current() === p.id}
                                            class="nge-menu__item"
                                            type="button"
                                            disabled={!fits()}
                                            title={
                                                fits()
                                                    ? undefined
                                                    : t(
                                                          'The text area is too narrow for {n} columns',
                                                          { n: p.count },
                                                      )
                                            }
                                            onClick={() => void choose(p.id)}
                                        >
                                            <ColumnsIcon columns={p.id} />
                                            <span>{t(p.label)}</span>
                                        </button>
                                    </li>
                                );
                            }}
                        </For>
                        <li role="separator" class="nge-menu__separator" />
                        <li role="none">
                            <button
                                role="menuitem"
                                class="nge-menu__item"
                                type="button"
                                onClick={() => {
                                    menu.close();
                                    setDialogOpen(true);
                                }}
                            >
                                <ColumnsIcon columns="more" />
                                <span>{t('More Columns')}</span>
                            </button>
                        </li>
                    </ul>
                )}
            </Show>
            <ColumnsDialog open={dialogOpen()} onClose={() => setDialogOpen(false)} />
        </div>
    );
};
