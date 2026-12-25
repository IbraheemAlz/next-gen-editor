/**
 * OpenSelect — a labelled list of a dialog that sends only what changed:
 * `undefined` leaves the text as it is. With words for that (`unset`) it is a
 * choice of its own, without them the box is empty and every row a choice, the
 * first too (issue #1344).
 */
import { createEffect, For, Show, type Component } from 'solid-js';
import { t } from './language';

export const OpenSelect: Component<{
    id: string;
    label: string;
    /** What the list is sent with: a literal where it is used, `tools/parity`
     *  reads it there. */
    'data-nge-command': 'APPLY_FORMATTING_PATCHES' | 'MODIFY_STYLE';
    field: string;
    /** `label` in English. */
    options: readonly { value: string; label: string }[];
    unset?: string | undefined;
    value: string | undefined;
    onPick: (value: string | undefined) => void;
}> = (props) => {
    let el: HTMLSelectElement | undefined;
    createEffect(() => {
        if (props.value === undefined && !props.unset && el) el.selectedIndex = -1;
    });
    return (
        <div class="nge-font-dialog__field">
            <label class="nge-form__label" for={props.id}>
                {props.label}
            </label>
            <select
                ref={el}
                id={props.id}
                class="nge-form__select"
                {...{ 'data-nge-command': props['data-nge-command'] }}
                data-nge-field={props.field}
                onChange={(e) => {
                    const { value } = e.currentTarget;
                    props.onPick(value === '' ? undefined : value);
                }}
            >
                <Show when={props.unset}>
                    <option value="" selected={props.value === undefined}>
                        {props.unset}
                    </option>
                </Show>
                <For each={props.options}>
                    {({ value, label }) => (
                        <option value={value} selected={props.value === value}>
                            {t(label)}
                        </option>
                    )}
                </For>
            </select>
        </div>
    );
};
