import { describe, expect, it } from 'vitest';
import { holdBeside } from './text-over';

/* Issue #123 */
describe('what takes hold of an object behind the text', () => {
    const frame = { x: 100, y: 50, w: 200, h: 100 };

    it('is the whole frame where no text stands over it', () => {
        expect(holdBeside(frame, 0, [])).toBeUndefined();
    });

    it('is the frame without the lines over it', () => {
        const line = { x: 90, y: 60, w: 60, h: 14 };
        expect(holdBeside(frame, 0, [line])).toBe(
            'polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ' +
                '-10.00px 10.00px, 50.00px 10.00px, 50.00px 24.00px, -10.00px 24.00px, ' +
                '-10.00px 10.00px, 0 0)',
        );
    });

    it('has the lines upright on the page when the object is turned', () => {
        /* A quarter clockwise: the page's right is the frame's top. The line
           lies on the frame's centre. */
        const line = { x: 180, y: 95, w: 40, h: 10 };
        expect(holdBeside(frame, 90, [line])).toBe(
            'polygon(evenodd, 0 0, 100% 0, 100% 100%, 0 100%, 0 0, ' +
                '95.00px 70.00px, 95.00px 30.00px, 105.00px 30.00px, 105.00px 70.00px, ' +
                '95.00px 70.00px, 0 0)',
        );
    });
});
