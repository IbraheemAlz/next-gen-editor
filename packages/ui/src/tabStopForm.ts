/**
 * tabStopForm — the tab stops of a style as "Edit style" shows them (issue
 * #1375): rows one adds, changes and takes away. Pure, unit-tested;
 * `TabStopFields.tsx` draws it.
 */
import type { BridgeTabStop } from '@nge/core';
import { t } from './language';
import { PT_PER_INCH, sameLength } from './measure';

/** Word's limits: how many a paragraph has, and how far from the start of its
 *  lines they stand. */
export const MAX_TAB_STOPS = 64;
export const MAX_TAB_PT = 22 * PT_PER_INCH;
/** From one of Word's automatic stops to the next. */
const STEP_PT = PT_PER_INCH / 2;

type Stops = readonly BridgeTabStop[];

/** `stops` and a new one, half an inch behind the last. */
export function withNewStop(stops: Stops): BridgeTabStop[] {
    const last = Math.max(0, ...stops.map((stop) => stop.position_pt));
    const position_pt = Math.min(last + STEP_PT, MAX_TAB_PT);
    return [...stops, { position_pt, kind: 'Left', leader: 'None' }];
}

const inOrder = (stops: Stops): BridgeTabStop[] =>
    [...stops].sort((a, b) => a.position_pt - b.position_pt);

const same = (a: BridgeTabStop, b: BridgeTabStop | undefined): boolean =>
    b !== undefined &&
    sameLength(a.position_pt, b.position_pt) &&
    a.kind === b.kind &&
    (a.leader ?? 'None') === (b.leader ?? 'None');

/** What OK says of them: all the stops there are to be, nothing when they are
 *  what they were, or the row that cannot stay as it is. */
export function stopsChange(
    opened: Stops,
    now: Stops,
): { stops: BridgeTabStop[] | undefined } | { error: string; row: number } {
    const twice = now.findIndex((stop, row) =>
        now.slice(0, row).some((one) => sameLength(one.position_pt, stop.position_pt)),
    );
    if (twice >= 0) {
        return { error: t('Two tab stops are at the same position.'), row: twice };
    }
    const [was, is] = [inOrder(opened), inOrder(now)];
    const untouched = is.length === was.length && is.every((stop, i) => same(stop, was[i]));
    return { stops: untouched ? undefined : is };
}
