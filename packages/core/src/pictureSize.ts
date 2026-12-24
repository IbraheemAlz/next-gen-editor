/**
 * Issue #1368 — how large a picture is, read out of its file. The browser says it
 * too, but only by decoding every pixel: most of a second and 48 MB for a photo of
 * a phone, and fifty of them one after the other before the first is on the page.
 *
 * Only a file that is WHOLE is believed. All four formats say how long their parts
 * are, so one that was cut off on its way shows it, and a PNG has a checksum on
 * every part. Whatever is not whole, or could be read in two ways, has no size
 * here: `createImageBitmap` is asked as before, and it refuses what is damaged.
 *
 * Every read may end outside the file (it is `undefined` or `NaN` then, and no
 * comparison with that is true), and every step goes forward.
 */
export interface PixelSize {
    width: number;
    height: number;
}

/** More pixels than this the browser may not decode at all: let it say so. A
 *  phone's largest photos have 50 million, most have 12. */
const MAX_PIXELS = 100_000_000;
/** Parts of one file: a PNG of 64 MiB has 8,000 of the usual size. */
const MAX_PARTS = 100_000;

/** The size of the picture as a browser shows it (a photo that says it was taken
 *  upright stands upright), or `undefined`: ask the browser. */
export function pictureSizeOf(bytes: Uint8Array, mime: string): PixelSize | undefined {
    const size = READERS[mime]?.(bytes);
    if (!size || !(size.width > 0 && size.height > 0)) return undefined;
    return size.width * size.height <= MAX_PIXELS ? size : undefined;
}

type Reader = (b: Uint8Array) => PixelSize | undefined;

const READERS: Record<string, Reader | undefined> = {
    'image/jpeg': jpeg,
    'image/png': png,
    'image/gif': gif,
    'image/webp': webp,
};

const be16 = (b: Uint8Array, at: number): number => b[at]! * 0x100 + b[at + 1]!;
const be32 = (b: Uint8Array, at: number): number => be16(b, at) * 0x10000 + be16(b, at + 2);
const le16 = (b: Uint8Array, at: number): number => b[at]! + b[at + 1]! * 0x100;
const le24 = (b: Uint8Array, at: number): number => le16(b, at) + b[at + 2]! * 0x10000;
const le32 = (b: Uint8Array, at: number): number => le16(b, at) + le16(b, at + 2) * 0x10000;
const name = (b: Uint8Array, at: number, length = 4): string =>
    String.fromCharCode(...b.subarray(at, at + length));

/** JPEG (ITU T.81): segments with a length, and behind each `SOS` the picture's
 *  data, in which `FF` stands only before `00` or a restart mark. */
function jpeg(b: Uint8Array): PixelSize | undefined {
    let size: PixelSize | undefined;
    let turned: boolean | undefined;
    let scans = 0;
    let at = 2;
    for (let part = 0; part < MAX_PARTS; part++) {
        if (b[at] !== 0xff) return undefined;
        /* Any number of FF may stand before a mark. */
        while (b[at + 1] === 0xff) at++;
        const mark = b[at + 1]!;
        if (mark === 0xd9) {
            if (!size || scans === 0) return undefined;
            return turned ? { width: size.height, height: size.width } : size;
        }
        const length = be16(b, at + 2);
        if (!(length >= 2 && at + 2 + length <= b.length)) return undefined;
        if (mark >= 0xc0 && mark <= 0xcf && mark !== 0xc4 && mark !== 0xc8 && mark !== 0xcc) {
            /* Baseline, extended, progressive, 8 bits, grey, colour or CMYK: what
               browsers decode. */
            const known = mark <= 0xc2 && b[at + 4] === 8 && [1, 3, 4].includes(b[at + 9]!);
            if (size || !known) return undefined;
            size = { width: be16(b, at + 7), height: be16(b, at + 5) };
        } else if (mark === 0xe1 && name(b, at + 4) === 'Exif') {
            const plain = turned === undefined && name(b, at + 8, 2) === '\0\0';
            const way = plain ? exifTurn(b.subarray(at + 10, at + 2 + length)) : undefined;
            if (way === undefined) return undefined;
            turned = way >= 5;
        }
        at += 2 + length;
        if (mark !== 0xda) continue;
        scans++;
        for (at = b.indexOf(0xff, at); at >= 0; at = b.indexOf(0xff, at + 2)) {
            const next = b[at + 1]!;
            if (next !== 0 && !(next >= 0xd0 && next <= 0xd7)) break;
        }
        if (at < 0) return undefined;
    }
    return undefined;
}

/** Which way up the photo is, 1 (as it is stored) to 8; from 5 on it lies on its
 *  side. The tag "Orientation" of the first directory of the EXIF data, a TIFF
 *  file of its own (the engine's `image_orientation.rs` reads the same one). */
