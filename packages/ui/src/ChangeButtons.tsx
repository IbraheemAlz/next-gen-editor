/**
 * ChangeButtons — going through the tracked changes, as Word's Review tab:
 * the change before or after, and accepting or rejecting the one at hand (with
 * a selection, every change in it) before going on to the next.
 *
 * The two commands of "accept and move on" are posted in one task: what the
 * user presses next is behind both.
 */
import { type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { protectionGate } from './protectionGate';

export const ChangeButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'resolveSelectedChanges');
    const none = () => !state.hasChanges();
    const title = (label: string) => (none() ? 'The document has no tracked changes' : label);

    const resolve = (accept: boolean) => {
        void cmd.resolveSelectedChanges(accept);
        void cmd.goToChange({ type: 'NEXT' });
    };

    return (
        <>
            <button
                class="nge-btn nge-review__btn"
                type="button"
                aria-label="Previous change"
                title={title('Go to the change before this place')}
                disabled={none()}
                onClick={() => void cmd.goToChange({ type: 'PREVIOUS' })}
            >
                <span aria-hidden="true">↑</span>
                <span>Previous</span>
            </button>
            <button
                class="nge-btn nge-review__btn"
                type="button"
                aria-label="Next change"
                title={title('Go to the change after this place')}
                disabled={none()}
                onClick={() => void cmd.goToChange({ type: 'NEXT' })}
            >
                <span aria-hidden="true">↓</span>
                <span>Next</span>
            </button>
            <button
                class="nge-btn nge-review__btn"
                type="button"
                aria-label="Accept and move to next"
                title={gate.title(title('Accept the change here, or all in the selection, and go to the next'))}
                disabled={none() || gate.locked()}
                onClick={() => resolve(true)}
            >
                <span aria-hidden="true">✓</span>
                <span>Accept</span>
            </button>
            <button
                class="nge-btn nge-review__btn"
                type="button"
                aria-label="Reject and move to next"
                title={gate.title(title('Reject the change here, or all in the selection, and go to the next'))}
                disabled={none() || gate.locked()}
                onClick={() => resolve(false)}
            >
                <span aria-hidden="true">✗</span>
                <span>Reject</span>
            </button>
        </>
    );
};
