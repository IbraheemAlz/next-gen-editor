import { describe, expect, it } from 'vitest';
import { sideLabel } from './marginPresets';
import { changedParts, orientationOf, turned, type PageSetup } from './pageSetupModel';

const letter = { width: 612, height: 792 };
const found: PageSetup = {
    page: letter,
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
        const landscape = turned(letter, 'Landscape');
        expect(changedParts(found, { ...found, page: landscape, margins })).toEqual({
            orientation: 'Landscape',
            margins,
        });
        const all: PageSetup = {
            page: { width: 842, height: 595 },
            direction: 'Rtl',
            margins,
            mirrorMargins: true,
        };
        expect(changedParts(found, all)).toEqual({
            orientation: 'Landscape',
            paper: { width: 842, height: 595 },
            direction: 'Rtl',
            margins,
            mirrorMargins: true,
        });
        expect(changedParts(all, { ...all, mirrorMargins: false })).toEqual({
            mirrorMargins: false,
        });
    });

    it('a page lies the way its sides say (#863)', () => {
        expect(orientationOf(letter)).toBe('Portrait');
        expect(orientationOf(turned(letter, 'Landscape'))).toBe('Landscape');
        expect(turned(letter, 'Portrait')).toEqual(letter);
        expect(turned(turned(letter, 'Landscape'), 'Portrait')).toEqual(letter);
        /* Another sheet, lying the same way: the paper alone. */
        const a4 = { width: 595.3, height: 841.9 };
        expect(changedParts(found, { ...found, page: a4 })).toEqual({ paper: a4 });
    });
});

it('mirrored margins are named by the binding (#610)', () => {
    expect([sideLabel('left', false), sideLabel('right', false)]).toEqual(['Left', 'Right']);
    expect([sideLabel('left', true), sideLabel('right', true)]).toEqual(['Inside', 'Outside']);
});
