/**
 * dropCapModel — Word's Drop Cap (issue #865): the menu's choices and the
 * draft behind its options dialog. Pure and DOM-free.
 */
import type { BridgeDropCap, DropCapKind } from '@nge/core';

export const DROP_CAP_KINDS: readonly { readonly id: DropCapKind; readonly label: string }[] = [
    { id: 'None', label: 'None' },
    { id: 'Dropped', label: 'Dropped' },
    { id: 'InMargin', label: 'In margin' },
];

/** Word's limits for the dialog's boxes. */
export const LINES_TO_DROP = { min: 1, max: 10 } as const;
/** "Distance from text", points (Word: 22 in). */
export const MAX_DISTANCE_PT = 1584;

export interface DropCapDraft {
    kind: DropCapKind;
    /** The letter's font id; `''` = the font of the text. */
    font: string;
    lines: number;
    distancePt: number;
}

export function dropCapDraft(now: BridgeDropCap | undefined): DropCapDraft {
    return {
        kind: now?.kind ?? 'None',
        font: now?.font_family ?? '',
        lines: now?.lines ?? 3,
        distancePt: now?.distance_pt ?? 0,
    };
}

/** The draft as `setDropCap` takes it. */
export function dropCapOf(d: DropCapDraft): BridgeDropCap {
    return {
        kind: d.kind,
        lines: d.lines,
        distance_pt: d.distancePt,
        ...(d.font === '' ? {} : { font_family: d.font }),
    };
}
