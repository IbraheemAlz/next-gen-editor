import { describe, expect, it, vi } from 'vitest';
import type { Event } from '@nge/core';
import { openPickedFile } from './openFile';

/* Issue #1000 - an open that gets no answer from the engine says so. */

const file = (read: () => Promise<ArrayBuffer>) => ({ name: 'letters.docx', arrayBuffer: read });

describe('openPickedFile', () => {
    it("hands the bytes over and answers with the engine's reply", async () => {
        const reply = { type: 'DOCUMENT_LOADED' } as Event;
        const open = vi.fn(() => Promise.resolve(reply));
        const bytes = new Uint8Array([1, 2, 3]);
        expect(await openPickedFile(file(() => Promise.resolve(bytes.buffer)), open)).toBe(reply);
        expect(open).toHaveBeenCalledWith(bytes);
    });

    it('says that a file cannot be read (a folder, a file that is gone)', async () => {
        const open = vi.fn();
        const gone = file(() => Promise.reject(new DOMException('gone', 'NotFoundError')));
        expect(await openPickedFile(gone, open)).toMatch(/^“letters\.docx” could not be read\./);
        expect(open).not.toHaveBeenCalled();
    });

    it('says that the editor restarted under the open', async () => {
        const read = () => Promise.resolve(new ArrayBuffer(4));
        const open = () => Promise.reject(new Error('engine worker trapped; recovering'));
        expect(await openPickedFile(file(read), open)).toMatch(/editor restarted/);
    });
});
