/* Issue #897 — which files are pictures, and what is said of the others. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { pasteNotices } from './pasteNotes';
import {
    MAX_DOCUMENT_PICTURE_BYTES,
    MAX_PICTURES_AT_ONCE,
    MAX_PICTURE_BYTES,
    insertPictures,
    pastePictures,
    looksLikePicture,
    pictureTypeOf,
    readPicture,
    readPictures,
} from './pictureFiles';

const bytes = (head: string, rest = 8): Uint8Array<ArrayBuffer> =>
    Uint8Array.from([...head].map((c) => c.charCodeAt(0)).concat(Array<number>(rest).fill(0)));
const PNG = bytes('\x89PNG\r\n\x1a\n');
const JPEG = bytes('\xff\xd8\xff\xe0');
const file = (name: string, content: Uint8Array<ArrayBuffer>, type = ''): File =>
    new File([content], name, { type });
/** A file that says how large it is and must never be read. */
const huge = (name: string, size: number): File =>
    ({
        name,
        size,
        type: 'image/png',
        arrayBuffer: () => Promise.reject(new Error('read')),
    }) as unknown as File;

beforeEach(() => {
    /* Every picture is 40 x 30, a damaged one does not decode. */
    vi.stubGlobal('createImageBitmap', async (blob: Blob) => {
        if ((await blob.text()).includes('damaged')) throw new Error('decode');
        return { width: 40, height: 30, close: () => {} };
    });
});
afterEach(() => vi.unstubAllGlobals());

describe('which files are pictures', () => {
    it('the bytes say what a picture is, not its name or type', async () => {
        expect(pictureTypeOf(PNG)).toBe('image/png');
        expect(pictureTypeOf(JPEG)).toBe('image/jpeg');
        expect(pictureTypeOf(bytes('GIF89a'))).toBe('image/gif');
        expect(pictureTypeOf(bytes('RIFF\x10\0\0\0WEBPVP8 '))).toBe('image/webp');
        expect(pictureTypeOf(bytes('RIFF\x10\0\0\0WAVEfmt '))).toBeUndefined();
        expect(pictureTypeOf(bytes('BM'))).toBeUndefined();
        expect(pictureTypeOf(new Uint8Array())).toBeUndefined();
        const renamed = await readPicture(file('really-a-jpeg.png', JPEG, 'image/png'));
        expect(renamed).toMatchObject({ mime: 'image/jpeg', width: 40, height: 30 });
    });

    it('before it is read a picture is known by its type or its name', () => {
        const look = (name: string, type = '') => looksLikePicture({ name, type });
        expect(look('scan.tiff', 'image/tiff')).toBe(true);
        expect(look('PHOTO.JPG')).toBe(true);
        expect(look('notes.zip', 'application/zip')).toBe(false);
        expect(look('jpg')).toBe(false);
    });
});

