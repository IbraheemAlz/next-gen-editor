/** Issue #947 — "Edit Data…" of the selected chart. */
import { createSignal, type Component } from 'solid-js';
import { createEditorState, useEngine } from '@nge/core';
import { ChartDataDialog } from './ChartDataDialog';
import { Icon } from './icons';
import { t } from './language';
import { pictureToolsFor } from './pictureToolsState';
import { protectionGate } from './protectionGate';

export const ChartDataButton: Component = () => {
    const tools = pictureToolsFor(useEngine());
    const state = createEditorState();
    const gate = protectionGate(state, 'setChart');
    const [open, setOpen] = createSignal(false);
    return (
        <>
            <button
                class="nge-btn"
                type="button"
                data-nge-command="GET_CHART"
                title={gate.title(t('The numbers of the chart, its type, title and legend'))}
                disabled={!tools.picture()?.chart || gate.locked()}
                onClick={() => setOpen(true)}
            >
                <Icon name="table-design" />
                <span class="nge-btn__word">{t('Edit Data…')}</span>
            </button>
            <ChartDataDialog open={open()} onClose={() => setOpen(false)} />
        </>
    );
};
