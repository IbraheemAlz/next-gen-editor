/**
 * The Font dialog's "Latin text" and "Complex scripts" sections without their
 * DOM (issue #420): what a section opens with, what of it goes out, and what
 * is refused.
 *
 * Issue #430 - a value the selected text does not agree on is `undefined`: an
 * empty box, an undecided check mark. It stays as it is in the text until the
 * user says something, and then any value is a change, the one of the first
 * character too.
 */
import type { BridgeSlotFormat, FontSlot, SlotFormatPatch, TextEffectsPatch } from '@nge/core';
import { t } from './language';

export interface SlotDraft {
    /** Font-registry / resolution id of the family. */
    family: string | undefined;
    /** Points; NaN while the box is empty. */
    size: number | undefined;
    bold: boolean | undefined;
    italic: boolean | undefined;
}

/** Word's size range (pt). */
export const MIN_PT = 1;
export const MAX_PT = 1638;

/** f32 → f64 noise (`10.5000001`) must not count as an edit. */
export function roundPt(pt: number): number {
    return Math.round(pt * 100) / 100;
}

export function slotSeed(format: BridgeSlotFormat): SlotDraft {
    const { mixed } = format;
    return {
        family: mixed?.font_family === true ? undefined : format.font_family,
        size: mixed?.font_size === true ? undefined : roundPt(format.font_size),
        bold: mixed?.bold === true ? undefined : format.bold,
        italic: mixed?.italic === true ? undefined : format.italic,
    };
}

/** An empty box over sizes that differ says nothing, as it did at first. */
const saysNoSize = (seed: SlotDraft, draft: SlotDraft): boolean =>
    draft.size === undefined || (Number.isNaN(draft.size) && seed.size === undefined);

/** The changes between `seed` and `draft`; empty when there are none. */
export function slotPatch(seed: SlotDraft, draft: SlotDraft): SlotFormatPatch {
    const patch: SlotFormatPatch = {};
    if (draft.family && draft.family !== seed.family) patch.fontFamily = draft.family;
    if (!saysNoSize(seed, draft) && draft.size !== seed.size) patch.fontSize = draft.size!;
    if (draft.bold !== undefined && draft.bold !== seed.bold) patch.bold = draft.bold;
    if (draft.italic !== undefined && draft.italic !== seed.italic) patch.italic = draft.italic;
    return patch;
}

const VALUES = ['fontFamily', 'fontSize', 'bold', 'italic'] as const;

/** What OK sends, one undo step together (issue #1345): what both sets are
 *  given alike goes to both, as from the ribbon, and with it the `effects` and
 *  the `lines`, which are for every script; the rest goes to its own set. */
export function slotFormats(
    latin: SlotFormatPatch,
    complex: SlotFormatPatch,
    effects?: TextEffectsPatch,
    lines?: Pick<SlotFormatPatch, 'underline' | 'strike'>,
): [FontSlot, SlotFormatPatch][] {
    const alike = (key: (typeof VALUES)[number]) => latin[key] === complex[key];
    const of = (from: SlotFormatPatch, shared: boolean): SlotFormatPatch =>
        Object.fromEntries(
            VALUES.filter((key) => from[key] !== undefined && alike(key) === shared).map(
                (key) => [key, from[key]],
            ),
        );
    const all: [FontSlot, SlotFormatPatch][] = [
        ['Both', { ...of(latin, true), ...lines, ...(effects && { effects }) }],
        ['Latin', of(latin, false)],
        ['ComplexScript', of(complex, false)],
    ];
    return all.filter(([, format]) => Object.keys(format).length > 0);
}

/** Why `draft` cannot be applied, or `null`. */
export function sizeProblem(seed: SlotDraft, draft: SlotDraft): string | null {
    if (saysNoSize(seed, draft)) return null;
    const pt = draft.size!;
    if (Number.isFinite(pt) && pt >= MIN_PT && pt <= MAX_PT) return null;
    return t('size must be between {min} and {max} pt.', { min: MIN_PT, max: MAX_PT });
}
