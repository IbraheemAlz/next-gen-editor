import { describe, expect, it } from 'vitest';
import { copies, createTextDrag, holdsText, isText, type PressOnText } from './text-drag';

const PRESS: PressOnText = {
    pointerType: 'mouse',
    button: 0,
    shiftKey: false,
    text: true,
    inside: true,
    painting: false,
};

describe('a press on the selected text (issue #1239)', () => {
    it('holds it, and only such a press does', () => {
        expect(holdsText(PRESS)).toBe(true);
        const others: Partial<PressOnText>[] = [
            { pointerType: 'touch' },
            { pointerType: 'pen' },
            { button: 2 },
            { shiftKey: true },
            { text: false },
            { inside: false },
            { painting: true },
        ];
        for (const other of others) expect(holdsText({ ...PRESS, ...other })).toBe(false);
    });

    it('is on text: no cells, no picture, no first words and no box of a control', () => {
        const typed = { placeholder: false, kind: { type: 'RICH_TEXT' } };
        expect(isText('LINEAR', undefined)).toBe(true);
        expect(isText('LINEAR', typed)).toBe(true);
        expect(isText('LINEAR', { ...typed, placeholder: true })).toBe(false);
        expect(isText('LINEAR', { ...typed, kind: { type: 'CHECK_BOX' } })).toBe(false);
        for (const kind of ['TABLE_CELLS', 'OBJECT', 'EQUATION']) {
            expect(isText(kind, undefined)).toBe(false);
        }
    });

    it('is a click until the pointer has gone a few pixels', () => {
        const drag = createTextDrag({ x: 10, y: 10 }, 4);
        expect(drag.move({ x: 12, y: 13 }, 1)).toBe('held');
        expect(drag.move({ x: 14, y: 10 }, 1)).toBe('held');
        expect(drag.move({ x: 14, y: 12 }, 1)).toBe('dragged');
    });

    it('stays a drag on the way back', () => {
        const drag = createTextDrag({ x: 10, y: 10 }, 4);
        drag.move({ x: 60, y: 10 }, 1);
        expect(drag.move({ x: 10, y: 10 }, 1)).toBe('dragged');
    });

    it('ends for good with another button, a lost release and Escape', () => {
        for (const buttons of [0, 3, 2]) {
            const drag = createTextDrag({ x: 0, y: 0 }, 4);
            drag.move({ x: 50, y: 0 }, 1);
            expect(drag.move({ x: 60, y: 0 }, buttons)).toBe('over');
            expect(drag.move({ x: 70, y: 0 }, 1)).toBe('over');
        }
        const drag = createTextDrag({ x: 0, y: 0 }, 4);
        drag.move({ x: 50, y: 0 }, 1);
        drag.cancel();
        expect(drag.state()).toBe('over');
        expect(drag.move({ x: 90, y: 0 }, 1)).toBe('over');
    });

    it('copies with Ctrl, on a Mac with Option', () => {
        const key = { ctrlKey: false, altKey: false };
        expect(copies({ ...key, ctrlKey: true }, false)).toBe(true);
        expect(copies({ ...key, altKey: true }, false)).toBe(false);
        expect(copies({ ...key, altKey: true }, true)).toBe(true);
        expect(copies({ ...key, ctrlKey: true }, true)).toBe(false);
        expect(copies(key, false)).toBe(false);
    });
});
