/* Issue #865 - what the Page Borders menu shows checked for a section, and
 * the choices it offers. */
import { describe, expect, it } from 'vitest';
import type { BridgeBorderStroke } from '@nge/core';
import {
    AUTOMATIC,
    BORDER_WEIGHTS,
    borderColor,
    BOX,
    isBox,
    NO_SIDES,
    pageBorderView,
    pageChoices,
} from './pageBordersModel';

const line = (over: Partial<BridgeBorderStroke> = {}): BridgeBorderStroke => ({
    style: 'Single',
    size_eighth_pt: 8,
    color: undefined,
    ...over,
});

describe('the Page Borders menu (#865)', () => {
    it('offers Word’s weights as eighths of a point', () => {
        expect(BORDER_WEIGHTS.map((w) => w.label)).toEqual([
            '0.25 pt',
            '0.5 pt',
            '0.75 pt',
            '1 pt',
            '1.5 pt',
            '2.25 pt',
            '3 pt',
            '4.5 pt',
            '6 pt',
        ]);
        expect(BORDER_WEIGHTS.map((w) => w.id)).toEqual([2, 4, 6, 8, 12, 18, 24, 36, 48]);
    });

    it('shows a page without a border what a new one gets', () => {
        const view = pageBorderView({ page_border_pages: 'WholeDocument' });
        expect(view).toEqual({
            sides: NO_SIDES,
            any: false,
            weight: 8,
            style: 'Single',
            color: AUTOMATIC,
            shadow: false,
            pages: 'WholeDocument',
        });
    });

    it('shows no border of selected sections that differ, and can remove them (#998)', () => {
        const view = pageBorderView({
            page_borders: { top: line(), left: line(), bottom: line(), right: line() },
            page_border_pages: 'ThisSection',
            mixed: ['PageBorders'],
        });
        expect(view).toEqual({
            sides: NO_SIDES,
            any: true,
            weight: undefined,
            style: undefined,
            color: undefined,
            shadow: false,
            pages: 'ThisSection',
        });
    });

    it('shows what the lines share, and nothing where they differ', () => {
        const red = { r: 255, g: 0, b: 0, a: 255 };
        const view = pageBorderView({
            page_borders: {
                top: line({ size_eighth_pt: 24, color: red }),
                left: undefined,
                bottom: line({ size_eighth_pt: 12, color: red }),
                right: undefined,
            },
            page_border_pages: 'FirstPage',
        });
        expect(view.sides).toEqual({ top: true, left: false, bottom: true, right: false });
        expect(view.any).toBe(true);
        expect(isBox(view.sides)).toBe(false);
        expect(isBox(BOX)).toBe(true);
        expect(view.weight).toBeUndefined();
        expect(view.style).toBe('Single');
        expect(view.color).toBe('#ff0000');
        expect(view.pages).toBe('FirstPage');
    });

    it('has a shadow when every line has one (#1170)', () => {
        const shadow = (...sides: BridgeBorderStroke[]): boolean => {
            const [top, left, bottom, right] = sides;
            const page_borders = { top, left, bottom, right };
            return pageBorderView({ page_borders, page_border_pages: 'WholeDocument' }).shadow;
        };
        expect(shadow(line({ shadow: true }), line({ shadow: true }))).toBe(true);
        expect(shadow(line({ shadow: true }), line({ shadow: false }))).toBe(false);
        expect(shadow(line()), 'a 3-D line').toBe(false);
        expect(shadow()).toBe(false);
    });

    it('sends a swatch as its RGB and "Automatic" by name', () => {
        expect(borderColor('#0070c0')).toEqual({ Rgb: { r: 0, g: 0x70, b: 0xc0, a: 255 } });
        expect(borderColor(AUTOMATIC)).toBe('Automatic');
    });

    it('offers "This section" only where there are several', () => {
        expect(pageChoices(1).map((c) => c.id)).toEqual([
            'WholeDocument',
            'FirstPage',
            'AllExceptFirstPage',
        ]);
        expect(pageChoices(2).at(-1)?.id).toBe('ThisSection');
    });
});
