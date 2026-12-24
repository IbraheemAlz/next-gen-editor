import { describe, expect, it } from 'vitest';
import type { BridgeSlotFormat } from '@nge/core';
import { sizeProblem, slotFormats, slotPatch, slotSeed, type SlotDraft } from './fontSlots';

const format = (mixed?: BridgeSlotFormat['mixed']): BridgeSlotFormat => ({
    font_family: 'cairo',
    font_size: 10.500000953674316,
    bold: true,
    italic: false,
    ...(mixed ? { mixed } : {}),
});
const ALL = { font_family: true, font_size: true, bold: true, italic: true };

describe('a section of the Font dialog', () => {
    it('opens with what the text has and sends only what changed', () => {
        const seed = slotSeed(format());
        expect(seed).toEqual({ family: 'cairo', size: 10.5, bold: true, italic: false });
        expect(slotPatch(seed, seed)).toEqual({});
        const draft: SlotDraft = { family: 'amiri', size: 12, bold: false, italic: true };
        expect(slotPatch(seed, draft)).toEqual({
            fontFamily: 'amiri',
            fontSize: 12,
            bold: false,
            italic: true,
        });
        expect(slotPatch(seed, { ...seed, size: 12 })).toEqual({ fontSize: 12 });
    });

    it('opens empty where the text does not agree, and leaves that alone', () => {
        const seed = slotSeed(format(ALL));
        const nothing = { family: undefined, size: undefined, bold: undefined, italic: undefined };
        expect(seed).toEqual(nothing);
        expect(slotPatch(seed, seed)).toEqual({});
        expect(sizeProblem(seed, seed)).toBeNull();
        /* One value differs, the others are shown. */
        const size = slotSeed(format({ ...ALL, font_family: false, bold: false, italic: false }));
        expect(size).toEqual({ family: 'cairo', size: undefined, bold: true, italic: false });
    });

    it("takes the first character's own values as a change", () => {
        const seed = slotSeed(format(ALL));
        const first: SlotDraft = { family: 'cairo', size: 10.5, bold: true, italic: false };
        expect(slotPatch(seed, first)).toEqual({
            fontFamily: 'cairo',
            fontSize: 10.5,
            bold: true,
            italic: false,
        });
    });

    /* Issue #1345 - one change with up to three parts. */
    it('sends what both sets are given alike once, and the rest to its own set', () => {
        const both = { fontSize: 14, bold: true };
        const effects = { hidden: true };
        expect(slotFormats({}, {})).toEqual([]);
        expect(slotFormats(both, { ...both })).toEqual([['Both', both]]);
        expect(slotFormats(both, both, effects)).toEqual([['Both', { ...both, effects }]]);
        expect(slotFormats({}, {}, effects)).toEqual([['Both', { effects }]]);
        expect(slotFormats(both, {})).toEqual([['Latin', both]]);
        expect(slotFormats({}, { italic: false })).toEqual([['ComplexScript', { italic: false }]]);
        expect(slotFormats({ fontFamily: 'amiri', fontSize: 20 }, { fontSize: 22 })).toEqual([
            ['Latin', { fontFamily: 'amiri', fontSize: 20 }],
            ['ComplexScript', { fontSize: 22 }],
        ]);
        /* One font for all text, in two sizes. */
        const [latin, complex] = [
            { fontFamily: 'amiri', fontSize: 20 },
            { fontFamily: 'amiri', fontSize: 22 },
        ];
        expect(slotFormats(latin, complex, effects)).toEqual([
            ['Both', { fontFamily: 'amiri', effects }],
            ['Latin', { fontSize: 20 }],
            ['ComplexScript', { fontSize: 22 }],
        ]);
    });

    it('refuses a size Word refuses, and an emptied box that had one', () => {
        const one = slotSeed(format());
        const many = slotSeed(format(ALL));
        for (const size of [0, 1639, Number.POSITIVE_INFINITY]) {
            expect(sizeProblem(one, { ...one, size })).toContain('between 1 and 1638');
            expect(sizeProblem(many, { ...many, size })).toContain('between 1 and 1638');
        }
        expect(sizeProblem(one, { ...one, size: Number.NaN })).toContain('between');
        const emptied = { ...many, size: Number.NaN };
        expect(sizeProblem(many, emptied)).toBeNull();
        expect(slotPatch(many, emptied)).toEqual({});
    });
});
