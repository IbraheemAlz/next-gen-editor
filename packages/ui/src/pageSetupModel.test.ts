import { describe, expect, it } from 'vitest';
import type { BridgeSectionGeometry } from '@nge/core';
import { sideLabel } from './marginPresets';
import {
    applyChoices,
    applyHint,
    changedParts,
    pageSetupPatch,
    sectionSetup,
    sectionWords,
    shownPage,
    turnMargins,
    withOrientation,
    withPage,
    type ApplyPlace,
    type PageSetup,
} from './pageSetupModel';

const LETTER = { width: 612, height: 792 };
const found: PageSetup = {
    paper: LETTER,
    orientation: 'Portrait',
    direction: 'Ltr',
    margins: { top: 72, right: 72, bottom: 72, left: 72 },
    verticalAlignment: 'Top',
    mirrorMargins: false,
};
/** Different on every side (issue #974's own numbers). */
const uneven: PageSetup = { ...found, margins: { top: 10, right: 20, bottom: 30, left: 40 } };

const section = (over: Partial<BridgeSectionGeometry> = {}): BridgeSectionGeometry => ({
    width_pt: 612,
    height_pt: 792,
    margin_top_pt: 10,
    margin_right_pt: 20,
    margin_bottom_pt: 30,
    margin_left_pt: 40,
    orientation: 'Portrait',
    columns: 1,
    column_gutter_pt: 36,
    section_index: 0,
    section_count: 3,
    selected_sections: 3,
    direction: 'Ltr',
    title_pg: false,
    even_odd_headers: false,
    ...over,
});

describe('what Page Setup sends', () => {
    it('is nothing when nothing changed (#812)', () => {
        expect(changedParts(found, { ...found })).toBeUndefined();
        /* The file stores twentieths of a point. */
        const reread = { ...found.margins, left: 72.02 };
        expect(changedParts(found, { ...found, margins: reread })).toBeUndefined();
    });

    it('is every changed part and no other, in one patch (#874 / #998)', () => {
        const margins = { ...found.margins, left: 144 };
        expect(changedParts(found, { ...found, margins })).toEqual({ margins: { left: 144 } });
        const all: PageSetup = {
            paper: { width: 595.3, height: 841.9 },
            orientation: 'Landscape',
            direction: 'Rtl',
            margins,
            verticalAlignment: 'Center',
            mirrorMargins: true,
        };
        expect(changedParts(found, all)).toEqual({ ...all, margins: { left: 144 } });
        expect(changedParts(all, { ...all, mirrorMargins: false })).toEqual({
            mirrorMargins: false,
        });
    });
});

describe('a page that turns takes its margins along (#974)', () => {
    it('like Word, and back again', () => {
        const turned = turnMargins(uneven.margins, 'Landscape');
        expect(turned).toEqual({ top: 40, right: 10, bottom: 20, left: 30 });
        expect(turnMargins(turned, 'Portrait')).toEqual(uneven.margins);
    });

    it('so the turn alone is all there is to send', () => {
        const draft = withOrientation(uneven, uneven, 'Landscape');
        expect(draft.margins).toEqual({ top: 40, right: 10, bottom: 20, left: 30 });
        expect(shownPage(draft)).toEqual({ width: 792, height: 612 });
        expect(changedParts(uneven, draft)).toEqual({ orientation: 'Landscape' });
        expect(withOrientation(uneven, draft, 'Portrait')).toEqual(uneven);
    });

    it('and a margin entered afterwards is that margin of the turned page', () => {
        const turned = withOrientation(uneven, uneven, 'Landscape');
        const draft = { ...turned, margins: { ...turned.margins, top: 50 } };
        expect(changedParts(uneven, draft)).toEqual({
            orientation: 'Landscape',
            margins: { top: 50 },
        });
        /* Entered before the turn it goes with the paper, too. */
        const typed = { ...uneven, margins: { ...uneven.margins, left: 50 } };
        expect(changedParts(uneven, withOrientation(uneven, typed, 'Landscape'))).toEqual({
            orientation: 'Landscape',
            margins: { top: 50 },
        });
    });

    it('unless it is square', () => {
        const square = { ...uneven, paper: { width: 600, height: 600 } };
        expect(withOrientation(square, square, 'Landscape').margins).toEqual(uneven.margins);
    });
});

