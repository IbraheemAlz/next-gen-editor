import { describe, expect, it } from 'vitest';
import { asItIsNow, type PickedFile } from './fileAccess';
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

describe('the way from the offer to the open (#496)', () => {
    it('reads the file anew, and it is still one to repair', async () => {
        const file = new File(['cut'], 'Report.docx');
        const now = new File(['cut again'], 'Report.docx');
        const onDisk = { getFile: async () => now } as unknown as NonNullable<PickedFile['onDisk']>;
        const gone = {
            getFile: () => Promise.reject(new Error('gone')),
        } as unknown as NonNullable<PickedFile['onDisk']>;

        expect((await asItIsNow({ file, repair: true })).repair).toBe(true);
        expect((await asItIsNow({ file, onDisk: gone, repair: true })).repair).toBe(true);
        const read = await asItIsNow({ file, onDisk, repair: true });
        expect(read.repair).toBe(true);
        expect(read.file).toBe(now);
        expect(read.onDisk).toBe(onDisk);
    });
});
