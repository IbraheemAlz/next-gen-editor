/* Issue #979 - a number typed by hand arrives as it was typed. */
import { createRoot, createSignal } from 'solid-js';
import { describe, expect, it } from 'vitest';
import { penWidth } from './borderPen';
import { bindNumber, numberIn } from './numberBox';

/** A number input as the browser has it: a text that is no number yet
 *  ("10.", "-") stands in the box and reads as an empty value. */
class NumberInput {
    shown = '';
    static read = (text: string) => (/^-?(\d+(\.\d+)?|\.\d+)$/.test(text) ? text : '');
    get value() {
        return NumberInput.read(this.shown);
    }
    set value(text: string) {
        this.shown = NumberInput.read(text);
    }
}

/** A box over `start`, as a dialog holds it. */
function boxOver(start: number | undefined) {
    const input = new NumberInput();
    const [value, setValue] = createSignal(start);
    createRoot(() =>
        bindNumber(
            () => input,
            () => value(),
        ),
    );
    return {
        input,
        value,
        setValue,
        /** Select the text and type over it, one key at a time. */
        type(text: string) {
            input.shown = '';
            for (const key of text) {
                input.shown += key;
                setValue(numberIn(input.value));
            }
        },
    };
}

describe('a number box that reports while the user types', () => {
    it('shows the value it opens with', () => {
        expect(boxOver(12).input.shown).toBe('12');
        expect(boxOver(undefined).input.shown).toBe('');
        expect(boxOver(NaN).input.shown).toBe('');
    });

    it('takes 10.5 typed by hand', () => {
        const box = boxOver(12);
        box.type('10.5');
        expect(box.input.shown).toBe('10.5');
        expect(box.value()).toBe(10.5);
        box.type('0.05');
        expect(box.input.shown).toBe('0.05');
        expect(box.value()).toBe(0.05);
    });

    it('is written when the value is changed from outside', () => {
        const box = boxOver(12);
        box.type('10.5');
        box.setValue(8);
        expect(box.input.shown).toBe('8');
        box.setValue(undefined);
        expect(box.input.shown).toBe('');
    });

    it('keeps the way the number was written', () => {
        const box = boxOver(12);
        box.type('12.0');
        expect(box.input.shown).toBe('12.0');
        box.type('');
        expect(box.input.shown).toBe('');
    });
});

describe('the width of the border pen', () => {
    it('takes 12 typed by hand, although 1 is below the thinnest line', () => {
        const box = boxOver(4);
        box.type('12');
        expect(box.input.shown).toBe('12');
        expect(penWidth(box.value() ?? NaN)).toBe(12);
    });

    it("stays inside Word's range", () => {
        expect(penWidth(1)).toBe(2);
        expect(penWidth(99)).toBe(48);
        expect(penWidth(NaN)).toBe(4);
    });
});
