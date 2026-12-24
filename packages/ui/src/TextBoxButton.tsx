/**
 * TextBoxButton — text box authoring (issue #83).
 *
 *   - Body mode: "Text Box" dispatches `Command::InsertTextBox` at the
 *     caret (2" × 1", Word's "Draw Text Box" defaults: white fill,
 *     0.75 pt outline, square wrap). The engine ENTERS the new box, so
 *     typing lands in it immediately. Disabled in a table inside a table
 *     (what floats there is not laid out yet, #1100) and inside any other
 *     story (text boxes cannot nest).
 *   - Text-box mode (`state.editingStory()?.area === 'TextBox'`): a
 *     "Close Text Box" button returns to the body right after the box's
 *     anchor (`Command::ExitHeaderFooter`), from a box in a header or
 *     footer into that part (issue #162); a click outside every box
 *     does the same, and a click inside any box enters it. Escape selects
 *     the box first, then leaves it (`Command::StepOut`, issue #167).
 *
 * Every path here is real engine behaviour — no "Engine pending" gate.
 */
import { Show, createMemo, type Component } from 'solid-js';
import { bandOf, createEditorCommands, createEditorState } from '@nge/core';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { protectionGate } from './protectionGate';

export const TextBoxButton: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();

    const ready = createMemo(() => state.selection() !== undefined);
    /* A paragraph in a table in a table is five steps away. */
    const inNestedTable = createMemo(
        () => (state.selection()?.end.path.steps.length ?? 0) > 3,
    );
    const story = () => state.editingStory();
    const inTextBox = createMemo(() => story()?.area === 'TextBox');
    const band = () => bandOf(story());
    /* Issue #449 - INSERT_TEXT_BOX is refused by every protection mode. */
    const gate = protectionGate(state, 'insertTextBox');
    const canInsert = createMemo(
        () => ready() && !inNestedTable() && story() === undefined && !gate.locked(),
    );

    const why = (): string | undefined => {
        const refusal = gate.refusal();
        if (refusal !== undefined) return refusal.title;
        if (story() !== undefined) return 'Return to the document body first';
        if (inNestedTable()) return 'A table inside a table cannot hold a text box yet';
        return undefined;
    };

    const insert = async () => {
        if (!canInsert()) return;
        await cmd.insertTextBox();
        focusEditorInput();
    };

    const close = async () => {
        const from = story();
        const into = bandOf(from);
        if (from && into) await cmd.enterHeaderFooter(from.page, into);
        else await cmd.exitHeaderFooter();
        focusEditorInput();
    };

    return (
        <Show
            when={inTextBox()}
            fallback={
                <button
                    class="nge-btn"
                    type="button"
                    aria-label="Insert text box"
                    title={why() ?? 'Insert a text box at the caret'}
                    disabled={!canInsert()}
                    onClick={() => void insert()}
                >
                    <Icon name="text-box" />
                    <span class="nge-btn__word">Text Box</span>
                </button>
            }
        >
            <button
                class="nge-btn"
                type="button"
                aria-label="Close text box editing"
                title={band() ? `Return to the ${band()?.toLowerCase()}` : 'Return to the document body'}
                onClick={() => void close()}
            >
                <Icon name="close" />
                <span class="nge-btn__word">Close Text Box</span>
            </button>
        </Show>
    );
};
