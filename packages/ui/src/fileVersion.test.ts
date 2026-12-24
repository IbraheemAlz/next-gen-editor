import { describe, expect, it, vi } from 'vitest';
import {
    isSameVersion,
    onDiskNow,
    STAMP_STEP_MS,
    versionOfBytes,
    type DiskContent,
} from './fileVersion';

/* Issue #1058 - is the file on the disk still the one this window knows? */

const NOW = Date.now();
const OLD = NOW - 60_000;
const bytes = (text: string) => new TextEncoder().encode(text);

/** A file on the disk, and how often its content was read. */
function there(text: string, lastModified: number, unreadable = false) {
    const arrayBuffer = vi.fn(async () => {
        if (unreadable) throw Object.assign(new Error(), { name: 'NotReadableError' });
        return bytes(text).buffer as ArrayBuffer;
    });
    const content: DiskContent = { size: bytes(text).length, lastModified, arrayBuffer };
    return { file: { getFile: async () => content }, arrayBuffer };
}

const same = async (
    known: { text: string; stamp: number | undefined },
    now: { text: string; stamp: number; unreadable?: boolean },
) => {
    const disk = there(now.text, now.stamp, now.unreadable);
    return {
        same: await isSameVersion(
            versionOfBytes(bytes(known.text), known.stamp),
            await onDiskNow(disk.file),
        ),
        read: disk.arrayBuffer.mock.calls.length > 0,
    };
};

describe('isSameVersion', () => {
    it('believes an old stamp, without reading the file', async () => {
        expect(await same({ text: 'one', stamp: OLD }, { text: 'one', stamp: OLD })).toEqual({
            same: true,
            read: false,
        });
    });

    it('another size is another file, whatever the stamp says', async () => {
        expect(await same({ text: 'one', stamp: OLD }, { text: 'four', stamp: OLD })).toEqual({
            same: false,
            read: false,
        });
    });

    it('a file that was only touched is the same one', async () => {
        expect(await same({ text: 'one', stamp: OLD }, { text: 'one', stamp: NOW })).toEqual({
            same: true,
            read: true,
        });
        expect((await same({ text: 'one', stamp: OLD }, { text: 'two', stamp: NOW })).same).toBe(false);
    });

    it('a young stamp proves nothing: two writes may share it', async () => {
        const stamp = Date.now() - STAMP_STEP_MS / 2;
        expect((await same({ text: 'one', stamp }, { text: 'two', stamp })).same).toBe(false);
        expect((await same({ text: 'one', stamp }, { text: 'one', stamp })).same).toBe(true);
    });

    it('a file whose stamp nobody could read is compared by its content', async () => {
        expect((await same({ text: 'one', stamp: undefined }, { text: 'one', stamp: OLD })).same).toBe(
            true,
        );
        expect((await same({ text: 'one', stamp: undefined }, { text: 'two', stamp: OLD })).same).toBe(
            false,
        );
    });

    it('a file that changes while it is read has changed', async () => {
        const now = { text: 'one', stamp: NOW, unreadable: true };
        expect((await same({ text: 'one', stamp: OLD }, now)).same).toBe(false);
    });

    it('believes the stamp where nothing can be hashed', async () => {
        vi.stubGlobal('crypto', {});
        const stamp = Date.now();
        expect((await same({ text: 'one', stamp }, { text: 'one', stamp })).same).toBe(true);
        expect((await same({ text: 'one', stamp: OLD }, { text: 'one', stamp })).same).toBe(false);
    });

    it('gone is a state of its own', async () => {
        const known = versionOfBytes(bytes('one'), OLD);
        expect(await isSameVersion(known, 'gone')).toBe(false);
        expect(await isSameVersion('gone', known)).toBe(false);
        expect(await isSameVersion('gone', 'gone')).toBe(true);
    });
});

describe('versionOfBytes', () => {
    it('keeps the hash of bytes that are given away right after', async () => {
        const given = bytes('one');
        const known = versionOfBytes(given, OLD);
        structuredClone(given.buffer, { transfer: [given.buffer] });
        expect(given.byteLength, 'they went to the worker').toBe(0);
        expect(known.size).toBe(3);
        expect(await known.hash()).toBe(await versionOfBytes(bytes('one'), OLD).hash());
        expect(await known.hash()).toMatch(/^[0-9a-f]{64}$/);
    });
});

describe('onDiskNow', () => {
    const failing = (name: string) => ({
        getFile: () => Promise.reject(Object.assign(new Error(name), { name })),
    });

    it('says when there is no file any more', async () => {
        expect(await onDiskNow(failing('NotFoundError'))).toBe('gone');
    });

    it('any other failure says nothing about the file', async () => {
        await expect(onDiskNow(failing('NotAllowedError'))).rejects.toThrow('NotAllowedError');
    });
});