describe('the paper (#998)', () => {
    it('keeps the way the page lies and its margins', () => {
        const wide = withOrientation(uneven, uneven, 'Landscape');
        const draft = { ...wide, paper: { width: 595.3, height: 841.9 } };
        expect(shownPage(draft)).toEqual({ width: 841.9, height: 595.3 });
        expect(changedParts(wide, draft)).toEqual({ paper: { width: 595.3, height: 841.9 } });
    });

    it('wider than high is landscape', () => {
        const draft = withPage(uneven, uneven, { width: 1000, height: 792 });
        expect(draft.paper).toEqual({ width: 792, height: 1000 });
        expect(changedParts(uneven, draft)).toEqual({
            paper: { width: 792, height: 1000 },
            orientation: 'Landscape',
        });
        /* On the way to a page of 1000 x 1200 nothing is lost. */
        const tall = withPage(uneven, draft, { width: 1000, height: 1200 });
        expect(changedParts(uneven, tall)).toEqual({ paper: { width: 1000, height: 1200 } });
    });
});

describe('several sections (#998)', () => {
    it('leave empty what they do not agree on, and that is not sent', () => {
        const some = sectionSetup(section({ mixed: ['PaperSize', 'MarginTop', 'MarginLeft'] }));
        expect(some).toEqual({
            paper: undefined,
            orientation: 'Portrait',
            direction: 'Ltr',
            margins: { top: undefined, right: 20, bottom: 30, left: undefined },
            verticalAlignment: 'Top',
            mirrorMargins: false,
        });
        expect(shownPage(some)).toBeUndefined();
        expect(changedParts(some, some)).toBeUndefined();
        /* A value the last of them has is still a change for the others. */
        const top = { ...some, margins: { ...some.margins, top: 10 } };
        expect(changedParts(some, top)).toEqual({ margins: { top: 10 } });
        expect(changedParts(some, { ...some, paper: LETTER })).toEqual({ paper: LETTER });
    });

    it('that lie differently have no common margins once some of them turn', () => {
        const some = sectionSetup(section({ mixed: ['Orientation'] }));
        expect(some.margins).toEqual(uneven.margins);
        const draft = withOrientation(some, some, 'Landscape');
        expect(Object.values(draft.margins)).toEqual(Array(4).fill(undefined));
        expect(changedParts(some, draft)).toEqual({ orientation: 'Landscape' });
        /* What the user entered stays, and four equal margins stay equal. */
        const typed = { ...some, margins: { ...some.margins, top: 50 } };
        expect(changedParts(some, withOrientation(some, typed, 'Landscape'))).toEqual({
            orientation: 'Landscape',
            margins: { top: 50 },
        });
        const even = { ...found, orientation: undefined };
        expect(withOrientation(even, even, 'Portrait').margins).toEqual(found.margins);
    });

    it('are named by the control', () => {
        expect(sectionWords(section())).toBe('the 3 selected sections');
        expect(sectionWords(section({ selected_sections: 1 }))).toBe('the section');
        expect(sectionWords(undefined)).toBe('the section');
    });
});

describe('Apply to: Whole document (#998)', () => {
    it('sends what was changed', () => {
        const draft = { ...found, margins: { ...found.margins, top: 36 } };
        expect(pageSetupPatch(found, draft, 'WholeDocument')).toEqual({
            margins: { top: 36 },
            applyTo: 'WholeDocument',
        });
        expect(pageSetupPatch(found, draft, 'Selection')).toEqual({ margins: { top: 36 } });
        expect(pageSetupPatch(found, found, 'Selection')).toBeUndefined();
    });

    it('or, with nothing changed, the setup the dialog shows', () => {
        expect(pageSetupPatch(found, found, 'WholeDocument')).toEqual({
            paper: LETTER,
            orientation: 'Portrait',
            direction: 'Ltr',
            margins: found.margins,
            verticalAlignment: 'Top',
            applyTo: 'WholeDocument',
        });
        const some = sectionSetup(
            section({ mixed: ['PaperSize', 'MarginTop', 'VerticalAlignment'] }),
        );
        expect(pageSetupPatch(some, some, 'WholeDocument')).toEqual({
            orientation: 'Portrait',
            direction: 'Ltr',
            margins: { right: 20, bottom: 30, left: 40 },
            applyTo: 'WholeDocument',
        });
    });
});

