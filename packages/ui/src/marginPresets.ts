/**
 * marginPresets — Word for the web's Layout > Margins menu (observed on
 * 2026-12-24) and what a set of margins leaves of a page. Points, DOM-free.
 */
import type { BridgeSectionGeometry } from '@nge/core';
import type { Sides } from './paperSizes';

export interface Margins {
    top: number;
    right: number;
    bottom: number;
    left: number;
}

export const MARGIN_PRESETS: readonly { id: string; label: string; margins: Margins }[] = [
    { id: 'normal', label: 'Normal', margins: { top: 72, right: 72, bottom: 72, left: 72 } },
    { id: 'narrow', label: 'Narrow', margins: { top: 36, right: 36, bottom: 36, left: 36 } },
    { id: 'moderate', label: 'Moderate', margins: { top: 72, right: 54, bottom: 72, left: 54 } },
    { id: 'wide', label: 'Wide', margins: { top: 72, right: 144, bottom: 72, left: 144 } },
    {
        id: 'office-2003',
        label: 'Office 2003 Default',
        margins: { top: 72, right: 90, bottom: 72, left: 90 },
    },
];

/** What a side margin is called: in a document with mirrored margins
 *  (`<w:mirrorMargins/>`, issue #610) the left margin of an odd page is the
 *  right one of an even page, so Word names the two by the binding. */
export function sideLabel(side: 'left' | 'right', mirrored: boolean): string {
    if (side === 'left') return mirrored ? 'Inside' : 'Left';
    return mirrored ? 'Outside' : 'Right';
}

type SectionPage = Pick<
    BridgeSectionGeometry,
    | 'width_pt'
    | 'height_pt'
    | 'margin_top_pt'
    | 'margin_right_pt'
    | 'margin_bottom_pt'
    | 'margin_left_pt'
    | 'text_width_pt'
>;

/** The section's page as it lies. */
export const sectionPage = (g: SectionPage): Sides => ({
    width: g.width_pt,
    height: g.height_pt,
});

export function sectionMargins(g: SectionPage): Margins {
    return {
        top: g.margin_top_pt,
        right: g.margin_right_pt,
        bottom: g.margin_bottom_pt,
        left: g.margin_left_pt,
    };
}

/** The file stores twentieths of a point: closer than that is the same. */
export function sameMargins(a: Margins, b: Margins): boolean {
    const near = (x: number, y: number) => Math.abs(x - y) < 0.05;
    return (
        near(a.top, b.top) &&
        near(a.right, b.right) &&
        near(a.bottom, b.bottom) &&
        near(a.left, b.left)
    );
}

/** The least text area margins may leave on either axis, 0.1 in
 *  (`engine::MIN_TEXT_AREA_PT`, which refuses less). */
const MIN_TEXT_AREA_PT = 7.2;

/** Do `margins` leave room for text on the section's page, or on the `page`
 *  it is about to get? A binding gutter keeps its share of the width. The
 *  engine has the last word; this answers before anything is sent. */
export function marginsFit(g: SectionPage, margins: Margins, page = sectionPage(g)): boolean {
    const between = g.width_pt - g.margin_left_pt - g.margin_right_pt;
    const gutter = Math.max(0, between - (g.text_width_pt ?? between));
    const slack = 0.01;
    return (
        page.width - margins.left - margins.right - gutter >= MIN_TEXT_AREA_PT - slack &&
        page.height - margins.top - margins.bottom >= MIN_TEXT_AREA_PT - slack
    );
}
