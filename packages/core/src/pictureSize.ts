/**
 * Issue #1368 — how large a photo is, read out of its file. The browser says it
 * too, but only by decoding every pixel: most of a second and 48 MB for a photo of
 * a phone, and fifty of them one after the other before the first is on the page.
 *
 * Only a file the browser WILL decode is believed: one that is whole from end to
 * end, and whose tables are as the format wants them. Everything else has no size
 * here, `createImageBitmap` is asked as before, and it refuses what is damaged. A
 * PNG has a checksum on every part. A JPEG has none, but a decoder puts up with
 * damage in the picture's data and gives up only on its tables and marks. GIF and
 * WebP are not read: of damaged ones that look whole, browsers refuse one in four,
 * and only decoding tells which.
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
/** Parts of one file: a JPEG has some dozen, a PNG one for every 8 KiB. */
const MAX_PARTS = 100_000;
/** The checksums of a PNG are added up on the page's own thread, where the browser
 *  decodes beside it: a larger one is left to the browser. */
const MAX_PNG_BYTES = 4 * 1024 * 1024;

/** The size of the picture as a browser shows it (a photo that says it was taken
 *  upright stands upright), or `undefined`: ask the browser. */
export function pictureSizeOf(bytes: Uint8Array, mime: string): PixelSize | undefined {
    const size = mime === 'image/jpeg' ? jpeg(bytes) : mime === 'image/png' ? png(bytes) : undefined;
    if (!size || !(size.width > 0 && size.height > 0)) return undefined;
    return size.width * size.height <= MAX_PIXELS ? size : undefined;
}

const be16 = (b: Uint8Array, at: number): number => b[at]! * 0x100 + b[at + 1]!;
const be32 = (b: Uint8Array, at: number): number => be16(b, at) * 0x10000 + be16(b, at + 2);
const le16 = (b: Uint8Array, at: number): number => b[at]! + b[at + 1]! * 0x100;
const le32 = (b: Uint8Array, at: number): number => le16(b, at) + le16(b, at + 2) * 0x10000;
const name = (b: Uint8Array, at: number, length = 4): string =>
    String.fromCharCode(...b.subarray(at, at + length));

/** JPEG (ITU T.81): segments with a length, and behind each `SOS` the picture's
 *  data, in which `FF` stands only before `00` or a restart mark. */
function jpeg(b: Uint8Array): PixelSize | undefined {
    /** The numbers of the tables so far: `q0`…, `d0`… (DC codes), `a0`… (AC). */
    const tables = new Set<string>();
    let frame: Frame | undefined;
    let turned: boolean | undefined;
    let scans = 0;
    let at = 2;
    for (let part = 0; part < MAX_PARTS; part++) {
        if (b[at] !== 0xff) return undefined;
        /* Any number of FF may stand before a mark. */
        while (b[at + 1] === 0xff) at++;
        const mark = b[at + 1]!;
        if (mark === 0xd9) {
            if (!frame || scans === 0) return undefined;
            const { width, height } = frame;
            return turned ? { width: height, height: width } : { width, height };
        }
        const end = at + 2 + be16(b, at + 2);
        if (!(end >= at + 4 && end <= b.length)) return undefined;
        const data = b.subarray(at + 4, end);
        at = end;
        if (mark === 0xdb && !quantTables(data, tables)) return undefined;
        if (mark === 0xc4 && !codeTables(data, tables)) return undefined;
        if (mark >= 0xc0 && mark <= 0xcf && ![0xc4, 0xc8, 0xcc].includes(mark)) {
            if (frame) return undefined;
            frame = frameOf(data, mark);
            if (!frame) return undefined;
        }
        if (mark === 0xe1 && name(data, 0) === 'Exif') {
            const plain = turned === undefined && name(data, 4, 2) === '\0\0';
            const way = plain ? exifTurn(data.subarray(6)) : undefined;
            if (way === undefined) return undefined;
            turned = way >= 5;
        }
        if (mark !== 0xda) continue;
        if (!frame || !scanFits(data, frame, tables)) return undefined;
        scans++;
        for (at = b.indexOf(0xff, at); at >= 0; at = b.indexOf(0xff, at + 2)) {
            const next = b[at + 1]!;
            if (next !== 0 && !(next >= 0xd0 && next <= 0xd7)) break;
        }
        if (at < 0) return undefined;
    }
    return undefined;
}

