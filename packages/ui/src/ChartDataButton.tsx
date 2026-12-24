/** Issue #947 — "Edit Data…" of the selected chart. */
import { createSignal, type Component } from 'solid-js';
import { createEditorState, useEngine } from '@nge/core';
import { ChartDataDialog } from './ChartDataDialog';
import { Icon } from './icons';
import { pictureToolsFor } from './pictureToolsState';
import { protectionGate } from './protectionGate';

/* What a reader sees, for the translation. */
const WORDS = {
    button: 'Edit Data…',
    says: 'The numbers of the chart, its type, title and legend',
};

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
                title={gate.title(WORDS.says)}
                disabled={!tools.picture()?.chart || gate.locked()}
                onClick={() => setOpen(true)}
            >
                <Icon name="table-design" />
                <span class="nge-btn__word">{WORDS.button}</span>
            </button>
            <ChartDataDialog open={open()} onClose={() => setOpen(false)} />
        </>
    );
};
