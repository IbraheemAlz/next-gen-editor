/* Issue #858 — a `.docx` made of its document part alone, so a golden can open
 * a document that is committed as text. */

const TYPES =
    '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
    '<Default Extension="xml" ContentType="application/xml"/>' +
    '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>' +
    '</Types>';

const RELS =
    '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
    '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/>' +
    '</Relationships>';

function crc32(data: Uint8Array): number {
    let crc = ~0;
    for (const byte of data) {
        crc ^= byte;
        for (let i = 0; i < 8; i++) crc = (crc >>> 1) ^ (crc & 1 ? 0xedb88320 : 0);
    }
    return ~crc >>> 0;
}

/** Little-endian fields: `[bytes, value]`. */
function record(fields: ReadonlyArray<readonly [2 | 4, number]>): Uint8Array {
    const out = new DataView(new ArrayBuffer(fields.reduce((n, [size]) => n + size, 0)));
    let at = 0;
    for (const [size, value] of fields) {
        if (size === 2) out.setUint16(at, value, true);
        else out.setUint32(at, value, true);
        at += size;
    }
    return new Uint8Array(out.buffer);
}

/** The package around `document` (a whole `word/document.xml`): a zip of
 *  stored entries, dated 1980-01-01. */
export function storedDocx(document: string): Uint8Array {
    const enc = new TextEncoder();
    const parts: Uint8Array[] = [];
    const directory: Uint8Array[] = [];
    const length = (chunks: Uint8Array[]): number => chunks.reduce((n, c) => n + c.length, 0);
    const entries = [
        ['[Content_Types].xml', TYPES],
        ['_rels/.rels', RELS],
        ['word/document.xml', document],
    ] as const;
    for (const [path, xml] of entries) {
        const [name, data] = [enc.encode(path), enc.encode(xml)];
        const common = [
            [2, 20],
            [2, 0],
            [2, 0],
            [2, 0],
            [2, 0x21],
            [4, crc32(data)],
            [4, data.length],
            [4, data.length],
            [2, name.length],
            [2, 0],
        ] as const;
        const offset = length(parts);
        parts.push(record([[4, 0x04034b50], ...common]), name, data);
        directory.push(
            record([
                [4, 0x02014b50],
                [2, 20],
                ...common,
                [2, 0],
                [2, 0],
                [2, 0],
                [4, 0],
                [4, offset],
            ]),
            name,
        );
    }
    const end = record([
        [4, 0x06054b50],
        [4, 0],
        [2, entries.length],
        [2, entries.length],
        [4, length(directory)],
        [4, length(parts)],
        [2, 0],
    ]);
    const out = new Uint8Array(length(parts) + length(directory) + end.length);
    let at = 0;
    for (const chunk of [...parts, ...directory, end]) {
        out.set(chunk, at);
        at += chunk.length;
    }
    return out;
}