interface Frame extends PixelSize {
    progressive: boolean;
    /** Its colours: their numbers, and the quantization table of each. */
    colours: Map<number, number>;
}

/** The head of the picture: baseline, extended or progressive, 8 bits; grey, three
 *  colours or CMYK. That is what browsers decode. */
function frameOf(data: Uint8Array, mark: number): Frame | undefined {
    const count = data[5]!;
    if (mark > 0xc2 || data[0] !== 8 || ![1, 3, 4].includes(count)) return undefined;
    if (data.length !== 6 + 3 * count) return undefined;
    const colours = new Map<number, number>();
    const across: number[] = [];
    const down: number[] = [];
    for (let at = 6; at < data.length; at += 3) {
        colours.set(data[at]!, data[at + 2]!);
        across.push(data[at + 1]! >> 4);
        down.push(data[at + 1]! & 15);
    }
    /** How coarse a colour is, as a whole part of the finest. */
    const fits = (sides: number[]): boolean => {
        const most = Math.max(...sides);
        return most <= 4 && sides.every((s) => s > 0 && most % s === 0);
    };
    if (colours.size !== count || !fits(across) || !fits(down)) return undefined;
    return { height: be16(data, 1), width: be16(data, 3), progressive: mark === 0xc2, colours };
}

/** `DQT`: per table a byte with its number, and 64 values of one or two bytes. */
function quantTables(data: Uint8Array, tables: Set<string>): boolean {
    let at = 0;
    while (at < data.length) {
        const [wide, number] = [data[at]! >> 4, data[at]! & 15];
        if (wide > 1 || number > 3) return false;
        tables.add(`q${number}`);
        at += 1 + 64 * (wide + 1);
    }
    return at === data.length;
}

/** `DHT`: per table a byte with its number, how many codes there are of 1 to 16
 *  bits, and what each stands for. No code is all ones (T.81, C.2). */
function codeTables(data: Uint8Array, tables: Set<string>): boolean {
    let at = 0;
    while (at < data.length) {
        const [kind, number] = [data[at]! >> 4, data[at]! & 15];
        let codes = 0;
        let free = 1;
        for (let bits = 1; bits <= 16; bits++) {
            const more = data[at + bits]!;
            codes += more;
            free = free * 2 - more;
            if (!(free > 0)) return false;
        }
        const values = data.subarray(at + 17, at + 17 + codes);
        if (kind > 1 || number > 3 || codes > 256) return false;
        if (kind === 0 && values.some((v) => v > 15)) return false;
        tables.add(`${kind === 0 ? 'd' : 'a'}${number}`);
        at += 17 + codes;
    }
    return at === data.length;
}

/** `SOS`: which colours the data behind it are of, with which tables, and of a
 *  progressive picture which part of them. */
function scanFits(data: Uint8Array, frame: Frame, tables: Set<string>): boolean {
    const count = data[0]!;
    if (!(count >= 1 && count <= 4) || data.length !== 4 + 2 * count) return false;
    const [first, last, step] = [data[1 + 2 * count]!, data[2 + 2 * count]!, data[3 + 2 * count]!];
    const [before, now] = [step >> 4, step & 15];
    if (frame.progressive) {
        const part = first === 0 ? last === 0 : first <= last && last <= 63 && count === 1;
        if (!part || now > 13 || (before !== 0 && before !== now + 1)) return false;
    } else if (first !== 0 || last !== 63 || step !== 0) {
        return false;
    }
    for (let at = 1; at <= 2 * count; at += 2) {
        const quant = frame.colours.get(data[at]!);
        const codes = data[at + 1]!;
        const wanted = [`q${quant}`];
        if (!frame.progressive || (first === 0 && before === 0)) wanted.push(`d${codes >> 4}`);
        if (!frame.progressive || first > 0) wanted.push(`a${codes & 15}`);
        if (wanted.some((table) => !tables.has(table))) return false;
    }
    return true;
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
    if (b.length > MAX_PNG_BYTES) return undefined;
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
