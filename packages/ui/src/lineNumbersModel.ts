/**
 * lineNumbersModel — Word's Layout > Line Numbers (issue #865): the menu's
 * choices and the draft behind its options dialog. Pure and DOM-free.
 */
import type {
    BridgeSectionGeometry,
    LineNumberingPatch,
    LineNumberRestart,
} from '@nge/core';

/** Word's limits for the dialog's boxes. */
export const START_AT = { min: 1, max: 32_767 } as const;
export const COUNT_BY = { min: 1, max: 100 } as const;
/** "From text", points (Word: 22 in). */
export const MAX_FROM_TEXT_PT = 1584;

export const LINE_NUMBER_RESTARTS: readonly {
    readonly id: LineNumberRestart;
    /** In the menu / in the dialog. */
    readonly item: string;
    readonly option: string;
}[] = [
    { id: 'Continuous', item: 'Continuous', option: 'Continuous' },
    { id: 'EachPage', item: 'Restart Each Page', option: 'Restart each page' },
    { id: 'EachSection', item: 'Restart Each Section', option: 'Restart each section' },
];

export interface LineNumbersDraft {
    on: boolean;
    startAt: number;
    /** Points between the numbers and the text; `0` = automatic. */
    fromText: number;
    countBy: number;
    restart: LineNumberRestart;
}

/** What the dialog opens on: the section's numbering, else Word's defaults
 *  with "Add line numbering" off. */
export function lineNumbersDraft(
    g: Pick<BridgeSectionGeometry, 'line_numbering'> | undefined,
): LineNumbersDraft {
    const n = g?.line_numbering;
    return {
        on: n !== undefined,
        startAt: n?.start_at ?? 1,
        fromText: n?.distance_pt ?? 0,
        countBy: n?.count_by ?? 1,
        restart: n?.restart ?? 'EachPage',
    };
}

/** What `setLineNumbering` is to change: only what the user did, so that
 *  selected sections that differ keep the rest (one without numbers gets
 *  Word's defaults, which the dialog shows then); `undefined`: no numbers. */
export function lineNumbersPatch(
    d: LineNumbersDraft,
    opened: LineNumbersDraft,
): LineNumberingPatch | undefined {
    if (!d.on) return undefined;
    return {
        ...(d.startAt === opened.startAt ? {} : { start_at: d.startAt }),
        ...(d.fromText === opened.fromText ? {} : { distance_pt: d.fromText }),
        ...(d.countBy === opened.countBy ? {} : { count_by: d.countBy }),
        ...(d.restart === opened.restart ? {} : { restart: d.restart }),
    };
}

/** The whole number a box holds, or `undefined` when it is none of
 *  `min ..= max`. */
export function readCount(
    text: string,
    limits: { readonly min: number; readonly max: number },
): number | undefined {
    const n = text.trim() === '' ? Number.NaN : Number(text);
    return Number.isInteger(n) && n >= limits.min && n <= limits.max ? n : undefined;
}
