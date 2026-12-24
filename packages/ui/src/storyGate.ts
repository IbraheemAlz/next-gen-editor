/**
 * bodyReason — why a control is closed while a header, footer, note or text box
 * is open: the engine takes its command in the body only (`story` in the
 * generated command table, the engine's `story_gate`), and what was typed for
 * it would be refused (issue #1166). Beside the `protectionGate`. Reactive:
 * call it in JSX.
 */
import { commandMeta, type EditorState } from '@nge/core';
import { t } from './language';

export function bodyReason(
    state: Pick<EditorState, 'editingStory'>,
    command: string,
): string | undefined {
    return state.editingStory() !== undefined && commandMeta(command).story === 'body_only'
        ? t('Not available while editing a header, footer, note or text box')
        : undefined;
}
