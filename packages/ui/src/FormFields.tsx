/**
 * FormFields — the boxes of the dialogs that show what several things (the
 * selected rows, the selected paragraphs) have in common: empty, or half
 * ticked, where they differ.
 */
import { createEffect, For, Show, type Component, type JSX } from 'solid-js';
import { t } from './language';
import './FormFields.css';

export interface NumberBoxProps {
    /** What a screen reader says of the box; its unit stands behind it. */
    label: string;
    value: string;
    unit: 'in' | 'pt' | '%' | 'lines';
    /** For the owner, who puts the focus on a box it cannot read. */
    id?: string;
    disabled?: boolean;
    onInput: (value: string) => void;
}

const UNIT_HINT = {
    pt: 'Points, or a number with cm, mm or in',
    in: 'Inches, or a number with cm, mm or pt',
} as const;

/** What a box for a length says of the units it takes. */
export const unitHint = (unit: string): string | undefined =>
    unit === 'pt' || unit === 'in' ? t(UNIT_HINT[unit]) : undefined;

export const NumberBox: Component<NumberBoxProps> = (props) => (
    <span class="nge-form__inline">
        <input
            class="nge-form__input nge-form__number"
            type="text"
            inputmode="decimal"
            id={props.id}
            aria-label={props.label}
            title={unitHint(props.unit)}
            value={props.value}
            disabled={props.disabled ?? false}
            onInput={(e) => props.onInput(e.currentTarget.value)}
        />
        <span class="nge-form__hint">{t(props.unit)}</span>
    </span>
);

export interface FlagProps {
    label: string;
    value: '' | 'yes' | 'no';
    onChange: (value: 'yes' | 'no') => void;
    /** Why the box cannot be used now. */
    refused?: string | undefined;
}

export const Flag: Component<FlagProps> = (props) => (
    <label class="nge-form__inline" title={props.refused}>
        <input
            type="checkbox"
            disabled={props.refused !== undefined}
            ref={(el) => createEffect(() => (el.indeterminate = props.value === ''))}
            checked={props.value === 'yes'}
            onChange={(e) => props.onChange(e.currentTarget.checked ? 'yes' : 'no')}
        />
        {props.label}
    </label>
);

export interface ChoiceProps<T extends string> {
    label: string;
    value: T | '';
    options: readonly (readonly [T, string])[];
    autofocus?: boolean;
    onChange: (value: T) => void;
}

/** A list to choose one of. The empty entry is there only while the things
 *  differ: nobody can choose "different". */
export function Choice<T extends string>(props: ChoiceProps<T>): JSX.Element {
    return (
        <select
            class="nge-form__select"
            aria-label={props.label}
            autofocus={props.autofocus ?? false}
            value={props.value}
            onChange={(e) => props.onChange(e.currentTarget.value as T)}
        >
            <Show when={props.value === ''}>
                <option value="" />
            </Show>
            <For each={props.options}>
                {([value, name]) => <option value={value}>{name}</option>}
            </For>
        </select>
    );
}
