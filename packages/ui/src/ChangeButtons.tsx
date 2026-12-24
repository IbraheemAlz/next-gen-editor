/**
 * ChangeButtons — going through the tracked changes, as Word's Review tab:
 * accepting or rejecting the change at hand (with a selection, every change in
 * it) before going on to the next, and the change before or after.
 *
 * The two commands of "accept and move on" are posted in one task: what the
 * user presses next is behind both.
 */
import { type Component } from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { Icon } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';

export const ChangeButtons: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'resolveSelectedChanges');
    const none = () => !state.hasChanges();
    const title = (label: string) => (none() ? t('The document has no tracked changes') : label);

    const resolve = (accept: boolean) => {
        void cmd.resolveSelectedChanges(accept);
        void cmd.goToChange({ type: 'NEXT' });
    };

    return (
        <>
            <button
                class="nge-btn"
                type="button"
                data-nge-again
                aria-label={t('Accept and move to next')}
                title={gate.title(
                    title(t('Accept the change here, or all in the selection, and go to the next')),
                )}
                disabled={none() || gate.locked()}
                onClick={() => resolve(true)}
            >
                <Icon name="accept" />
                <span class="nge-btn__word">{t('Accept')}</span>
            </button>
            <button
                class="nge-btn"
                type="button"
                data-nge-again
                aria-label={t('Reject and move to next')}
                title={gate.title(
                    title(t('Reject the change here, or all in the selection, and go to the next')),
                )}
                disabled={none() || gate.locked()}
                onClick={() => resolve(false)}
            >
                <Icon name="reject" />
                <span class="nge-btn__word">{t('Reject')}</span>
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                data-nge-again
                aria-label={t('Previous change')}
                title={title(t('Go to the change before this place'))}
                disabled={none()}
                onClick={() => void cmd.goToChange({ type: 'PREVIOUS' })}
            >
                <Icon name="change-previous" />
            </button>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                data-nge-again
                aria-label={t('Next change')}
                title={title(t('Go to the change after this place'))}
                disabled={none()}
                onClick={() => void cmd.goToChange({ type: 'NEXT' })}
            >
                <Icon name="change-next" />
            </button>
        </>
    );
};
