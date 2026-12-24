/**
 * storyReason — why a control that works on the body's page is closed while a
 * header, a footer, a note or a text box is edited (issue #1113): the engine
 * takes breaks and section settings from the body only. The control says what
 * to do first. Reactive: call it in JSX.
 */
import type { EditorState } from '@nge/core';

export function storyReason(state: Pick<EditorState, 'editingStory'>): string | undefined {
    switch (state.editingStory()?.area) {
        case undefined:
            return undefined;
        case 'TextBox':
            return 'Close the text box first';
        case 'Footnote':
        case 'Endnote':
            return 'Close the note first';
        default:
            return 'Close the header or footer first';
    }
}
