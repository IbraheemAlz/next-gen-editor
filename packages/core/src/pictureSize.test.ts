/* Issue #1368 — the size of a photo out of its file, without decoding it: only of
 * a file the browser decodes, and never another size than the browser's. The files
 * are built here byte by byte. */
import { describe, expect, it } from 'vitest';
import { pictureSizeOf } from './pictureSize';

const text = (s: string): number[] => [...s].map((c) => c.charCodeAt(0));
const be = (n: number, bytes: number): number[] =>
    Array.from({ length: bytes }, (_, i) => Math.floor(n / 256 ** (bytes - 1 - i)) % 256);
const le = (n: number, bytes: number): number[] => be(n, bytes).reverse();
const zeros = (n: number): number[] => Array<number>(n).fill(0);
const file = (...parts: number[][]): Uint8Array => Uint8Array.from(parts.flat());

/* ---- JPEG ---- */
const segment = (mark: number, data: number[]): number[] => [0xff, mark, ...be(data.length + 2, 2), ...data];
/** A table of 64 numbers, and a table of codes: `kind` 0 is DC, 1 is AC. */
const quant = (number = 0): number[] => segment(0xdb, [number, ...Array<number>(64).fill(1)]);
const codes = (kind: number, number = 0, values = [1, 2]): number[] =>
    segment(0xc4, [kind * 16 + number, 0, values.length, ...zeros(14), ...values]);
const TABLES = [...quant(), ...codes(0), ...codes(1)];
const frame = (w: number, h: number, mark = 0xc0, bits = 8, colours = [1, 2, 3]): number[] =>
    segment(mark, [bits, ...be(h, 2), ...be(w, 2), colours.length, ...colours.flatMap((c) => [c, 0x11, 0])]);
/** The picture's data: `FF` stands in it before 00 and before a restart mark. */
const scanOf = (part = [0, 63, 0], colour = 1, tables = 0): number[] =>
    [...segment(0xda, [1, colour, tables, ...part]), 1, 2, 0xff, 0, 3, 0xff, 0xd3, 4, 0xff, 0];
const scan = scanOf();
const START = [0xff, 0xd8];
const END = [0xff, 0xd9];
const jfif = segment(0xe0, [...text('JFIF\0'), 1, 1, 0, 0, 1, 0, 1, 0, 0]);
/** EXIF data that says which way up the photo is, between two other tags. */
const exif = (way: number, { little = false, type = 3, tags = 1 } = {}): number[] => {
    const n = little ? le : be;
    const tag = (id: number, kind: number, value: number[]) => [...n(id, 2), ...n(kind, 2), ...n(1, 4), ...value];
    const entries = [
        tag(0x010f, 2, [97, 0, 0, 0]),
        ...Array<number[]>(tags).fill(tag(0x0112, type, [...n(way, 2), 0, 0])),
        tag(0x0128, 3, [...n(2, 2), 0, 0]),
    ];
    const tiff = [text(little ? 'II*\0' : 'MM\0*'), n(8, 4), n(entries.length, 2), ...entries, n(0, 4)];
    return segment(0xe1, [...text('Exif\0\0'), ...tiff.flat()]);
};
const jpeg = (...parts: number[][]): Uint8Array => file(START, TABLES, ...parts, scan, END);

/* ---- PNG ---- */
const crc = (data: number[]): number => {
    let c = 0xffffffff;
    for (const byte of data) {
        c ^= byte;
        for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1;
    }
    return (c ^ 0xffffffff) >>> 0;
};
const chunk = (name: string, data: number[]): number[] => {
    const named = [...text(name), ...data];
    return [...be(data.length, 4), ...named, ...be(crc(named), 4)];
};
const ihdr = (w: number, h: number): number[] => chunk('IHDR', [...be(w, 4), ...be(h, 4), 8, 2, 0, 0, 0]);
const png = (...chunks: number[][]): Uint8Array => file(text('\x89PNG\r\n\x1a\n'), ...chunks);
const idat = chunk('IDAT', [1, 2, 3, 4]);
const iend = chunk('IEND', []);

const size = (width: number, height: number) => ({ width, height });

