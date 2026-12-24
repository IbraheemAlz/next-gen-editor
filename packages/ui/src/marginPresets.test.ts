import { describe, expect, it } from 'vitest';
import { MARGIN_PRESETS, marginsFit, sameMargins, sectionMargins } from './marginPresets';

const letter = {
    width_pt: 612,
    height_pt: 792,
    margin_top_pt: 72,
    margin_right_pt: 72,
    margin_bottom_pt: 72,
    margin_left_pt: 72,
    text_width_pt: 468,
};

const preset = (label: string) => MARGIN_PRESETS.find((p) => p.label === label)!.margins;

describe('Word for the web\'s Margins menu', () => {
    it('offers the observed presets in the observed order (inches)', () => {
        const inches = MARGIN_PRESETS.map(({ label, margins: m }) => [
            label,
            m.top / 72,
            m.bottom / 72,
            m.left / 72,
            m.right / 72,
        ]);
        expect(inches).toEqual([
            ['Normal', 1, 1, 1, 1],
            ['Narrow', 0.5, 0.5, 0.5, 0.5],
            ['Moderate', 1, 1, 0.75, 0.75],
            ['Wide', 1, 1, 2, 2],
            ['Office 2003 Default', 1, 1, 1.25, 1.25],
        ]);
    });

    it('recognises the section\'s margins as they come back from a file', () => {
        const stored = { ...letter, margin_left_pt: 72.02, margin_top_pt: 71.98 };
        expect(sameMargins(sectionMargins(stored), preset('Normal'))).toBe(true);
        expect(sameMargins(sectionMargins(letter), preset('Narrow'))).toBe(false);
        expect(sameMargins({ ...preset('Normal'), bottom: 72.1 }, preset('Normal'))).toBe(false);
    });
});

describe('marginsFit', () => {
    it('wants 0.1 in of text on either axis', () => {
        const card = { ...letter, width_pt: 288, height_pt: 432 };
        expect(marginsFit(card, preset('Normal'))).toBe(true);
        expect(marginsFit(card, preset('Wide')), '4 in wide, 2 + 2 in of margins').toBe(false);
        expect(marginsFit(letter, { top: 392.4, right: 0, bottom: 392.4, left: 0 })).toBe(true);
        expect(marginsFit(letter, { top: 393, right: 0, bottom: 393, left: 0 })).toBe(false);
    });

    it('measures the page as it will lie', () => {
        const strip = { ...letter, width_pt: 288, height_pt: 792 };
        expect(marginsFit(strip, preset('Wide'))).toBe(false);
        expect(marginsFit(strip, preset('Wide'), { width: 792, height: 288 })).toBe(true);
    });

    it('keeps the binding gutter\'s share', () => {
        const bound = { ...letter, width_pt: 324, text_width_pt: 324 - 144 - 36 };
        expect(marginsFit({ ...bound, text_width_pt: 180 }, preset('Wide'))).toBe(true);
        expect(marginsFit(bound, preset('Wide'))).toBe(false);
    });
});
