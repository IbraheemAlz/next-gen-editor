import { describe, expect, it } from 'vitest';
import { sideLabel } from './marginPresets';
import { changedParts, type PageSetup } from './pageSetupModel';

const found: PageSetup = {
    orientation: 'Portrait',
    direction: 'Ltr',
    margins: { top: 72, right: 72, bottom: 72, left: 72 },
    mirrorMargins: false,
};

describe('what Page Setup sends', () => {
    it('is nothing when nothing changed (#812)', () => {
        expect(changedParts(found, { ...found })).toBeUndefined();
        /* The file stores twentieths of a point. */
        const reread = { ...found.margins, left: 72.02 };
        expect(changedParts(found, { ...found, margins: reread })).toBeUndefined();
    });

    it('is every changed part, in one patch (#874)', () => {
        const margins = { ...found.margins, left: 144 };
        expect(changedParts(found, { ...found, orientation: 'Landscape', margins })).toEqual({
            orientation: 'Landscape',
            margins,
        });
        const all: PageSetup = {
            orientation: 'Landscape',
            direction: 'Rtl',
            margins,
            mirrorMargins: true,
        };
        expect(changedParts(found, all)).toEqual(all);
        expect(changedParts(all, { ...all, mirrorMargins: false })).toEqual({
            mirrorMargins: false,
        });
    });
});

it('mirrored margins are named by the binding (#610)', () => {
    expect([sideLabel('left', false), sideLabel('right', false)]).toEqual(['Left', 'Right']);
    expect([sideLabel('left', true), sideLabel('right', true)]).toEqual(['Inside', 'Outside']);
});
