/**
 * pageSetupModel — what the Page Setup dialog edits, and which of it an
 * Apply sends. DOM-free.
 */
import type { Direction, PageOrientation, PageSetupPatch } from '@nge/core';
import { sameMargins, type Margins } from './marginPresets';
import { samePaper, type Sides } from './paperSizes';

export interface PageSetup {
    /** The page as it lies: wider than high is Landscape. */
    page: Sides;
    direction: Direction;
    margins: Margins;
    /** Word's "Multiple pages: Mirror margins", of the whole document. */
    mirrorMargins: boolean;
}

export const orientationOf = (page: Sides): PageOrientation =>
    page.width > page.height ? 'Landscape' : 'Portrait';

/** `page` turned so that it lies as `orientation` says. */
export function turned(page: Sides, orientation: PageOrientation): Sides {
    return orientationOf(page) === orientation
        ? page
        : { width: page.height, height: page.width };
}

/** The parts of `to` that differ from `from`: one command, so one undo step
 *  (issue #874). `undefined` when nothing does, and then there is nothing to
 *  send (issue #812). */
export function changedParts(from: PageSetup, to: PageSetup): PageSetupPatch | undefined {
    const patch: PageSetupPatch = {};
    const orientation = orientationOf(to.page);
    if (orientation !== orientationOf(from.page)) patch.orientation = orientation;
    if (!samePaper(to.page, from.page)) patch.paper = to.page;
    if (to.direction !== from.direction) patch.direction = to.direction;
    if (!sameMargins(to.margins, from.margins)) patch.margins = to.margins;
    if (to.mirrorMargins !== from.mirrorMargins) patch.mirrorMargins = to.mirrorMargins;
    return Object.keys(patch).length > 0 ? patch : undefined;
}
