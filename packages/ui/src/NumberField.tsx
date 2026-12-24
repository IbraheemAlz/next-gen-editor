/**
 * NumberField - a number box of a dialog that reports while the user types,
 * and leaves what they type alone (issue #979, `numberBox.ts`). For a box
 * that commits when the user leaves it, see `MeasureField`.
 */
import { splitProps, type Component, type JSX } from 'solid-js';
import { bindNumber, numberIn, numberText } from './numberBox';
import { showNumber } from './numberKeys';

export interface NumberFieldProps
    extends Omit<
        JSX.InputHTMLAttributes<HTMLInputElement>,
        'type' | 'value' | 'ref' | 'onInput' | 'onBlur'
    > {
    /** `undefined` or NaN is an empty box. */
    value: number | undefined;
    /** The number in the box after every change of its text; NaN for none. */
    onNumber: (value: number) => void;
    /** The user left the box: the place to hold `value` to its limits. */
    onLeave?: () => void;
}

export const NumberField: Component<NumberFieldProps> = (props) => {
    const [own, rest] = splitProps(props, ['value', 'onNumber', 'onLeave']);
    let el: HTMLInputElement | undefined;
    bindNumber(
        () => el,
        () => own.value,
    );
    return (
        <input
            {...rest}
            ref={el}
            type="number"
            data-nge-typed=""
            onInput={(e) => own.onNumber(numberIn(e.currentTarget.value))}
            onBlur={(e) => {
                own.onLeave?.();
                /* Half a number is not applied: do not leave it standing. */
                showNumber(e.currentTarget, numberText(own.value));
            }}
        />
    );
};
