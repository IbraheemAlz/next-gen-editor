/**
 * commentSendKey — Ctrl+Enter in a box a comment is written in (a new one, a
 * reply, a correction) does what its button does, as Word and Google Docs say
 * of theirs. Enter alone begins a line.
 */
import { onApple, shortcutChord } from '@nge/core';
import { t } from './language';

export const isSendKey = (e: KeyboardEvent): boolean =>
    !e.isComposing && e.key === 'Enter' && shortcutChord(e) === 'ctrl';

/** For `onKeyDown` of a box with no other key of its own. */
export const onSendKey =
    (send: () => void) =>
    (e: KeyboardEvent): void => {
        if (!isSendKey(e)) return;
        e.preventDefault();
        e.stopPropagation();
        send();
    };

/** What the button says, with the key. */
export const sendTitle = (label: 'Save ({keys})' | 'Comment ({keys})' | 'Reply ({keys})'): string =>
    t(label, { keys: onApple() ? '⌘Enter' : 'Ctrl+Enter' });
