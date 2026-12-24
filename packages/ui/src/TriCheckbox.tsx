/**
 * TriCheckbox - a check box that can also be undecided (`undefined`, the
 * dash): "leave it as it is" in a dialog that sends only what changed, or a
 * selection that does not agree (issue #430). A click decides it.
 */
import { createEffect, splitProps, type Component, type JSX } from 'solid-js';

export interface TriCheckboxProps
    extends Omit<
        JSX.InputHTMLAttributes<HTMLInputElement>,
        'type' | 'value' | 'checked' | 'ref' | 'onChange'
    > {
    value: boolean | undefined;
    onValue: (value: boolean) => void;
}

export const TriCheckbox: Component<TriCheckboxProps> = (props) => {
    const [own, rest] = splitProps(props, ['value', 'onValue']);
    let el: HTMLInputElement | undefined;
    createEffect(() => {
        const { value } = own;
        if (!el) return;
        el.indeterminate = value === undefined;
        el.checked = value === true;
    });
    return (
        <input
            {...rest}
            ref={el}
            type="checkbox"
            onChange={(e) => own.onValue(e.currentTarget.checked)}
        />
    );
};