/** Whole files of every kind, and the size each says. */
const WHOLE: [string, string, Uint8Array, { width: number; height: number }][] = [
    ['a JPEG', 'image/jpeg', jpeg(jfif, frame(4000, 3000)), size(4000, 3000)],
    [
        'a progressive JPEG',
        'image/jpeg',
        file(START, TABLES, frame(640, 480, 0xc2), scanOf([0, 0, 1]), scanOf([1, 63, 0]), scanOf([0, 0, 0x10]), END),
        size(640, 480),
    ],
    ['a photo on its side', 'image/jpeg', jpeg(exif(6), frame(4000, 3000)), size(3000, 4000)],
    ['a PNG', 'image/png', png(ihdr(1920, 1080), idat, idat, iend), size(1920, 1080)],
];

describe('the size of a picture out of its file', () => {
    it.each(WHOLE)('%s says it', (_, mime, bytes, expected) => {
        expect(pictureSizeOf(bytes, mime)).toEqual(expected);
        /* Phones put a film or a second picture behind the first. */
        expect(pictureSizeOf(file([...bytes], [0xff, 0xd8, 1, 2, 3]), mime)).toEqual(expected);
    });

    it.each(WHOLE)('%s that was cut off anywhere is left to the browser', (_, mime, bytes) => {
        for (let end = 0; end < bytes.length; end++) {
            expect(pictureSizeOf(bytes.subarray(0, end), mime), `${end} bytes`).toBeUndefined();
        }
    });

    it('a photo of each of the eight ways up, in both byte orders', () => {
        for (const little of [false, true]) {
            for (let way = 1; way <= 8; way++) {
                const [w, h] = way >= 5 ? [30, 40] : [40, 30];
                const photo = jpeg(jfif, exif(way, { little }), frame(40, 30));
                expect(pictureSizeOf(photo, 'image/jpeg'), `${way}`).toEqual(size(w!, h!));
            }
        }
    });

    it('EXIF data that can be read in two ways is left to the browser', () => {
        const asked = [
            exif(0),
            exif(9),
            exif(6, { type: 4 }),
            exif(6, { tags: 2 }),
            [...exif(6), ...exif(1)],
            segment(0xe1, [...text('Exif\0\xff'), 1, 2]),
            segment(0xe1, [...text('Exif\0\0MM\0*'), ...be(0xfffffff0, 4)]),
            segment(0xe1, [...text('Exif\0\0II*\0'), ...le(8, 4), 0xff, 0xff]),
        ];
        for (const part of asked) expect(pictureSizeOf(jpeg(part, frame(40, 30)), 'image/jpeg')).toBeUndefined();
        /* Without the mark it stands as it is stored, and so does XMP data. */
        const plain = [exif(6, { tags: 0 }), segment(0xe1, text('http://ns.adobe.com/xap/1.0/\0'))];
        for (const part of plain) expect(pictureSizeOf(jpeg(part, frame(40, 30)), 'image/jpeg')).toEqual(size(40, 30));
    });

    it('a JPEG no browser decodes, or with a stray mark in its data, is left to it', () => {
        const asked = [
            jpeg(frame(40, 30, 0xc3)),
            jpeg(frame(40, 30, 0xc9)),
            jpeg(frame(40, 30, 0xc0, 12)),
            jpeg(frame(40, 30, 0xc0, 8, [1, 2])),
            jpeg(frame(40, 30, 0xc0, 8, [1, 1, 3])),
            jpeg(frame(40, 0)),
            jpeg(frame(40, 30), frame(50, 30)),
            jpeg(jfif),
            file(START, TABLES, frame(40, 30), END),
            file(START, TABLES, frame(40, 30), scan, [0xff, 0x48, 1, 2, 3], END),
        ];
        for (const [i, bytes] of asked.entries()) expect(pictureSizeOf(bytes, 'image/jpeg'), `${i}`).toBeUndefined();
    });

    it('a JPEG whose tables are missing or impossible is left to the browser', () => {
        const of = (...parts: number[][]) => pictureSizeOf(file(START, ...parts, END), 'image/jpeg');
        const picture = frame(40, 30);
        expect(of(quant(), codes(0), codes(1), picture, scan)).toEqual(size(40, 30));
        /* A picture's data need the tables they name, and before them. */
        expect(of(codes(0), codes(1), picture, scan)).toBeUndefined();
        expect(of(quant(), codes(1), picture, scan)).toBeUndefined();
        expect(of(quant(), codes(0), picture, scan)).toBeUndefined();
        expect(of(TABLES, picture, scanOf([0, 63, 0], 1, 0x10))).toBeUndefined();
        expect(of(TABLES, picture, scanOf([0, 63, 0], 9))).toBeUndefined();
        expect(of(TABLES, scan, picture)).toBeUndefined();
        const impossible = [
            quant(4),
            segment(0xdb, [0, 1, 2]),
            codes(2),
            codes(0, 4),
            codes(0, 0, [1, 16]),
            /* Three codes of one bit, and four of two: more than there are. */
            segment(0xc4, [0, 3, ...zeros(15), 1, 2, 3]),
            segment(0xc4, [0, 0, 4, ...zeros(14), 1, 2, 3, 4]),
            segment(0xc4, [0, 0, 2, ...zeros(14), 1]),
        ];
        for (const [i, table] of impossible.entries()) expect(of(TABLES, table, picture, scan), `${i}`).toBeUndefined();
        /* The parts of a progressive picture, and none of another one. */
        expect(of(TABLES, picture, scanOf([0, 0, 0]))).toBeUndefined();
        const slow = frame(40, 30, 0xc2);
        for (const part of [[0, 63, 0], [5, 2, 0], [1, 64, 0], [0, 0, 0x31], [0, 0, 0x0e]]) {
            expect(of(TABLES, slow, scanOf(part)), `${part}`).toBeUndefined();
        }
    });

    it('one changed bit anywhere in a PNG is seen', () => {
        const good = png(ihdr(40, 30), idat, iend);
        for (let at = 8; at < good.length; at++) {
            const bad = good.slice();
            bad[at]! ^= 0x10;
            expect(pictureSizeOf(bad, 'image/png'), `byte ${at}`).toBeUndefined();
        }
        const odd = [[idat, iend], [ihdr(40, 30), iend], [ihdr(40, 30), chunk('eXIf', [1]), idat, iend], [ihdr(40, 30), ihdr(9, 9), idat, iend]];
        for (const chunks of odd) expect(pictureSizeOf(png(...chunks), 'image/png')).toBeUndefined();
    });

    it('a PNG whose checksums would hold up the page is left to the browser', () => {
        const small = png(ihdr(40, 30), idat, iend);
        const padded = (length: number): Uint8Array => {
            const bytes = new Uint8Array(length);
            bytes.set(small);
            return bytes;
        };
        expect(pictureSizeOf(padded(4 * 1024 * 1024), 'image/png')).toEqual(size(40, 30));
        expect(pictureSizeOf(padded(4 * 1024 * 1024 + 1), 'image/png')).toBeUndefined();
    });

    it('a size nobody can decode, no size, and another kind of file', () => {
        expect(pictureSizeOf(png(ihdr(60_000, 60_000), idat, iend), 'image/png')).toBeUndefined();
        expect(pictureSizeOf(png(ihdr(0, 30), idat, iend), 'image/png')).toBeUndefined();
        for (const mime of ['image/gif', 'image/webp', 'image/tiff', '__proto__']) {
            expect(pictureSizeOf(png(ihdr(4, 3), idat, iend), mime), mime).toBeUndefined();
        }
        expect(pictureSizeOf(new Uint8Array(), 'image/jpeg')).toBeUndefined();
    });

    it('a file made to be slow to read ends all the same', () => {
        const many = (one: number[], start: number[]): Uint8Array => {
            const bytes = new Uint8Array(8 * 1024 * 1024);
            bytes.set(start);
            for (let at = start.length; at + one.length <= bytes.length; at += one.length) bytes.set(one, at);
            return bytes;
        };
        expect(pictureSizeOf(many([0xff, 0xe0, 0, 2], START), 'image/jpeg')).toBeUndefined();
        expect(pictureSizeOf(many([0xff], START), 'image/jpeg')).toBeUndefined();
        expect(pictureSizeOf(many(chunk('tEXt', []), [...png(ihdr(4, 3))]), 'image/png')).toBeUndefined();
    });
});
