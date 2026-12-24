import { describe, expect, it } from 'vitest';
import { DirectionKeys, withDirectionKey, writesFromTheRight } from './directionKeys';

/** `+Key` goes down, `-Key` comes up; the modifiers follow from the keys held.
 *  What the keys ask for, in order. */
function ask(...strokes: string[]): string[] {
    const keys = new DirectionKeys();
    const held = new Set<string>();
    const asked: string[] = [];
    for (const stroke of strokes) {
        const code = stroke.slice(1);
        if (stroke === '!') {
            keys.forget();
            continue;
        }
        if (stroke[0] === '+') held.add(code);
        else held.delete(code);
        const holds = (name: string): boolean => [...held].some((k) => k.startsWith(name));
        const e = {
            code,
            ctrlKey: holds('Control'),
            shiftKey: holds('Shift'),
            altKey: holds('Alt'),
            metaKey: holds('Meta'),
        };
        if (stroke[0] === '+') keys.down(e);
        else {
            const to = keys.up(e);
            if (to) asked.push(to);
        }
    }
    return asked;
}

const CTRL = '+ControlLeft';
const NO_CTRL = '-ControlLeft';

describe('Ctrl and a Shift key', () => {
    it('ask for the direction of the side they stand on, in whatever order they come and go', () => {
        expect(ask(CTRL, '+ShiftRight', '-ShiftRight', NO_CTRL)).toEqual(['Rtl']);
        expect(ask(CTRL, '+ShiftLeft', '-ShiftLeft', NO_CTRL)).toEqual(['Ltr']);
        expect(ask(CTRL, '+ShiftRight', NO_CTRL, '-ShiftRight')).toEqual(['Rtl']);
        expect(ask('+ShiftRight', '+ControlRight', '-ControlRight', '-ShiftRight')).toEqual(['Rtl']);
        expect(ask('+ShiftLeft', CTRL, '-ShiftLeft', NO_CTRL)).toEqual(['Ltr']);
        /* Ctrl stays down. */
        expect(
            ask(CTRL, '+ShiftRight', '-ShiftRight', '+ShiftLeft', '-ShiftLeft', NO_CTRL),
        ).toEqual(['Rtl', 'Ltr']);
    });

    it('ask for nothing when another key was pressed between, before or with them', () => {
        for (const key of ['KeyV', 'ArrowLeft', 'Space', 'AltLeft', 'AltRight', 'MetaLeft']) {
            const [on, off] = [`+${key}`, `-${key}`];
            expect(ask(CTRL, '+ShiftRight', on, off, '-ShiftRight', NO_CTRL), key).toEqual([]);
            expect(ask(CTRL, '+ShiftRight', on, '-ShiftRight', off, NO_CTRL), key).toEqual([]);
            expect(ask(CTRL, on, off, '+ShiftRight', '-ShiftRight', NO_CTRL), key).toEqual([]);
        }
        expect(ask('+AltLeft', CTRL, '+ShiftRight', '-ShiftRight', NO_CTRL)).toEqual([]);
        expect(ask(CTRL, '+ShiftRight', '+ShiftLeft', '-ShiftLeft', '-ShiftRight', NO_CTRL)).toEqual([]);
        expect(ask('+ShiftRight', '-ShiftRight')).toEqual([]);
        expect(ask(CTRL, NO_CTRL)).toEqual([]);
    });

    it('start anew with the next press', () => {
        const chord = [CTRL, '+ShiftRight', '-ShiftRight', NO_CTRL];
        expect(ask(CTRL, '+ShiftRight', '+KeyV', '-KeyV', '-ShiftRight', NO_CTRL, ...chord)).toEqual([
            'Rtl',
        ]);
        expect(ask('+KeyA', '-KeyA', ...chord)).toEqual(['Rtl']);
        expect(ask('!', ...chord)).toEqual(['Rtl']);
        /* The mouse was pressed while they were held. */
        expect(ask(CTRL, '+ShiftRight', '!', '-ShiftRight', NO_CTRL)).toEqual([]);
    });
});

it('is for somebody who writes from right to left', () => {
    expect(writesFromTheRight(['en-US', 'ar-SA'])).toBe(true);
    expect(writesFromTheRight(['he'])).toBe(true);
    expect(writesFromTheRight(['en-US', 'de', 'arn', 'pseudo'])).toBe(false);
    expect(writesFromTheRight([])).toBe(false);
});

it('stands behind the name of its button', () => {
    expect(withDirectionKey('Right to left', 'Rtl', false)).toBe('Right to left (Ctrl+Right Shift)');
    expect(withDirectionKey('Left to right', 'Ltr', false)).toBe('Left to right (Ctrl+Left Shift)');
    expect(withDirectionKey('Left to right', 'Ltr', true)).toBe('Left to right');
});
