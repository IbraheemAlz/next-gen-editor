import { describe, expect, it } from 'vitest';
import type { AttrsMixed, TextAttrs } from '@nge/core';
import {
    effectsPatch,
    effectsProblem,
    effectsSeed,
    FIRST_SPACING_PT,
    NO_EFFECTS,
    withWay,
    type EffectsDraft,
} from './fontEffects';

const attrs = (effects: TextAttrs['effects']): TextAttrs => ({ effects }) as TextAttrs;
const mixed = (hidden: boolean): AttrsMixed => ({ hidden }) as AttrsMixed;

describe('the Font dialog effects', () => {
    it('words the engine values as Word does', () => {
        const seed = effectsSeed(
            attrs({ hidden: true, scale_pct: 150, spacing_pt: -0.5, position_pt: 3 }),
            undefined,
        );
        expect(seed).toEqual({
            ...NO_EFFECTS,
            hidden: true,
            scale: 150,
            spacing: { way: 'less', by: 0.5 },
            position: { way: 'more', by: 3 },
        });
        expect(effectsSeed(undefined, undefined)).toEqual(NO_EFFECTS);
    });

    /* Issues #1208 / #912. */
    it('shows and changes lines, marks, kerning and ligatures', () => {
        const kinds = { standard: true, contextual: true, historical: false, discretional: false };
        const seed = effectsSeed(
            attrs({
                double_strike: true,
                underline_color: { r: 255, g: 0, b: 0, a: 255 },
                emphasis: 'UnderDot',
                kerning_from_pt: 14,
                ligatures: kinds,
            }),
            undefined,
        );
        expect(seed).toEqual({
            ...NO_EFFECTS,
            double_strike: true,
            line: '#ff0000',
            mark: 'UnderDot',
            kerning: 14,
            ligatures: 'contextual',
        });
        expect(effectsPatch(seed, seed)).toBeUndefined();
        const none = effectsPatch(seed, NO_EFFECTS);
        expect(none).toMatchObject({ double_strike: false, emphasis: 'None', kerning_from_pt: 0 });
        /* The text's own colour is "automatic" on the wire. */
        expect(none?.underline_color?.a).toBe(0);
        expect(none?.ligatures).toEqual({ ...kinds, standard: false, contextual: false });
        expect(effectsPatch(NO_EFFECTS, { ...NO_EFFECTS, line: '#1155cc' })).toEqual({
            underline_color: { r: 0x11, g: 0x55, b: 0xcc, a: 255 },
        });
    });

    it('offers no choice for ligatures Word has no words for', () => {
        const odd = { standard: true, contextual: false, historical: true, discretional: false };
        const seed = effectsSeed(attrs({ ligatures: odd }), undefined);
        expect(seed.ligatures).toBeUndefined();
        expect(effectsPatch(seed, seed)).toBeUndefined();
        expect(effectsPatch(seed, { ...seed, ligatures: 'none' })?.ligatures?.standard).toBe(false);
    });

    it('asks for a size kerning can begin at', () => {
        for (const kerning of [Number.NaN, 0.5, 1639]) {
            expect(effectsProblem({ ...NO_EFFECTS, kerning })).toContain('Kerning');
        }
        expect(effectsProblem({ ...NO_EFFECTS, kerning: 1 })).toBeNull();
        expect(effectsProblem({ ...NO_EFFECTS, kerning: 0 })).toBeNull();
    });

    /* `<w:kern w:val="1"/>`, as LibreOffice wrote it: Apply refused everything. */
    it('asks nobody about the size a file begins at', () => {
        const seed = effectsSeed(attrs({ kerning_from_pt: 0.5 }), undefined);
        expect(effectsProblem({ ...seed, double_strike: true }, seed)).toBeNull();
        expect(effectsPatch(seed, { ...seed, double_strike: true })).toEqual({ double_strike: true });
        expect(effectsProblem({ ...seed, kerning: 0.75 }, seed)).toContain('Kerning');
    });

    it('sends only what changed', () => {
        const seed = effectsSeed(
            attrs({ hidden: false, scale_pct: 100, spacing_pt: 2, position_pt: 0 }),
            undefined,
        );
        expect(effectsPatch(seed, seed)).toBeUndefined();
        expect(effectsPatch(seed, { ...seed, hidden: true })).toEqual({ hidden: true });
        const less = { ...seed, spacing: { way: 'less', by: 2 } as const };
        expect(effectsPatch(seed, less)).toEqual({ spacing_pt: -2 });
        const none = { ...seed, spacing: withWay(seed.spacing, 'normal', FIRST_SPACING_PT) };
        expect(effectsPatch(seed, none)).toEqual({ spacing_pt: 0 });
        expect(effectsPatch(seed, { ...seed, scale: 80 })).toEqual({ scale_pct: 80 });
    });

    it('can clear hidden text a selection only partly holds', () => {
        const seed = effectsSeed(attrs(undefined), mixed(true));
        expect(seed.hidden).toBe('mixed');
        expect(effectsPatch(seed, seed)).toBeUndefined();
        expect(effectsPatch(seed, { ...seed, hidden: false })).toEqual({ hidden: false });
        expect(effectsPatch(seed, { ...seed, hidden: true })).toEqual({ hidden: true });
    });

    it("starts a distance at Word's first value and keeps one that is there", () => {
        expect(withWay({ way: 'normal', by: 0 }, 'more', 1)).toEqual({ way: 'more', by: 1 });
        expect(withWay({ way: 'more', by: 4 }, 'less', 1)).toEqual({ way: 'less', by: 4 });
    });

    /* Issue #917 - a character style may say nothing of any of them. */
    it('leaves alone what a style does not say', () => {
        const silent: EffectsDraft = {
            hidden: 'mixed',
            scale: undefined,
            spacing: undefined,
            position: undefined,
            double_strike: undefined,
            line: undefined,
            mark: undefined,
            kerning: undefined,
            ligatures: undefined,
        };
        const patch = (now: object) => effectsPatch(silent, { ...silent, ...now });
        expect(patch({})).toBeUndefined();
        expect(patch({ hidden: false })).toEqual({ hidden: false });
        expect(patch({ scale: 100 })).toEqual({ scale_pct: 100 });
        const spacing = withWay(undefined, 'more', FIRST_SPACING_PT);
        expect(patch({ spacing })).toEqual({ spacing_pt: 1 });
        expect(patch({ position: withWay(undefined, 'normal', 3) })).toEqual({ position_pt: 0 });
        expect(effectsProblem(silent)).toBeNull();
        expect(effectsProblem({ ...silent, scale: 601 })).toContain('Scale');
    });

    /* Issue #1344 - what the text does not agree on is an empty box. */
    it('opens empty where the text differs, and every value is a choice', () => {
        const flags = { scale: true, spacing: true, position: true } as AttrsMixed;
        const drawn = { double_strike: true, underline_color: true, emphasis: true };
        const asked = { kerning: true, ligatures: true };
        const open = effectsSeed(attrs(undefined), { ...drawn, ...asked } as AttrsMixed);
        expect(open).toEqual({
            ...NO_EFFECTS,
            double_strike: undefined,
            line: undefined,
            mark: undefined,
            kerning: undefined,
            ligatures: undefined,
        });
        expect(effectsPatch(open, open)).toBeUndefined();
        expect(effectsProblem(open, open)).toBeNull();
        expect(effectsPatch(open, { ...open, kerning: 0 })).toEqual({ kerning_from_pt: 0 });
        const first = attrs({ hidden: false, scale_pct: 100, spacing_pt: 0, position_pt: 3 });
        const seed = effectsSeed(first, flags);
        expect(seed).toEqual({
            ...NO_EFFECTS,
            hidden: false,
            scale: undefined,
            spacing: undefined,
            position: undefined,
        });
        expect(effectsPatch(seed, seed)).toBeUndefined();
        expect(effectsProblem(seed, seed)).toBeNull();
        /* The first letter's own values too. */
        const normal = {
            ...seed,
            scale: 100,
            spacing: withWay(seed.spacing, 'normal', 1),
            position: { way: 'more', by: 3 } as const,
        };
        expect(effectsPatch(seed, normal)).toEqual({
            scale_pct: 100,
            spacing_pt: 0,
            position_pt: 3,
        });
        /* A number typed into the empty box and taken back says nothing. */
        const emptied = { ...seed, scale: Number.NaN };
        expect(effectsPatch(seed, emptied)).toBeUndefined();
        expect(effectsProblem(emptied, seed)).toBeNull();
        expect(effectsProblem(emptied, NO_EFFECTS)).toContain('Scale');
        /* One differs, the others are shown. */
        const some = effectsSeed(first, { scale: true } as AttrsMixed);
        expect(some).toEqual({
            ...NO_EFFECTS,
            hidden: false,
            scale: undefined,
            spacing: { way: 'normal', by: 0 },
            position: { way: 'more', by: 3 },
        });
    });

    it('refuses what Word refuses', () => {
        expect(effectsProblem(NO_EFFECTS)).toBeNull();
        expect(effectsProblem({ ...NO_EFFECTS, scale: 0 })).toContain('Scale');
        expect(effectsProblem({ ...NO_EFFECTS, scale: Number.NaN })).toContain('Scale');
        const far = { way: 'more', by: 2000 } as const;
        expect(effectsProblem({ ...NO_EFFECTS, spacing: far })).toContain('Spacing');
        expect(effectsProblem({ ...NO_EFFECTS, position: far })).toContain('Position');
    });
});
