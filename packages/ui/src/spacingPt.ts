/**
 * Issue #815 — the text of a "space before / after" box (points), shared by
 * the ribbon and `StyleEditDialog`. Word holds 0 to 1584 pt (22 in) and steps
 * its boxes by 6 pt.
 */
import { measureText, typedPoints } from './measure';

export const MAX_SPACING_PT = 1584;
export const SPACING_STEP_PT = 6;

/** What the user typed as points inside Word's limits, `undefined` for a
 *  blank or unreadable box. */
export function parseSpacingPt(raw: string): number | undefined {
    return typedPoints(raw, 'pt', 0, MAX_SPACING_PT);
}

/** A read-back value as the box shows it: blank for a mixed selection. */
export function formatSpacingPt(pt: number | undefined): string {
    return pt === undefined ? '' : measureText(pt, 'pt');
}
