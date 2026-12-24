/**
 * SortButton — Word's Sort on the Home tab (issue #921): the selected
 * paragraphs, or the table the selection is in. Several paragraphs selected
 * inside ONE cell are sorted there, as in Word.
 */
import { createSignal, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createTableTools } from './createTableTools';
import { Icon } from './icons';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { SortDialog } from './SortDialog';
import type { SortTarget } from './sortForm';

export const SortButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const gate = protectionGate(state, 'sortTable', 'sortParagraphs');
    const [target, setTarget] = createSignal<SortTarget>();

    const overSeveral = () => {
        const s = state.selection();
        return (
            s !== undefined &&
            JSON.stringify(s.start.path) !== JSON.stringify(s.end.path)
        );
    };
    const why = () => {
        if (state.selection() === undefined) return undefined;
        if (!tools.inTable() && !overSeveral()) return 'Sort: select the paragraphs to sort first';
        /* A change of rows is recorded, one of paragraphs is not yet. */
        const rows = state.selectionKind()?.kind === 'TABLE_CELLS' || !overSeveral();
        return rows ? undefined : untrackedReason(state);
    };
    const open = async () => {
        const cells = state.selectionKind()?.kind === 'TABLE_CELLS';
        const evt = cells ? undefined : await cmd.getTextFields();
        const fields = evt?.type === 'TEXT_FIELDS' ? evt.fields : undefined;
        if (fields && fields.paragraphs > 1) {
            setTarget({ of: 'paragraphs', fields });
            return;
        }
        const table = await tools.read();
        if (table) setTarget({ of: 'rows', table });
    };
    return (
        <>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label="Sort"
                title={gate.title(why() ?? 'Sort the selected paragraphs or the rows of the table')}
                disabled={state.selection() === undefined || gate.locked() || why() !== undefined}
                onClick={() => void open()}
            >
                <Icon name="sort" />
            </button>
            <SortDialog target={target()} onClose={() => setTarget(undefined)} />
        </>
    );
};
