/**
 * MeasureField — a length in a dialog: a number input that shows `value`
 * (points) in the dialog's unit, and takes one typed with another ("2 cm").
 * An angle and a percentage are held as they are shown.
 *
 * It commits on blur, Enter or a step (the input's `change`), never while the
 * user is still typing: the fields of a dialog can depend on each other, and
 * the "1" of "1.5" must not move them. What it commits is the EDIT; a field
 * nobody touched never writes its rounded text back (`measure.ts`).
 *
 * An entry that is no number, or outside `min ..= max`, goes back to the
 * value the field had, as in Word's dialogs, and is reported through
 * `onReject` so the dialog can say what it takes.
 */
import type { Component } from 'solid-js';
import { unitHint } from './FormFields';
import { t } from './language';
import { MEASURE_STEP, measureText, readMeasure, type FieldUnit } from './measure';
import { showNumber } from './numberKeys';

export interface MeasureFieldProps {
    /** The length in points; `undefined` = an empty field, disabled unless
     *  it is `mixed`. */
    value: number | undefined;
    /** The field can be about several things at once (selected sections):
     *  without a `value` they differ, it says "Mixed" and takes one for all
     *  of them. */
    mixed?: boolean | undefined;
    unit: FieldUnit;
    /** The accepted range, like the value. */
    min: number;
    max: number;
    id?: string | undefined;
    /** Accessible name, when no `<label for>` names the field. */
    label?: string | undefined;
    title?: string | undefined;
    disabled?: boolean | undefined;
    /** The field the dialog opens on. */
    autofocus?: boolean | undefined;
    onCommit: (value: number) => void;
    onReject?: (() => void) | undefined;
}

export const MeasureField: Component<MeasureFieldProps> = (props) => {
    const text = () => (props.value === undefined ? '' : measureText(props.value, props.unit));
    return (
        <input
            id={props.id}
            class="nge-form__input"
            type="number"
            data-nge-typed=""
            aria-label={props.label}
            title={props.title ?? unitHint(props.unit)}
            min={measureText(props.min, props.unit)}
            max={measureText(props.max, props.unit)}
            step={MEASURE_STEP[props.unit]}
            value={text()}
            placeholder={props.mixed ? t('Mixed') : undefined}
            disabled={
                props.disabled === true || (props.value === undefined && props.mixed !== true)
            }
            autofocus={props.autofocus === true}
            onChange={(e) => {
                const input = e.currentTarget;
                /* Text that is no number reads as an empty value. */
                if (input.value !== text() || input.validity.badInput) {
                    const value = readMeasure(input.value, props.unit, props.min, props.max);
                    if (value === undefined) props.onReject?.();
                    else props.onCommit(value);
                }
                /* Whatever became of it, the field shows the value. */
                showNumber(input, text());
            }}
        />
    );
};
