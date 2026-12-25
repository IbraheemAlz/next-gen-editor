/**
 * The "Effects" and "Advanced" parts of the Font dialog (issues #857 / #855)
 * without their DOM: hidden text, and the character scale, spacing and
 * position the way Word's dialog words them ("Expanded by 1 pt"); a double
 * line through the text and the colour of the one under it (issue #1208);
 * emphasis marks, kerning and ligatures (issue #912).
 */
import type { AttrsMixed, EmphasisMark, TextAttrs, TextEffectsPatch } from '@nge/core';
import { t } from './language';
import { LIGATURES, ligatureChoice, type LigatureChoice } from './letterLooks';
import { AUTOMATIC_COLOR, fromHex, toHex } from './pagePalette';

/** The line under the text has the text's own colour. */
export const AUTOMATIC_LINE = 'automatic';

/** Which way a distance goes: "Normal", "Expanded" / "Raised", "Condensed" /
 *  "Lowered". */
export type Way = 'normal' | 'more' | 'less';

export interface Offset {
    way: Way;
    /** Points, never negative. */
    by: number;
}

/** `undefined` is a field that is left as it is: what the selected text does
 *  not agree on (issue #1344), or a character style says nothing of
 *  (`styleForm.ts`). */
export interface EffectsDraft {
    /** `mixed`: the selection holds hidden and visible text, or the field is
     *  left as it is. */
    hidden: boolean | 'mixed';
    /** Percent; NaN while the box is empty. */
    scale: number | undefined;
    spacing: Offset | undefined;
    position: Offset | undefined;
    double_strike: boolean | undefined;
    /** `#rrggbb` or `AUTOMATIC_LINE`. */
    line: string | undefined;
    mark: EmphasisMark | undefined;
    /** Points and above; 0: no kerning. NaN while the box is empty. */
    kerning: number | undefined;
    /** Also `undefined` for kinds Word's list does not have. */
    ligatures: LigatureChoice | undefined;
}

/** What Word offers first when a distance is switched on (points). */
export const FIRST_SPACING_PT = 1;
export const FIRST_POSITION_PT = 3;

/** Text of every size, as in a new document of Word. */
export const FIRST_KERNING_PT = 1;
export const MAX_KERNING_PT = 1638;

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
    double_strike: false,
    line: AUTOMATIC_LINE,
    mark: 'None',
    kerning: 0,
    ligatures: 'none',
};

/** What the dialog opens with. Issue #1344 - what the text does not agree on
 *  is `undefined`: an empty box, in which every value is a choice, "Normal"
 *  too. */
export function effectsSeed(
    attrs: TextAttrs | undefined,
    mixed: AttrsMixed | undefined,
): EffectsDraft {
    const e = attrs?.effects;
    const agreed = <V>(differs: boolean | undefined, value: V): V | undefined =>
        differs === true ? undefined : value;
    const line = e?.underline_color;
    return {
        hidden: mixed?.hidden === true ? 'mixed' : e?.hidden === true,
        scale: mixed?.scale === true ? undefined : round(e?.scale_pct ?? 100),
        spacing: mixed?.spacing === true ? undefined : offsetOf(e?.spacing_pt ?? 0),
        position: mixed?.position === true ? undefined : offsetOf(e?.position_pt ?? 0),
        double_strike: agreed(mixed?.double_strike, e?.double_strike === true),
        line: agreed(mixed?.underline_color, line ? toHex(line) : AUTOMATIC_LINE),
        mark: agreed(mixed?.emphasis, e?.emphasis ?? 'None'),
        kerning: agreed(mixed?.kerning, round(e?.kerning_from_pt ?? 0)),
        ligatures: agreed(mixed?.ligatures, e?.ligatures ? ligatureChoice(e.ligatures) : 'none'),
    };
}

/** `o` after the user picked `way`: a distance that was off starts at
 *  Word's first value. */
export function withWay(o: Offset | undefined, way: Way, first: number): Offset {
    if (way === 'normal') return { way, by: 0 };
    return { way, by: o && o.by !== 0 ? o.by : first };
}

/** An empty Scale box says nothing where it was empty at first. */
const saysNoScale = (seed: EffectsDraft, draft: EffectsDraft): boolean =>
    draft.scale === undefined || (Number.isNaN(draft.scale) && seed.scale === undefined);

/** So does an empty box for kerning, and the size a file says: LibreOffice begins at half
 *  a point, which nobody can enter. */
const saysNoKerning = (seed: EffectsDraft, draft: EffectsDraft): boolean =>
    draft.kerning === undefined ||
    draft.kerning === seed.kerning ||
    (Number.isNaN(draft.kerning) && seed.kerning === undefined);

/** The changes between `seed` and `draft`; `undefined` when there are none. */
export function effectsPatch(seed: EffectsDraft, draft: EffectsDraft): TextEffectsPatch | undefined {
    const patch: TextEffectsPatch = {};
    if (draft.hidden !== seed.hidden && draft.hidden !== 'mixed') patch.hidden = draft.hidden;
    const changed = (now: number | undefined, was: number | undefined): now is number =>
        now !== undefined && now !== was;
    if (!saysNoScale(seed, draft) && changed(draft.scale, seed.scale)) {
        patch.scale_pct = draft.scale;
    }
    const [spacing, position] = [signed(draft.spacing), signed(draft.position)];
    if (changed(spacing, signed(seed.spacing))) patch.spacing_pt = spacing;
    if (changed(position, signed(seed.position))) patch.position_pt = position;
    const { double_strike, line, mark, kerning, ligatures } = draft;
    if (double_strike !== undefined && double_strike !== seed.double_strike) {
        patch.double_strike = double_strike;
    }
    if (line !== undefined && line !== seed.line) {
        const color = line === AUTOMATIC_LINE ? AUTOMATIC_COLOR : fromHex(line);
        if (color) patch.underline_color = color;
    }
    if (mark !== undefined && mark !== seed.mark) patch.emphasis = mark;
    if (!saysNoKerning(seed, draft) && changed(kerning, seed.kerning)) {
        patch.kerning_from_pt = kerning;
    }
    const kinds = LIGATURES.find(({ value }) => value === ligatures)?.kinds;
    if (kinds && ligatures !== seed.ligatures) patch.ligatures = kinds;
    return Object.keys(patch).length === 0 ? undefined : patch;
}

/** Why `draft` cannot be applied over text that had `seed`, or `null`. */
export function effectsProblem(draft: EffectsDraft, seed = NO_EFFECTS): string | null {
    const { spacing, position } = draft;
    const scale = saysNoScale(seed, draft) ? 100 : draft.scale!;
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
    const kerning = saysNoKerning(seed, draft) ? 0 : draft.kerning!;
    if (kerning !== 0 && !(kerning >= FIRST_KERNING_PT && kerning <= MAX_KERNING_PT)) {
        return t('Kerning must begin between {min} and {max} pt.', {
            min: FIRST_KERNING_PT,
            max: MAX_KERNING_PT,
        });
    }
    return null;
}
