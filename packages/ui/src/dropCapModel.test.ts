/* Issue #865 - the draft behind the "Drop Cap" dialog. */
import { describe, expect, it } from 'vitest';
import { dropCapDraft, dropCapOf } from './dropCapModel';

describe('the Drop Cap dialog (#865)', () => {
    it('opens on Word’s defaults where the paragraph has none', () => {
        const draft = dropCapDraft({ kind: 'None', lines: 3, distance_pt: 0 });
        expect(draft).toEqual({ kind: 'None', font: '', lines: 3, distancePt: 0 });
        expect(dropCapDraft(undefined)).toEqual(draft);
    });

    it('gives back what it opened on', () => {
        for (const now of [
            { kind: 'Dropped', lines: 2, distance_pt: 7.2 },
            { kind: 'InMargin', lines: 10, distance_pt: 0, font_family: 'amiri' },
        ] as const) {
            expect(dropCapOf(dropCapDraft(now))).toEqual(now);
        }
    });

    it('names no font for the font of the text', () => {
        const draft = dropCapDraft({ kind: 'Dropped', lines: 3, distance_pt: 0, font_family: 'x' });
        expect(dropCapOf({ ...draft, font: '' })).not.toHaveProperty('font_family');
    });
});
