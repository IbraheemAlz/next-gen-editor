/**
 * ChartsMenu - Insert > Chart (issue #947): one of the kinds the editor draws,
 * then the sheet of "Edit Data…" with Word's example numbers in it. OK puts the
 * chart in at the caret, in one undo step, and selects it: its handles, the
 * Shape tab and "Edit Data…" take over from there.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { CHART_KINDS, ChartDataDialog, type NewChart } from './ChartDataDialog';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

export const ChartsMenu: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const menu = createMenu();
    const gate = protectionGate(state, 'insertChart');
    const [making, setMaking] = createSignal<NewChart | undefined>(undefined);

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                title={gate.title(t('Insert a chart at the caret'))}
                disabled={state.selection() === undefined || gate.locked()}
                {...menu.trigger}
            >
                <Icon name="chart-column" />
                <span class="nge-btn__word">{t('Chart')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={CHART_KINDS}>
                        {(k) => (
                            <li role="none">
                                <button
                                    role="menuitem"
                                    class="nge-menu__item"
                                    type="button"
                                    data-nge-command="INSERT_CHART"
                                    onClick={() => {
                                        menu.close();
                                        setMaking({
                                            kind: k.value,
                                            insert: (data) => cmd.insertChart(data),
                                        });
                                    }}
                                >
                                    <Icon name={k.icon} />
                                    <span>{t(k.label)}</span>
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
            <ChartDataDialog
                open={making() !== undefined}
                make={making()}
                onClose={() => setMaking(undefined)}
            />
        </div>
    );
};
