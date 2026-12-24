/**
 * pageSetupModel — what the Page Setup dialog edits, and which of it an
 * Apply sends (issues #874 / #974 / #998 / #1080). Points, DOM-free.
 *
 * The dialog is for every section the selection touches. A part they do not
 * agree on is `undefined`: its field is empty until the user says what it is
 * to be, and stays out of the command until then.
 */
import type {
    BridgeSectionGeometry,
    Direction,
    PageOrientation,
    PageSetupPatch,
    PageSetupScope,
    PageVerticalAlignment,
    SectionPart,
} from '@nge/core';
import { t, tn } from './language';
import { sectionMargins, type Margins } from './marginPresets';
import { sameLength } from './measure';
import { laid, samePaper, upright, type Paper } from './pageSizes';

export type Side = keyof Margins;
const SIDES = ['top', 'right', 'bottom', 'left'] as const satisfies readonly Side[];

/** Margins of which some may not be known. */
export type SomeMargins = Record<Side, number | undefined>;

export interface PageSetup {
    /** The sheet, upright. */
    paper: Paper | undefined;
    orientation: PageOrientation | undefined;
    direction: Direction | undefined;
    /** Of the page as it lies. */
    margins: SomeMargins;
    /** Where the text of a page stands between its margins. */
    verticalAlignment: PageVerticalAlignment | undefined;
    /** Word's "Multiple pages: Mirror margins", of the whole document. */
    mirrorMargins: boolean;
}

/** Do the selected sections differ in one of `parts`? */
export function differ(
    g: Pick<BridgeSectionGeometry, 'mixed'> | undefined,
    ...parts: SectionPart[]
): boolean {
    return parts.some((part) => g?.mixed?.includes(part) ?? false);
}

/** What a control for them is about, for its tooltip. */
export function sectionWords(
    g: Pick<BridgeSectionGeometry, 'selected_sections'> | undefined,
): string {
    return tn(g?.selected_sections ?? 1, 'the section', 'the {n} selected sections');
}

/** The selected sections as the dialog finds them. */
export function sectionSetup(g: BridgeSectionGeometry): PageSetup {
    const known = <T>(part: SectionPart, value: T): T | undefined =>
        differ(g, part) ? undefined : value;
    const margins = sectionMargins(g);
    return {
        paper: known('PaperSize', upright({ width: g.width_pt, height: g.height_pt })),
        orientation: known('Orientation', g.orientation),
        direction: known('Direction', g.direction),
        margins: {
            top: known('MarginTop', margins.top),
            right: known('MarginRight', margins.right),
            bottom: known('MarginBottom', margins.bottom),
            left: known('MarginLeft', margins.left),
        },
        verticalAlignment: known('VerticalAlignment', g.vertical_alignment ?? 'Top'),
        mirrorMargins: g.mirror_margins ?? false,
    };
}

/** The page the fields show; `undefined` while the sections differ in it. */
export function shownPage({ paper, orientation }: PageSetup): Paper | undefined {
    return paper && orientation && laid(paper, orientation);
}

/** Is every margin known? */
export function allMargins(margins: SomeMargins): margins is Margins {
    return SIDES.every((side) => margins[side] !== undefined);
}

/** A page turned to `to` takes its margins along, as in Word: to landscape
 *  the left one comes out on top and the top one on the right, and the way
 *  back is the inverse (issue #974; `engine::PageSetupChange::landscape`). */
export function turnMargins(m: SomeMargins, to: PageOrientation): SomeMargins {
    return to === 'Landscape'
        ? { top: m.left, right: m.top, bottom: m.right, left: m.bottom }
        : { top: m.right, right: m.bottom, bottom: m.left, left: m.top };
}

const known = (a: number | undefined, b: number | undefined): boolean =>
    a !== undefined && b !== undefined && sameLength(a, b);
/** A square page lies neither way: turning it changes nothing. */
const isSquare = (paper: Paper | undefined): boolean =>
    paper !== undefined && sameLength(paper.width, paper.height);

/** The margins the sections have once their pages lie as `draft` says and
 *  before any margin of its own. */
function marginsBefore(found: PageSetup, draft: PageSetup): SomeMargins {
    const { orientation } = draft;
    if (!orientation || orientation === found.orientation || isSquare(draft.paper)) {
        return found.margins;
    }
    if (found.orientation) return turnMargins(found.margins, orientation);
    /* Some of the pages turn and some do not: only four equal margins are
       still the same on all of them. */
    const { top, right, bottom, left } = found.margins;
    return known(top, right) && known(top, bottom) && known(top, left)
        ? found.margins
        : { top: undefined, right: undefined, bottom: undefined, left: undefined };
}

/** The user turns the page: the margin fields turn with it. */
export function withOrientation(
    found: PageSetup,
    draft: PageSetup,
    orientation: PageOrientation,
): PageSetup {
    if (orientation === draft.orientation) return draft;
    const next: PageSetup = { ...draft, orientation };
    if (isSquare(draft.paper)) return next;
    if (draft.orientation) {
        return { ...next, margins: turnMargins(draft.margins, orientation) };
    }
    /* Pages that lay differently: what the user entered stays where it is. */
    const was = marginsBefore(found, draft);
    const now = marginsBefore(found, next);
    const side = (s: Side) => (known(draft.margins[s], was[s]) ? now[s] : (draft.margins[s] ?? now[s]));
    return {
        ...next,
        margins: { top: side('top'), right: side('right'), bottom: side('bottom'), left: side('left') },
    };
}

