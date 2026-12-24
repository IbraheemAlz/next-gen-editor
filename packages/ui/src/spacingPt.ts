/**
 * Issue #815 — the text of a "space before / after" box (points), shared by
 * `ParagraphControls` and `StyleEditDialog`. Word holds 0 to 1584 pt (22 in)
 * and steps its boxes by 6 pt.
 */
export const MAX_SPACING_PT = 1584;
export const SPACING_STEP_PT = 6;

/** What the user typed as points inside Word's limits, `undefined` for a
 *  blank or unreadable box. The engine stores twips (1/20 pt). */
export function parseSpacingPt(raw: string): number | undefined {
    const v = parseFloat(raw.trim().replace(',', '.'));
    if (!Number.isFinite(v)) return undefined;
    return Math.round(Math.min(MAX_SPACING_PT, Math.max(0, v)) * 20) / 20;
}

/** A read-back value as the box shows it: blank for a mixed selection. */
export function formatSpacingPt(pt: number | undefined): string {
    return pt === undefined ? '' : String(Math.round(pt * 100) / 100);
}
