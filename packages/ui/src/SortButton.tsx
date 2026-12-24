/**
 * SortButton — Word's Sort on the Home tab (issue #921): the selected
 * paragraphs, or the table the selection is in. Several paragraphs selected
 * inside ONE cell are sorted there, as in Word.
 */
import { createSignal, type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createTableTools } from './createTableTools';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { untrackedReason } from './reviewGate';
import { SortDialog } from './SortDialog';
import type { SortTarget } from './sortForm';

export const SortButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = createTableTools(cmd, state);
    const rowsGate = protectionGate(state, 'sortTable');
    const linesGate = protectionGate(state, 'sortParagraphs');
    const [target, setTarget] = createSignal<SortTarget>();

    const overSeveral = () => {
        const s = state.selection();
        return (
            s !== undefined &&
            JSON.stringify(s.start.path) !== JSON.stringify(s.end.path)
        );
    };
    /** Why it is closed. A change of rows is recorded under review, one of
     *  paragraphs is not yet (issue #1264). */
    const why = () => {
        if (state.selection() === undefined) return undefined;
        const rows = state.selectionKind()?.kind === 'TABLE_CELLS' || !overSeveral();
        const refusal = (rows ? rowsGate : linesGate).refusal();
        if (refusal) return refusal.title;
        if (!tools.inTable() && !overSeveral()) {
            return t('Sort: select the paragraphs to sort first');
        }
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
                aria-label={t('Sort')}
                title={why() ?? t('Sort the selected paragraphs or the rows of the table')}
                disabled={state.selection() === undefined || why() !== undefined}
                onClick={() => void open()}
            >
                <Icon name="sort" />
            </button>
            <SortDialog target={target()} onClose={() => setTarget(undefined)} />
        </>
    );
};