/** The user enters the page's own measures: one that is wider than it is
 *  high lies in landscape. */
export function withPage(found: PageSetup, draft: PageSetup, page: Paper): PageSetup {
    const next: PageSetup = { ...draft, paper: upright(page) };
    if (page.width === page.height) return { ...next, orientation: draft.orientation ?? 'Portrait' };
    return withOrientation(found, next, page.width > page.height ? 'Landscape' : 'Portrait');
}

const hasParts = (patch: object): boolean => Object.keys(patch).length > 0;

/** The parts of `draft` the user changed: one command, so one undo step
 *  (issue #874). `undefined` when there is none, and then there is nothing
 *  to send (issue #812). */
export function changedParts(found: PageSetup, draft: PageSetup): PageSetupPatch | undefined {
    const patch: PageSetupPatch = {};
    const { paper, orientation, direction, verticalAlignment } = draft;
    if (paper && !(found.paper && samePaper(paper, found.paper))) patch.paper = paper;
    if (orientation && orientation !== found.orientation) patch.orientation = orientation;
    if (direction && direction !== found.direction) patch.direction = direction;
    if (verticalAlignment && verticalAlignment !== found.verticalAlignment) {
        patch.verticalAlignment = verticalAlignment;
    }
    const before = marginsBefore(found, draft);
    const margins: Partial<Margins> = {};
    for (const side of SIDES) {
        const pt = draft.margins[side];
        if (pt !== undefined && !known(pt, before[side])) margins[side] = pt;
    }
    if (hasParts(margins)) patch.margins = margins;
    if (draft.mirrorMargins !== found.mirrorMargins) patch.mirrorMargins = draft.mirrorMargins;
    return hasParts(patch) ? patch : undefined;
}

/** Everything the dialog shows of a section. */
function shownParts(setup: PageSetup): PageSetupPatch {
    const { paper, orientation, direction, margins, verticalAlignment } = setup;
    const shown: Partial<Margins> = {};
    for (const side of SIDES) {
        const pt = margins[side];
        if (pt !== undefined) shown[side] = pt;
    }
    return {
        ...(paper && { paper }),
        ...(orientation && { orientation }),
        ...(direction && { direction }),
        ...(hasParts(shown) && { margins: shown }),
        ...(verticalAlignment && { verticalAlignment }),
    };
}

/** What Apply sends. The whole document, or the part of it that is chosen,
 *  gets what the user changed, and each section keeps the rest of its own;
 *  with nothing changed the choice can only mean what the dialog shows. */
export function pageSetupPatch(
    found: PageSetup,
    draft: PageSetup,
    applyTo: PageSetupScope,
): PageSetupPatch | undefined {
    const changed = changedParts(found, draft);
    return applyTo === 'Selection' ? changed : { ...(changed ?? shownParts(draft)), applyTo };
}

/** Where the dialog was opened. */
export interface ApplyPlace {
    /** The sections of the document, and those the selection touches. */
    sections: number;
    touched: number;
    /** Something is selected. */
    selected: boolean;
    inTable: boolean;
}

export interface ApplyChoice {
    scope: PageSetupScope;
    label: string;
    disabled?: boolean;
}

/** Word's "Apply to" (issues #998 / #1076): the sections there are, a part of
 *  the text, all of it. With one section the first is the last. */
export function applyChoices(place: ApplyPlace): ApplyChoice[] {
    const { sections, touched, selected, inTable } = place;
    const all = t('Whole document');
    const some = t(touched > 1 ? 'Selected sections' : 'This section');
    return [
        { scope: 'Selection', label: sections > 1 ? some : all },
        selected
            ? { scope: 'SelectedText', label: t('Selected text') }
            : {
                  scope: 'ThisPointForward',
                  label: t(
                      inTable
                          ? 'This point forward (not inside a table)'
                          : 'This point forward',
                  ),
                  disabled: inTable,
              },
        ...(sections > 1 ? [{ scope: 'WholeDocument', label: all } as const] : []),
    ];
}

/** What the choice does, in words. */
export function applyHint(
    scope: PageSetupScope,
    sections: number,
    changed: boolean,
): string | undefined {
    switch (scope) {
        case 'Selection':
            return undefined;
        case 'WholeDocument':
            return t(
                changed
                    ? 'All {n} sections get what you changed here and keep the rest.'
                    : 'All {n} sections get the page setup shown here.',
                { n: sections },
            );
        case 'ThisPointForward':
            return t(
                changed
                    ? 'Everything from the cursor on gets what you changed here. It starts on a new page.'
                    : 'Everything from the cursor on gets the page setup shown here. It starts on a new page.',
            );
        case 'SelectedText':
            return t(
                changed
                    ? 'The selected text gets what you changed here. It is put on pages of its own.'
                    : 'The selected text gets the page setup shown here. It is put on pages of its own.',
            );
    }
}
