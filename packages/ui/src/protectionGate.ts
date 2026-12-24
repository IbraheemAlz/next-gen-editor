/**
 * protectionGate — issue #449. A shelf control that dispatches a command
 * the open document's protection would refuse must render `disabled`,
 * with the reason as its tooltip, instead of dispatching into a typed
 * `Protected` refusal and a toast.
 *
 * `createEditorState().protectionRefusal(...methods)` is the one query
 * (the engine's class table + the facade map; see `@nge/core`
 * `protection.ts`): a control names the facade members it calls and this
 * wraps the answer in the two things a control reads — whether it is
 * locked, and what its tooltip says.
 *
 * Issue #1113 — page breaks, paper and margins are commands of the body: a
 * control that sends nothing else is closed while a header, a footer, a note
 * or a text box is edited, and its tooltip says what to close first.
 *
 * The accessors are reactive (they read `protection()` and
 * `editingStory()`), so call them in JSX / effects.
 */
import {
    commandMeta,
    FACADE_METHOD_COMMANDS,
    type EditorCommands,
    type EditorState,
    type ProtectionRefusal,
} from '@nge/core';
import { t } from './language';

export interface ProtectionGate {
    /** The refusal the engine would answer, or `undefined`. */
    refusal: () => ProtectionRefusal | undefined;
    /** `true` while the control must be `disabled` for protection. */
    locked: () => boolean;
    /** `base` normally; the refusal's reason while locked, and what to close
     *  first where the engine takes the commands from the body only. */
    title: (base: string) => string;
}

/** What is open in front of the body. */
function closeFirst(state: Pick<EditorState, 'editingStory'>): string | undefined {
    switch (state.editingStory()?.area) {
        case undefined:
            return undefined;
        case 'TextBox':
            return t('Close the text box first');
        case 'Footnote':
        case 'Endnote':
            return t('Close the note first');
        default:
            return t('Close the header or footer first');
    }
}

export function protectionGate(
    state: Pick<EditorState, 'protectionRefusal' | 'editingStory'>,
    ...methods: (keyof EditorCommands)[]
): ProtectionGate {
    const refusal = () => state.protectionRefusal(...methods);
    const bodyOnly = methods.every((method) => {
        const commands = FACADE_METHOD_COMMANDS[method];
        if (typeof commands === 'string') return false;
        return commands.every((command) => commandMeta(command).story === 'body_only');
    });
    return {
        refusal,
        locked: () => refusal() !== undefined,
        title: (base) => refusal()?.title ?? (bodyOnly ? closeFirst(state) : undefined) ?? base,
    };
}
