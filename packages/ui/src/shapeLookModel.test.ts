import { describe, expect, it } from 'vitest';
import type { ShapeLook } from '@nge/core';
import { insetAsks, paletteHex, weightOf } from './shapeLookModel';

/* Issue #1304 - what is checked in the menus of a shape's fill and outline. */
const color = (r: number, g: number, b: number) => ({ r, g, b, a: 255 });

const look = (outline_width_emu: number, outlined = true): ShapeLook => ({
    can_fill: true,
    filled: true,
    outlined,
    outline_width_emu,
});

describe('paletteHex', () => {
    const palette = [
        { hex: '#156082', name: 'Accent' },
        { hex: '#c0e4f5', name: 'Lighter' },
    ];

    it('names the shade of the palette a file’s colour stands for', () => {
        expect(paletteHex(color(0xc1, 0xe4, 0xf4), palette)).toBe('#c0e4f5');
        expect(paletteHex(color(0x15, 0x60, 0x82), palette)).toBe('#156082');
    });

    it('leaves any other colour what it is', () => {
        expect(paletteHex(color(0xc4, 0xe4, 0xf5), palette)).toBe('#c4e4f5');
        expect(paletteHex(undefined, palette)).toBeUndefined();
    });
});

describe('weightOf', () => {
    it('is a weight of the list, or none', () => {
        expect(weightOf(look(9_525))).toBe(0.75);
        expect(weightOf(look(28_575))).toBe(2.25);
        expect(weightOf(look(20_000))).toBeUndefined();
        expect(weightOf(look(9_525, false))).toBeUndefined();
        expect(weightOf(undefined)).toBeUndefined();
    });
});

describe('insetAsks', () => {
    const was = { left_emu: 100, right_emu: 100, top_emu: 100, bottom_emu: 100 };

    it('keeps the side that was set just before', () => {
        const asks = insetAsks();
        const left = asks.ask('a', was, 'left_emu', 0);
        const top = asks.ask('a', was, 'top_emu', 5);
        expect(top.insets).toEqual({ ...was, left_emu: 0, top_emu: 5 });
        /* Both answered, and not read back yet. */
        left.answered(was);
        top.answered(was);
        const right = asks.ask('a', was, 'right_emu', 7);
        expect(right.insets).toEqual({ ...was, left_emu: 0, top_emu: 5, right_emu: 7 });
    });

    it('goes by what is read once that is news, as after an undo', () => {
        const asks = insetAsks();
        asks.ask('a', was, 'left_emu', 0).answered(was);
        expect(asks.ask('a', { ...was }, 'top_emu', 5).insets).toEqual({ ...was, top_emu: 5 });
    });

    it('takes nothing from another box or from what was refused', () => {
        const asks = insetAsks();
        const refused = asks.ask('a', was, 'left_emu', 0);
        expect(asks.ask('b', was, 'top_emu', 5).insets).toEqual({ ...was, top_emu: 5 });
        refused.answered(undefined);
        asks.ask('a', was, 'left_emu', 0).answered(undefined);
        expect(asks.ask('a', was, 'top_emu', 5).insets).toEqual({ ...was, top_emu: 5 });
    });
});
