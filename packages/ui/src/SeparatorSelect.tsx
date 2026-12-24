/**
 * SeparatorSelect — what stands between the fields of a line (issues #920 /
 * #921): a mark by its name, or a character of one's own.
 */
import { For, Show, type Component } from 'solid-js';
import type { EditorCommands, TextFieldsReport } from '@nge/core';
import { t } from './language';
import { separatorOf, type SeparatorKind } from './sortForm';

const NAMES: Record<SeparatorKind, string> = {
    PARAGRAPH: 'Paragraphs',
    TAB: 'Tabs',
    COMMA: 'Commas',
    OTHER: 'Other',
};

/** How many fields the selected paragraphs have, with the character in the
 *  box too: only the document knows. */
export async function readFields(
    cmd: Pick<EditorCommands, 'getTextFields'>,
    other = '',
): Promise<TextFieldsReport | undefined> {
    const by = separatorOf('OTHER', other);
    const evt = await cmd.getTextFields(by?.kind === 'OTHER' ? by.character : undefined);
    return evt.type === 'TEXT_FIELDS' ? evt.fields : undefined;
}

export interface SeparatorSelectProps {
    label: string;
    kinds: readonly SeparatorKind[];
    kind: SeparatorKind;
    /** What the box of `OTHER` holds. */
    other: string;
    onKind: (kind: SeparatorKind) => void;
    onOther: (text: string) => void;
}

export const SeparatorSelect: Component<SeparatorSelectProps> = (props) => (
    <span class="nge-form__inline">
        <label class="nge-form__inline">
            {props.label}
            <select
                class="nge-form__select"
                value={props.kind}
                onChange={(e) => props.onKind(e.currentTarget.value as SeparatorKind)}
            >
                <For each={props.kinds}>
                    {(kind) => (
                        <option value={kind} selected={kind === props.kind}>
                            {t(NAMES[kind])}
                        </option>
                    )}
                </For>
            </select>
        </label>
        <Show when={props.kind === 'OTHER'}>
            <input
                class="nge-form__input"
                type="text"
                size="2"
                maxLength={2}
                aria-label={t('Other separator')}
                value={props.other}
                onInput={(e) => props.onOther(e.currentTarget.value)}
            />
        </Show>
    </span>
);