describe('reading them', () => {
    it('keeps their order and names each file that is none', async () => {
        const { pictures, leftOut } = await readPictures([
            file('a.png', PNG),
            file('scan.bmp', bytes('BM')),
            file('b.jpg', JPEG),
            file('broken.png', bytes('\x89PNG\r\n\x1a\ndamaged')),
            file('empty.png', new Uint8Array()),
            huge('poster.png', MAX_PICTURE_BYTES + 1),
        ]);
        expect(pictures.map((p) => p.mime)).toEqual(['image/png', 'image/jpeg']);
        expect(leftOut).toEqual([
            { reason: 'UNSUPPORTED_FORMAT', count: 1, files: ['scan.bmp'] },
            { reason: 'NO_DATA', count: 2, files: ['broken.png', 'empty.png'] },
            { reason: 'TOO_LARGE', count: 1, files: ['poster.png'] },
        ]);
    });

    it('asks the browser only for a picture whose file is not whole', async () => {
        const asked: number[] = [];
        vi.stubGlobal('createImageBitmap', async (blob: Blob) => {
            asked.push(blob.size);
            throw new Error('decode');
        });
        const codes = (kind: number) => [0xff, 0xc4, 0, 20, kind, 1, ...Array<number>(15).fill(0), 1];
        const tables = [0xff, 0xdb, 0, 67, 0, ...Array<number>(64).fill(1), ...codes(0), ...codes(0x10)];
        const frame = [0xff, 0xc0, 0, 11, 8, 0, 30, 0, 40, 1, 1, 0x11, 0];
        const scan = [0xff, 0xda, 0, 8, 1, 1, 0, 0, 63, 0, 1, 2, 3];
        const whole = Uint8Array.from([0xff, 0xd8, ...tables, ...frame, ...scan, 0xff, 0xd9]);
        const { pictures, leftOut } = await readPictures([
            file('whole.jpg', whole),
            file('cut-off.jpg', whole.slice(0, -1)),
        ]);
        expect(pictures).toEqual([{ bytes: whole, mime: 'image/jpeg', width: 40, height: 30 }]);
        expect(leftOut).toEqual([{ reason: 'NO_DATA', count: 1, files: ['cut-off.jpg'] }]);
        expect(asked).toEqual([whole.length - 1]);
    });

    it('refuses more than go in at once as a whole, unread', async () => {
        const half = huge('half.png', MAX_DOCUMENT_PICTURE_BYTES / 2);
        const heavy = await readPictures([half, half, huge('one.png', 1)]);
        expect(heavy.pictures).toEqual([]);
        expect(heavy.leftOut).toMatchObject([{ reason: 'TOO_MANY', count: 3 }]);
        const many = await readPictures(Array(MAX_PICTURES_AT_ONCE + 1).fill(huge('x.png', 1)));
        expect(many.leftOut).toMatchObject([{ reason: 'TOO_MANY', count: 201 }]);
    });
});

describe('the command', () => {
    it('is one insert at the engine’s own caret, however many pictures', () => {
        const one = { bytes: PNG.slice(), mime: 'image/png', width: 1, height: 1 };
        const two = { ...one, bytes: PNG.slice() };
        expect(insertPictures([])).toBeUndefined();
        expect(insertPictures([one])).toEqual({
            command: { type: 'INSERT_IMAGE', image: one, fit: 'FitPage' },
            transfer: [one.bytes.buffer],
        });
        expect(insertPictures([one, two], 'Original')).toEqual({
            command: { type: 'INSERT_IMAGE', image: one, fit: 'Original', more: [two] },
            transfer: [one.bytes.buffer, two.bytes.buffer],
        });
    });

    it('says when the pictures come off the clipboard', () => {
        const one = { bytes: PNG.slice(), mime: 'image/png', width: 1, height: 1 };
        expect(pastePictures([])).toBeUndefined();
        expect(pastePictures([one])).toEqual({
            command: { type: 'INSERT_IMAGE', image: one, fit: 'FitPage', pasted: true },
            transfer: [one.bytes.buffer],
        });
    });
});

describe('what the user is told', () => {
    it('files are named, and never said to be pasted', () => {
        const [notice] = pasteNotices([
            { reason: 'UNSUPPORTED_FORMAT', count: 1, files: ['scan.bmp'] },
            { reason: 'NO_DATA', count: 5, files: ['a.png', 'b.png', 'c.png', 'd.png', 'e.png'] },
        ]);
        expect(notice?.title).toBe('6 files were not inserted');
        const lines = notice?.lines?.map((l) => l.replace(/[\u2068\u2069]/g, ''));
        expect(lines).toEqual([
            'scan.bmp is not a picture the editor can insert. Save it as PNG or JPEG first.',
            'a.png, b.png, c.png and 2 more are empty or damaged.',
        ]);
        expect(JSON.stringify(notice)).not.toContain('paste it');
        const two = pasteNotices([{ reason: 'TOO_LARGE', count: 2, files: ['a.png', 'b.png'] }]);
        expect(two[0]?.lines?.[0]).toContain('\u2068a.png\u2069 and \u2068b.png\u2069 are larger');
    });
});
