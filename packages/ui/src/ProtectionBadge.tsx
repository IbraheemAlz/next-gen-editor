/**
 * ProtectionBadge — issue #345. Shows the open document's enforced
 * editing restriction (`<w:documentProtection w:enforcement="1">`,
 * reported on `SELECTION_CHANGED.protection`) as a status-bar chip, so a
 * user knows up front why some edits will not land:
 *
 *   - `readOnly` → "Read-only"
 *   - `comments` → "Comments only"
 *   - `trackedChanges` → "Tracked changes only" (review mode is forced on)
 *   - `forms` → "Filling in forms" (only content controls and text form
 *     fields take edits)
 *
 * When the engine refuses a command (`ERROR { kind: 'Protected' }`), the
 * shell's `ErrorToast` shows the engine's explanation (the engine also
 * queues an assertive `aria-live` announcement); the FileMenu's banner
 * skips these refusals so the user sees one message.
 *
 * Renders nothing for an unrestricted document. A click opens the box that
 * ends the restriction (issue #447, `RestrictEditing.tsx`).
 */
import { Show, type Component } from 'solid-js';
import { createEditorState, requestUi, useEngine, type ProtectionMode } from '@nge/core';
import { Icon } from './icons';
import { t } from './language';
import './ProtectionBadge.css';

/** Label + tooltip for each enforced mode. */
export const PROTECTION_LABELS: Record<ProtectionMode, { label: string; hint: string }> = {
    readOnly: {
        label: 'Read-only',
        hint: 'This document is protected: it can be read but not edited.',
    },
    comments: {
        label: 'Comments only',
        hint: 'This document is protected: you can add comments, but not change its text.',
    },
    trackedChanges: {
        label: 'Tracked changes only',
        hint: 'This document is protected: every edit is recorded as a tracked change, and Track Changes cannot be turned off.',
    },
    forms: {
        label: 'Filling in forms',
        hint: 'This document is protected: only its form fields and content controls can be edited.',
    },
};

export const ProtectionBadge: Component = () => {
    const engine = useEngine();
    const state = createEditorState();
    return (
        <Show when={state.protection()}>
            {(mode) => (
                <button
                    class="nge-protection"
                    type="button"
                    aria-haspopup="dialog"
                    data-nge-protection={mode()}
                    title={`${t(PROTECTION_LABELS[mode()].hint)} ${t('Click to stop the protection.')}`}
                    aria-label={t('Protected document: {how}', {
                        how: t(PROTECTION_LABELS[mode()].label),
                    })}
                    onClick={() => requestUi(engine, 'restrict-editing')}
                >
                    <Icon name="lock" size={14} />
                    {t(PROTECTION_LABELS[mode()].label)}
                </button>
            )}
        </Show>
    );
};
