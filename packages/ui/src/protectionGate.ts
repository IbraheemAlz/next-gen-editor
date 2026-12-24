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
 * Issue #1113 — section breaks are commands of the body, and paper and margins
 * of the body, a header and a footer (whose page says which section they are
 * for): a control that sends nothing else is closed while something else is
 * edited, and its tooltip says what to close first.
 *
 * Issue #1265 — while the engine starts again there is nobody to do it
 * (`EngineUp`): a control that stays on the page meanwhile is locked too.
 *
 * The accessors are reactive (they read `protection()` and
 * `editingStory()`), so call them in JSX / effects.
 */
import { useContext } from 'solid-js';
import {
    commandMeta,
    FACADE_METHOD_COMMANDS,
    type EditorCommands,
    type EditorState,
    type ProtectionRefusal,
    type StoryPolicy,
} from '@nge/core';
import { t } from './language';
import { EngineUp } from './reviewPane';

export interface ProtectionGate {
    /** The refusal the engine would answer, or `undefined`. */
    refusal: () => ProtectionRefusal | undefined;
    /** `true` while the control must be `disabled`: the document is
     *  protected, or no engine is there. */
    locked: () => boolean;
    /** `true` while what is edited takes none of the commands. */
    closed: () => boolean;
    /** `base` normally; the refusal's reason while locked, what to close
     *  first while closed. */
    title: (base: string) => string;
}

type Area = NonNullable<ReturnType<EditorState['editingStory']>>['area'];

/** Whether a command is refused while `area` is edited (`Engine::story_gate`). */
function refusedIn(area: Area, story: StoryPolicy): boolean {
    const band = area === 'Header' || area === 'Footer';
    return story === 'body_only' || (story === 'body_and_bands' && !band);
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
    const up = useContext(EngineUp);
    const refusal = () => state.protectionRefusal(...methods);
    const closed = () => {
        const area = state.editingStory()?.area;
        if (area === undefined) return false;
        return methods.every((method) => {
            const commands = FACADE_METHOD_COMMANDS[method];
            if (typeof commands === 'string') return false;
            return commands.every((command) => refusedIn(area, commandMeta(command).story));
        });
    };
    return {
        refusal,
        locked: () => !up() || refusal() !== undefined,
        closed,
        title: (base) => {
            if (!up()) return t('The document is being restored');
            return refusal()?.title ?? (closed() ? closeFirst(state) : undefined) ?? base;
        },
    };
}