describe('Apply to: a part of the text (#1076)', () => {
    const place = { sections: 1, touched: 1, selected: false, inTable: false };
    const labels = (at: Partial<ApplyPlace>) => {
        const choices = applyChoices({ ...place, ...at });
        return choices.map((c) => `${c.label}: ${c.scope}${c.disabled ? ', off' : ''}`);
    };

    it('is offered from the caret on, or for what is selected', () => {
        const [whole, here, text] = [
            'Whole document: Selection',
            'This point forward: ThisPointForward',
            'Selected text: SelectedText',
        ];
        expect(labels({})).toEqual([whole, here]);
        expect(labels({ selected: true })).toEqual([whole, text]);
        expect(labels({ sections: 3 })).toEqual([
            'This section: Selection',
            here,
            'Whole document: WholeDocument',
        ]);
        expect(labels({ sections: 3, touched: 2, selected: true })).toEqual([
            'Selected sections: Selection',
            text,
            'Whole document: WholeDocument',
        ]);
        expect(labels({ inTable: true })).toEqual([
            whole,
            'This point forward (not inside a table): ThisPointForward, off',
        ]);
        expect(labels({ inTable: true, selected: true })).toEqual([whole, text]);
    });

    it('sends what was changed, else what the dialog shows', () => {
        const draft = { ...found, margins: { ...found.margins, top: 36 } };
        expect(pageSetupPatch(found, draft, 'ThisPointForward')).toEqual({
            margins: { top: 36 },
            applyTo: 'ThisPointForward',
        });
        expect(pageSetupPatch(found, found, 'SelectedText')?.margins).toEqual(found.margins);
    });

    it('is said in words', () => {
        expect(applyHint('Selection', 3, true)).toBeUndefined();
        expect(applyHint('WholeDocument', 3, false)).toBe(
            'All 3 sections get the page setup shown here.',
        );
        expect(applyHint('ThisPointForward', 1, true)).toBe(
            'Everything from the cursor on gets what you changed here. It starts on a new page.',
        );
        expect(applyHint('SelectedText', 1, true)).toBe(
            'The selected text gets what you changed here. It is put on pages of its own.',
        );
    });
});

describe('vertical alignment (#1080)', () => {
    it('is read back, and sent when it changed', () => {
        const bottom = sectionSetup(section({ vertical_alignment: 'Bottom' }));
        expect(bottom.verticalAlignment).toBe('Bottom');
        expect(changedParts(bottom, { ...bottom, verticalAlignment: 'Top' })).toEqual({
            verticalAlignment: 'Top',
        });
        expect(changedParts(bottom, { ...bottom })).toBeUndefined();
    });

    it('is nothing until the user says it where the sections differ', () => {
        const some = sectionSetup(
            section({ vertical_alignment: 'Center', mixed: ['VerticalAlignment'] }),
        );
        expect(some.verticalAlignment).toBeUndefined();
        expect(changedParts(some, some)).toBeUndefined();
        /* The value the last of them has is a change for the others. */
        expect(changedParts(some, { ...some, verticalAlignment: 'Center' })).toEqual({
            verticalAlignment: 'Center',
        });
    });
});

it('mirrored margins are named by the binding (#610)', () => {
    expect([sideLabel('left', false), sideLabel('right', false)]).toEqual(['Left', 'Right']);
    expect([sideLabel('left', true), sideLabel('right', true)]).toEqual(['Inside', 'Outside']);
});
