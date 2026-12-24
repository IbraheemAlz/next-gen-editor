import { describe, expect, it } from 'vitest';
import { mayBeReadInPart, repairedName } from './repairOffer';

const bytes = (...parts: (string | number[])[]) =>
    new Uint8Array(parts.flatMap((p) => (typeof p === 'string' ? [...new TextEncoder().encode(p)] : p)));

describe('mayBeReadInPart (#496)', () => {
    it('is true when a part of a package is in the file, wherever', () => {
        expect(mayBeReadInPart(bytes('PK', [3, 4], 'rest'))).toBe(true);
        expect(mayBeReadInPart(bytes('PPK junk PK', [3, 4]))).toBe(true);
    });

    it('is false for a file with none, and for the old .doc format', () => {
        expect(mayBeReadInPart(bytes())).toBe(false);
        expect(mayBeReadInPart(bytes('PK', [3]))).toBe(false);
        expect(mayBeReadInPart(bytes('PK', [5, 6]))).toBe(false);
        expect(mayBeReadInPart(bytes([0xd0, 0xcf, 0x11, 0xe0], 'PK', [3, 4]))).toBe(false);
    });
});

describe('repairedName (#496)', () => {
    it('is another name, and always a .docx', () => {
        expect(repairedName('Report.docx')).toBe('Report (repaired).docx');
        expect(repairedName('v1.2 تقرير.docx')).toBe('v1.2 تقرير (repaired).docx');
        expect(repairedName('Report')).toBe('Report (repaired).docx');
    });
});