function exifTurn(tiff: Uint8Array): number | undefined {
    const order = name(tiff, 0);
    if (order !== 'II*\0' && order !== 'MM\0*') return undefined;
    const [short, long] = order === 'MM\0*' ? [be16, be32] : [le16, le32];
    const directory = long(tiff, 4);
    const entries = short(tiff, directory);
    if (!(directory + 2 + entries * 12 <= tiff.length)) return undefined;
    let way: number | undefined;
    for (let at = directory + 2; at < directory + 2 + entries * 12; at += 12) {
        if (short(tiff, at) !== 0x0112) continue;
        const value = short(tiff, at + 8);
        const plain = short(tiff, at + 2) === 3 && long(tiff, at + 4) === 1;
        if (way !== undefined || !plain || value < 1 || value > 8) return undefined;
        way = value;
    }
    return way ?? 1;
}

/** PNG: chunks of a length, a name, the data and a checksum. */
function png(b: Uint8Array): PixelSize | undefined {
    let size: PixelSize | undefined;
    let filled = false;
    let at = 8;
    for (let part = 0; part < MAX_PARTS; part++) {
        const end = at + 8 + be32(b, at);
        if (!(end + 4 <= b.length)) return undefined;
        const kind = name(b, at + 4);
        if ((part === 0) !== (kind === 'IHDR')) return undefined;
        /* A photo's EXIF data here: not every browser turns the picture. */
        if (kind === 'eXIf') return undefined;
        if (crc32(b, at + 4, end) !== be32(b, end)) return undefined;
        if (kind === 'IHDR') {
            if (end !== 29) return undefined;
            size = { width: be32(b, 16), height: be32(b, 20) };
        }
        if (kind === 'IDAT') filled = true;
        if (kind === 'IEND') return filled ? size : undefined;
        at = end + 4;
    }
    return undefined;
}

let crcTable: Uint32Array | undefined;

/** The checksum of PNG (ISO 3309) over the bytes from `from` to `to`. */
function crc32(b: Uint8Array, from: number, to: number): number {
    crcTable ??= Uint32Array.from({ length: 256 }, (_, n) => {
        let c = n;
        for (let k = 0; k < 8; k++) c = c & 1 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        return c;
    });
    let c = 0xffffffff;
    for (let i = from; i < to; i++) c = crcTable[(c ^ b[i]!) & 0xff]! ^ (c >>> 8);
    return (c ^ 0xffffffff) >>> 0;
}

/** GIF 89a: the screen, then extensions and frames up to the end mark. */
function gif(b: Uint8Array): PixelSize | undefined {
    const [width, height] = [le16(b, 6), le16(b, 8)];
    const colours = (flags: number): number => (flags & 0x80 ? 6 << (flags & 7) : 0);
    /** Behind data in blocks of a length each; an empty one ends them. */
    const behind = (at: number): number => {
        while (b[at]! > 0) at += b[at]! + 1;
        return at + 1;
    };
    let frames = 0;
    let at = 13 + colours(b[10]!);
    for (let part = 0; part < MAX_PARTS; part++) {
        if (b[at] === 0x3b) return frames > 0 ? { width, height } : undefined;
        if (b[at] === 0x21) {
            at = behind(at + 2);
        } else if (b[at] === 0x2c) {
            /* A first frame that is larger than the screen makes that larger. */
            const [right, bottom] = [le16(b, at + 1) + le16(b, at + 5), le16(b, at + 3) + le16(b, at + 7)];
            if (frames++ === 0 && !(right <= width && bottom <= height)) return undefined;
            at = behind(at + 11 + colours(b[at + 9]!));
        } else {
            return undefined;
        }
    }
    return undefined;
}

/** WebP: a RIFF file whose chunks hold the picture, and with more than that in it
 *  a head of its own (`VP8X`), which has to agree with the picture. */
function webp(b: Uint8Array): PixelSize | undefined {
    const end = 8 + le32(b, 4);
    if (!(end <= b.length)) return undefined;
    let head: PixelSize | undefined;
    let picture: PixelSize | undefined;
    let at = 12;
    for (let part = 0; part < MAX_PARTS && at < end; part++) {
        const data = at + 8;
        const length = le32(b, at + 4);
        if (!(data + length <= end)) return undefined;
        const kind = name(b, at);
        if (kind === 'VP8X') {
            head = { width: le24(b, data + 4) + 1, height: le24(b, data + 7) + 1 };
        } else if (kind === 'VP8 ' || kind === 'VP8L') {
            if (picture) return undefined;
            picture = kind === 'VP8L' ? lossless(b, data) : lossy(b, data);
            if (!picture) return undefined;
        } else if (kind === 'ANMF' || kind === 'EXIF') {
            /* It moves, or it may say that it lies on its side. */
            return undefined;
        }
        at = data + length + (length % 2);
    }
    const same = !head || (head.width === picture?.width && head.height === picture.height);
    return same ? picture : undefined;
}

function lossy(b: Uint8Array, at: number): PixelSize | undefined {
    if ((b[at]! & 1) !== 0 || name(b, at + 3, 3) !== '\x9d\x01\x2a') return undefined;
    return { width: le16(b, at + 6) & 0x3fff, height: le16(b, at + 8) & 0x3fff };
}

function lossless(b: Uint8Array, at: number): PixelSize | undefined {
    const bits = le32(b, at + 1);
    if (b[at] !== 0x2f || !(bits < 0x20000000)) return undefined;
    return { width: (bits & 0x3fff) + 1, height: ((bits >>> 14) & 0x3fff) + 1 };
}
