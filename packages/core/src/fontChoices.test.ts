/* Issues #1306 / #1307 - the rows under the editor's own fonts. */
import { describe, expect, it } from 'vitest';
import { familyId, fontGroups } from './fontChoices';

const SHIPPED = [
    { id: 'cairo', label: 'Cairo' },
    { id: 'noto-naskh', label: 'Noto Naskh Arabic' },
];

describe('familyId', () => {
    it('is the id the engine gives a family', () => {
        expect(familyId('House & Co')).toBe('house-&-co');
        expect(familyId('  Sakkal  Majalla ')).toBe('sakkal-majalla');
        expect(familyId('ÉCOLE Ünit'), 'only A to Z').toBe('École-Ünit');
        expect(familyId('خط الدار')).toBe('خط-الدار');
    });
});

describe('fontGroups', () => {
    it('lists each family once, by name, and no empty heading', () => {
        const groups = fontGroups(SHIPPED, [
            { label: 'In this document', families: ['House', 'cairo', 'Dar'] },
            { label: 'Your fonts', families: ['House', 'House', 'Noto Naskh Arabic'] },
            { label: 'Yours', families: ['Yard', 'Yard'] },
        ]);
        expect(groups).toEqual([
            {
                label: 'In this document',
                fonts: [
                    { id: 'dar', label: 'Dar' },
                    { id: 'house', label: 'House' },
                ],
            },
            { label: 'Yours', fonts: [{ id: 'yard', label: 'Yard' }] },
        ]);
    });
});
