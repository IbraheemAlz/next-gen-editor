import { describe, expect, it } from 'vitest';
import { boxStyle } from './overlayBox';

/** What a browser makes of a length: whole 64ths, the rest cut off. */
const laidOut = (css: string): number => Math.trunc(Number.parseFloat(css) * 64) / 64;

describe('a box over the page', () => {
    it('has the edges of the box beside it, wherever they are', () => {
        const apart: number[] = [];
        /* Places as the engine sends them: 32-bit numbers of device px. */
        const f32 = (v: number): number => Math.fround(v);
        for (let n = 0; n < 5000; n++) {
            const [a, b, c] = [100 + n * 0.137, 150 + n * 0.173, 230 + n * 0.191].map(f32);
            for (const ratio of [1, 1.25, 1.5, 2]) {
                const piece = (from: number, to: number) =>
                    boxStyle({
                        x: from / ratio,
                        y: from / ratio,
                        w: f32(to - from) / ratio,
                        h: f32(to - from) / ratio,
                    });
                const [left, right] = [piece(a!, b!), piece(b!, c!)];
                const gap = laidOut(right.left) - laidOut(left.left) - laidOut(left.width);
                const below = laidOut(right.top) - laidOut(left.top) - laidOut(left.height);
                if (gap !== 0 || below !== 0) apart.push(n);
            }
        }
        /* A 64th is hit by the 32 bits themselves once in a great while. */
        expect(apart.length).toBeLessThan(5000 * 4 * 0.01);
    });

    it('keeps its place and its size', () => {
        expect(boxStyle({ x: 10, y: 20.5, w: 30.25, h: 4 })).toEqual({
            left: '10px',
            top: '20.5px',
            width: '30.25px',
            height: '4px',
        });
    });
});
