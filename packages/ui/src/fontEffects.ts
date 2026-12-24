/**
 * The "Effects" and "Advanced" parts of the Font dialog (issues #857 / #855)
 * without their DOM: hidden text, and the character scale, spacing and
 * position the way Word's dialog words them ("Expanded by 1 pt").
 */
import type { AttrsMixed, TextAttrs, TextEffectsPatch } from '@nge/core';
import { t } from './language';

/** Which way a distance goes: "Normal", "Expanded" / "Raised", "Condensed" /
 *  "Lowered". */
export type Way = 'normal' | 'more' | 'less';

export interface Offset {
    way: Way;
    /** Points, never negative. */
    by: number;
}

/** `undefined` is a field the dialog leaves as it is ("Edit style"). */
export interface EffectsDraft {
    /** `mixed`: the selection holds hidden and visible text, or the field is
     *  left as it is. */
    hidden: boolean | 'mixed';
    /** Percent. */
    scale: number | undefined;
    spacing: Offset | undefined;
    position: Offset | undefined;
}

/** What Word offers first when a distance is switched on (points). */
export const FIRST_SPACING_PT = 1;
export const FIRST_POSITION_PT = 3;

export const MIN_SCALE_PCT = 1;
export const MAX_SCALE_PCT = 600;
/** Word's limit for spacing and position (points). */
export const MAX_OFFSET_PT = 1584;

/** f32 → f64 noise must not count as an edit. */
const round = (v: number): number => Math.round(v * 100) / 100;

const offsetOf = (pt: number): Offset => ({
    way: pt > 0 ? 'more' : pt < 0 ? 'less' : 'normal',
    by: Math.abs(round(pt)),
});

const signed = (o: Offset | undefined): number | undefined => {
    if (!o) return undefined;
    if (o.way === 'normal' || o.by === 0) return 0;
    return o.way === 'more' ? o.by : -o.by;
};

export const NO_EFFECTS: EffectsDraft = {
    hidden: false,
    scale: 100,
    spacing: { way: 'normal', by: 0 },
    position: { way: 'normal', by: 0 },
};

/** What "Edit style" opens with: every field is left as it is. */
export const UNTOUCHED_EFFECTS: EffectsDraft = {
    hidden: 'mixed',
    scale: undefined,
    spacing: undefined,
    position: undefined,
};

/** What the dialog opens with. */
export function effectsSeed(
    attrs: TextAttrs | undefined,
    mixed: AttrsMixed | undefined,
): EffectsDraft {
    const e = attrs?.effects;
    return {
        hidden: mixed?.hidden === true ? 'mixed' : e?.hidden === true,
        scale: round(e?.scale_pct ?? 100),
        spacing: offsetOf(e?.spacing_pt ?? 0),
        position: offsetOf(e?.position_pt ?? 0),
    };
}

/** `o` after the user picked `way`: a distance that was off starts at
 *  Word's first value. */
export function withWay(o: Offset | undefined, way: Way, first: number): Offset {
    if (way === 'normal') return { way, by: 0 };
    return { way, by: o && o.by !== 0 ? o.by : first };
}

/** The changes between `seed` and `draft`; `undefined` when there are none. */
export function effectsPatch(seed: EffectsDraft, draft: EffectsDraft): TextEffectsPatch | undefined {
    const patch: TextEffectsPatch = {};
    if (draft.hidden !== seed.hidden && draft.hidden !== 'mixed') patch.hidden = draft.hidden;
    const changed = (now: number | undefined, was: number | undefined): now is number =>
        now !== undefined && now !== was;
    if (changed(draft.scale, seed.scale)) patch.scale_pct = draft.scale;
    const [spacing, position] = [signed(draft.spacing), signed(draft.position)];
    if (changed(spacing, signed(seed.spacing))) patch.spacing_pt = spacing;
    if (changed(position, signed(seed.position))) patch.position_pt = position;
    return Object.keys(patch).length === 0 ? undefined : patch;
}

/** Why `draft` cannot be applied, or `null`. */
export function effectsProblem(draft: EffectsDraft): string | null {
    const { scale = 100, spacing, position } = draft;
    if (!Number.isFinite(scale) || scale < MIN_SCALE_PCT || scale > MAX_SCALE_PCT) {
        return t('Scale must be between {min} and {max} %.', {
            min: MIN_SCALE_PCT,
            max: MAX_SCALE_PCT,
        });
    }
    for (const [problem, o] of [
        ['Spacing must be between 0 and {max} pt.', spacing],
        ['Position must be between 0 and {max} pt.', position],
    ] as const) {
        if (o && (!Number.isFinite(o.by) || o.by < 0 || o.by > MAX_OFFSET_PT)) {
            return t(problem, { max: MAX_OFFSET_PT });
        }
    }
    return null;
}
