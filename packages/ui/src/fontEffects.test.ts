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
            hidden: true,
            scale: 150,
            spacing: { way: 'less', by: 0.5 },
            position: { way: 'more', by: 3 },
        });
        expect(effectsSeed(undefined, undefined)).toEqual(NO_EFFECTS);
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

    it('refuses what Word refuses', () => {
        expect(effectsProblem(NO_EFFECTS)).toBeNull();
        expect(effectsProblem({ ...NO_EFFECTS, scale: 0 })).toContain('Scale');
        expect(effectsProblem({ ...NO_EFFECTS, scale: Number.NaN })).toContain('Scale');
        const far = { way: 'more', by: 2000 } as const;
        expect(effectsProblem({ ...NO_EFFECTS, spacing: far })).toContain('Spacing');
        expect(effectsProblem({ ...NO_EFFECTS, position: far })).toContain('Position');
    });
});
