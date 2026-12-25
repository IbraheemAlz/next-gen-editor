/**
 * ToolbarNumber — a number of the paragraph in a box of the ribbon (issue
 * #815: its spacing; issue #863: its indents). `unit` is the one the box
 * shows; the value is in points.
 *
 * The text is the user's while they edit it (`createDraftInput`, issue #838):
 * there is no `value={…}` binding, and the engine's value is written only
 * while nobody is typing, so a reply that lands between two keystrokes cannot
 * take the first one away.
 *
 * As in Word: Enter applies the text and returns to the document; leaving the
 * box, or a step of its arrows, applies it too; Escape puts the old value back
 * and returns. A blank box means the selected paragraphs differ, and applying
 * a blank one changes nothing.
 */
import { createEffect, type Component, type JSX } from 'solid-js';
import { createDraftInput } from './createDraftInput';
import { focusEditorInput } from './focus';
import { leaveOnPress } from './leaveOnPress';
import { markOnClick } from './markOnClick';
import { measureText, PT_PER, typedPoints, type MeasureUnit } from './measure';
import { showNumber } from './numberKeys';

export interface ToolbarNumberProps {
    /** In front of the box. */
    face: JSX.Element;
    /** Its name, unit included. */
    label: string;
    title: string;
    /** Points; `undefined`: the selected paragraphs differ. */
    value: number | undefined;
    unit: MeasureUnit;
    step: number;
    /** The limits of its arrows, points. */
    min: number;
    max: number;
    disabled: boolean;
    /** The command it sends, written out where the box is used
     *  (`tools/parity` reads it there). */
    'data-nge-command': string;
    onCommit: (pt: number) => Promise<unknown>;
}

export const ToolbarNumber: Component<ToolbarNumberProps> = (props) => {
    let el: HTMLInputElement | undefined;
    const shown = () => (props.value === undefined ? '' : measureText(props.value, props.unit));
    const draft = createDraftInput((raw) => {
        /* What the box shows is rounded: it goes back only when edited. */
        if (raw === shown()) return;
        /* Beyond the limits the engine refuses, and the toast says so. */
        const pt = typedPoints(raw, props.unit, -Infinity, Infinity);
        return pt === undefined ? undefined : props.onCommit(pt);
    });
    createEffect(() => {
        const engine = shown();
        if (!draft.editing() && el) showNumber(el, engine);
    });
    leaveOnPress(() => el, draft.editing);
    markOnClick(() => el);
    /* Enter and Escape give the focus back themselves: the `change` their
       blur() fires must not apply the text again (Enter) or at all (Escape). */
    let handingBack = false;
    const handBack = () => {
        handingBack = true;
        el?.blur();
        handingBack = false;
        focusEditorInput();
    };
    return (
        <label class="nge-ribbon__label">
            <span aria-hidden="true">{props.face}</span>
            <input
                ref={el}
                class="nge-ribbon__number"
                type="number"
                data-nge-typed=""
                min={props.min / PT_PER[props.unit]}
                max={props.max / PT_PER[props.unit]}
                step={props.step}
                aria-label={props.label}
                title={props.title}
                disabled={props.disabled}
                {...{ 'data-nge-command': props['data-nge-command'] }}
                onInput={() => draft.typed()}
                onChange={(e) => {
                    if (!handingBack) void draft.commit(e.currentTarget.value);
                }}
                onBlur={() => draft.left()}
                onKeyDown={(e) => {
                    if (e.key === 'Enter') {
                        e.preventDefault();
                        void draft.commit(e.currentTarget.value);
                        handBack();
                    } else if (e.key === 'Escape') {
                        e.preventDefault();
                        draft.drop();
                        handBack();
                    }
                }}
            />
        </label>
    );
};
