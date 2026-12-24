/**
 * Issue #449 — which shelf controls the open document's protection, or
 * (issue #47) the Original view, would refuse, so a control can render
 * `disabled` (with the reason) instead of dispatching into a typed refusal
 * and a toast.
 *
 * The engine's `protection_gate` (`crates/engine-wasm/src/protection_gate.rs`)
 * is the rule; this module only ASKS it, it never restates it:
 *
 * - which commands a mode admits is `protectionAdmits`, generated from
 *   `bridge::ProtectionClass::admitted_by` (`commandMeta.generated.ts`);
 * - which commands a facade method dispatches is `FACADE_METHOD_COMMANDS`
 *   (checked by `tsc` against the command table), so a control names the
 *   facade method it calls and cannot drift from what it really sends;
 * - the one refinement the gate adds on top of the class table that a
 *   control can see: while a header / footer / note / text-box story is
 *   being edited, only what the mode admits THERE passes (the generated
 *   `admitted_in_story_by` table): tracked-changes documents record a
 *   story's changes too (issue #368), and a comment is named by its id, so
 *   the open story changes nothing for it (issue #1166; a NEW comment needs
 *   a place in the body: that is the story's own rule, not the
 *   protection's). Every other non-exempt command is refused.
 *
 * What stays with the engine, on purpose: a `forms` document admits the
 * `text` class only inside form-field content, and `trackedChanges`
 * refuses `TOGGLE_TRACK_CHANGES { enabled: false }` and a `SET_PAGE_SETUP`
 * that mirrors the margins. They depend on the caret / the payload, not on
 * the control, so a `text`-class control is not locked by them (no shelf
 * control dispatches one — typing arrives through the hidden textarea), the
 * Track toggle gates itself on "any protection" (`ReviewControls`), and the
 * Page Setup dialog closes that one list.
 *
 * DOM-free and Solid-free: unit-tested in `protection.test.ts`.
 */
import { commandMeta, ORIGINAL_VIEW_ADMITS, protectionAdmits } from './commandMeta.generated';
import type { EditorCommands } from './createEditorCommands';
import { FACADE_METHOD_COMMANDS } from './facadeMap';
import { t } from './i18n';
import type { ProtectionMode } from './types';

/** What a refusal is derived from: the enforced mode (`undefined` for an
 *  unrestricted document), whether a story is being edited, and whether the
 *  page shows the original (`SET_MARKUP_VIEW`), where nothing is edited. */
export interface ProtectionContext {
    readonly mode: ProtectionMode | undefined;
    readonly inStory: boolean;
    /** Issue #862 - the selection is in a content control whose content is
     *  locked: the engine's control gate refuses run formatting there,
     *  whatever the document's protection. */
    readonly contentLocked?: boolean;
    readonly original?: boolean;
}

/** Why a command would be refused. */
export type ProtectionRefusalKind =
    /** The page shows the original. */
    | 'original'
    /** The mode does not admit the command's class. */
    | 'mode'
    /** The mode admits the class, but a story is being edited. */
    | 'story'
    /** The content control around the selection is locked. */
    | 'control';

export interface ProtectionRefusal {
    readonly kind: ProtectionRefusalKind;
    /** `undefined` when a content control refuses (`kind: 'control'`), and
     *  for `'original'`. */
    readonly mode: ProtectionMode | undefined;
    /** The command the refusal was computed for (a facade method that
     *  dispatches several reports the first one refused). */
    readonly command: string;
    /** Tooltip text: starts "Not available" and names the reason. */
    readonly title: string;
}

/** The mode's phrase in a refusal sentence — the engine's own wording
 *  (`protection_label` in `protection_gate.rs`). */
export const PROTECTION_MODE_PHRASE: Readonly<Record<ProtectionMode, string>> = {
    readOnly: 'read-only',
    comments: 'comments only',
    trackedChanges: 'tracked changes only',
    forms: 'filling in forms',
};

/** Commands that change characters without being of the `formatting` class:
 *  the control gate refuses them in locked content too (`control_gate`). */
const CHANGES_CHARACTERS: ReadonlySet<string> = new Set([
    'CLEAR_FORMATTING',
    'PASTE_FORMATTING',
    'CHANGE_CASE',
]);

/** Would the engine refuse command `type` in this context? `undefined`
 *  when it would not (or when the answer depends on the caret / payload,
 *  see the module docs). */
export function commandRefusal(
    context: ProtectionContext,
    type: string,
): ProtectionRefusal | undefined {
    const { mode } = context;
    const { protection } = commandMeta(type);
    if (context.original === true && !ORIGINAL_VIEW_ADMITS.includes(protection)) {
        return {
            kind: 'original',
            mode: undefined,
            command: type,
            title: t('Not available in the Original view: choose another markup view to edit'),
        };
    }
    if (
        context.contentLocked === true &&
        (protection === 'formatting' || CHANGES_CHARACTERS.has(type))
    ) {
        return {
            kind: 'control',
            mode: undefined,
            command: type,
            title: t('Not available: the content of this control is locked'),
        };
    }
    if (mode === undefined) return undefined;
    if (protection === 'exempt') return undefined;
    const why = t(PROTECTION_MODE_PHRASE[mode]);
    if (!protectionAdmits(mode, type)) {
        return {
            kind: 'mode',
            mode,
            command: type,
            title: t('Not available: this document is protected ({why})', { why }),
        };
    }
    if (context.inStory && !protectionAdmits(mode, type, true)) {
        return {
            kind: 'story',
            mode,
            command: type,
            title: t(
                'Not available inside headers, footers, notes and text boxes: this document is protected ({why})',
                { why },
            ),
        };
    }
    return undefined;
}

/** The first refusal among the commands the facade `methods` dispatch
 *  (`FACADE_METHOD_COMMANDS`): a control that calls several members is
 *  locked when any of them would be refused. A `'host'` member (no engine
 *  command) and the `raw` escape hatch are never refused here. */
export function methodRefusal(
    context: ProtectionContext,
    ...methods: readonly (keyof EditorCommands)[]
): ProtectionRefusal | undefined {
    if (
        context.mode === undefined &&
        context.contentLocked !== true &&
        context.original !== true
    ) {
        return undefined;
    }
    for (const method of methods) {
        const target = FACADE_METHOD_COMMANDS[method];
        if (typeof target === 'string') continue;
        for (const type of target) {
            const refusal = commandRefusal(context, type);
            if (refusal !== undefined) return refusal;
        }
    }
    return undefined;
}
