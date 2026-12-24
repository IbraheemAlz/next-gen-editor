/**
 * numberBox - the text of a number box that reports while the user types
 * (issue #979). No DOM type but `value`, so the rules are unit-tested;
 * `NumberField.tsx` is the box.
 *
 * Half a number is none: on the way to 10.5 the box says "10.", and the
 * browser reads that as an empty value. Written back, it wiped the text and
 * the next digit began a new number: 10.5 became 5. So the box is written
 * only when its text says ANOTHER number than the value: the dialog opens, a
 * reset, another field.
 */
import { createEffect, type Accessor } from 'solid-js';
import { typedDecimal } from './typedNumber';

/** The number in a box; NaN while there is none. */
export const numberIn = typedDecimal;

/** `value` as the box shows it; no number is an empty box. */
export function numberText(value: number | undefined): string {
    return value === undefined || Number.isNaN(value) ? '' : String(value);
}

/** Keep `box` at `value` without touching what the user is typing. */
export function bindNumber(
    box: () => { value: string } | undefined,
    value: Accessor<number | undefined>,
): void {
    createEffect(() => {
        const wanted = value() ?? NaN;
        const el = box();
        if (el && !Object.is(numberIn(el.value), wanted)) el.value = numberText(wanted);
    });
}

/** The same for a box whose dialog keeps the text and reads it at OK: a minus
 *  sign written back was wiped, and -5 became 5. `show` writes the box. */
export function bindText<B extends { value: string }>(
    box: () => B | undefined,
    text: Accessor<string>,
    show: (box: B, text: string) => void,
): void {
    createEffect(() => {
        const wanted = text();
        const el = box();
        if (el && el.value !== wanted) show(el, wanted);
    });
}
