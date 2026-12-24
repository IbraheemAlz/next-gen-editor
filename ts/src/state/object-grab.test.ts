import { describe, expect, it, vi } from 'vitest';
import { grabSelected, onGrab } from './object-grab';

const press = { pointerId: 1 } as PointerEvent;

describe('object-grab', () => {
    it('hands the press to the overlay of its own page', () => {
        const [first, second] = [vi.fn(), vi.fn()];
        const [offFirst, offSecond] = [onGrab(0, first), onGrab(1, second)];
        grabSelected(1, press);
        expect(first).not.toHaveBeenCalled();
        expect(second).toHaveBeenCalledExactlyOnceWith(press);
        offFirst();
        offSecond();
    });

    it('a page without an overlay takes nothing', () => {
        expect(() => grabSelected(7, press)).not.toThrow();
    });

    it('an overlay that goes late does not take its successor away', () => {
        const [old, now] = [vi.fn(), vi.fn()];
        const offOld = onGrab(0, old);
        const offNow = onGrab(0, now);
        offOld();
        grabSelected(0, press);
        expect(now).toHaveBeenCalledOnce();
        offNow();
        grabSelected(0, press);
        expect(now).toHaveBeenCalledOnce();
    });
});
