/**
 * pageSetupModel — what the Page Setup dialog edits, and which of it an
 * Apply sends. DOM-free.
 */
import type { Direction, PageOrientation, PageSetupPatch } from '@nge/core';
import { sameMargins, type Margins } from './marginPresets';

export interface PageSetup {
    orientation: PageOrientation;
    direction: Direction;
    margins: Margins;
    /** Word's "Multiple pages: Mirror margins", of the whole document. */
    mirrorMargins: boolean;
}

/** The parts of `to` that differ from `from`: one command, so one undo step
 *  (issue #874). `undefined` when nothing does, and then there is nothing to
 *  send (issue #812). */
export function changedParts(from: PageSetup, to: PageSetup): PageSetupPatch | undefined {
    const patch: PageSetupPatch = {};
    if (to.orientation !== from.orientation) patch.orientation = to.orientation;
    if (to.direction !== from.direction) patch.direction = to.direction;
    if (!sameMargins(to.margins, from.margins)) patch.margins = to.margins;
    if (to.mirrorMargins !== from.mirrorMargins) patch.mirrorMargins = to.mirrorMargins;
    return Object.keys(patch).length > 0 ? patch : undefined;
}
