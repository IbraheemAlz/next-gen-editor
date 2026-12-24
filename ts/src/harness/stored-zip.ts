/* Issue #856 — a package built from text parts in the browser: a fixture that
 * is a text file in the tree needs no binary document beside it. STORED
 * entries only, no zip64; sizes and dates are fixed by the parts. */

function crc32(data: Uint8Array): number {
    let c = 0xffffffff;
    for (const b of data) {
        c ^= b;
        for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1;
    }
    return ~c >>> 0;
}

/** A .zip of `entries`, in their order. */
export function storedZip(entries: ReadonlyArray<readonly [name: string, data: Uint8Array]>): Uint8Array {
    const chunks: Uint8Array[] = [];
    const central: Uint8Array[] = [];
    let offset = 0;
    /* The fields both kinds of record share: version, flags, method, time,
       date (1 January 1980), checksum, sizes, name length, extra length. */
    const header = (signature: number, size: number, at: number, name: Uint8Array, data: Uint8Array): DataView => {
        const view = new DataView(new ArrayBuffer(size));
        view.setUint32(0, signature, true);
        view.setUint16(at, 20, true);
        view.setUint16(at + 8, 0x21, true);
        view.setUint32(at + 10, crc32(data), true);
        view.setUint32(at + 14, data.length, true);
        view.setUint32(at + 18, data.length, true);
        view.setUint16(at + 22, name.length, true);
        return view;
    };
    for (const [path, data] of entries) {
        const name = new TextEncoder().encode(path);
        const local = header(0x04034b50, 30, 4, name, data);
        const entry = header(0x02014b50, 46, 6, name, data);
        entry.setUint16(4, 20, true);
        entry.setUint32(42, offset, true);
        chunks.push(new Uint8Array(local.buffer), name, data);
        central.push(new Uint8Array(entry.buffer), name);
        offset += 30 + name.length + data.length;
    }
    const size = central.reduce((n, c) => n + c.length, 0);
    const end = new DataView(new ArrayBuffer(22));
    end.setUint32(0, 0x06054b50, true);
    end.setUint16(8, entries.length, true);
    end.setUint16(10, entries.length, true);
    end.setUint32(12, size, true);
    end.setUint32(16, offset, true);
    const all = [...chunks, ...central, new Uint8Array(end.buffer)];
    const out = new Uint8Array(offset + size + 22);
    let at = 0;
    for (const part of all) {
        out.set(part, at);
        at += part.length;
    }
    return out;
}

const REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const OPC = 'http://schemas.openxmlformats.org/package/2006';
const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';

/** `word/styles.xml` for the reference pictures: 15 pt Arial, single lines, no
 *  gaps. A picture of formulas or shapes must not move with the look of a file
 *  that has no styles (issue #932). MIRRORED in `format_docx::test_fixtures`
 *  (`framed_pictures_docx`). */
export const PICTURE_LOOK =
    `${XML}\n<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults>` +
    '<w:rPrDefault><w:rPr><w:rFonts w:ascii="Arial" w:hAnsi="Arial"/><w:sz w:val="30"/><w:szCs w:val="30"/></w:rPr></w:rPrDefault>' +
    '<w:pPrDefault/></w:docDefaults></w:styles>';

/** The smallest .docx around one `word/document.xml`, with `styles` as its
 *  `word/styles.xml`. */
export function docxOfDocumentXml(document: string, styles?: string): Uint8Array {
    const text = (s: string): Uint8Array => new TextEncoder().encode(s);
    const looks: ReadonlyArray<readonly [string, Uint8Array]> =
        styles === undefined
            ? []
            : [
                  [
                      'word/_rels/document.xml.rels',
                      text(
                          `${XML}<Relationships xmlns="${OPC}/relationships">` +
                              `<Relationship Id="rId1" Type="${REL}/styles" Target="styles.xml"/></Relationships>`,
                      ),
                  ],
                  ['word/styles.xml', text(styles)],
              ];
    return storedZip([
        [
            '[Content_Types].xml',
            text(
                `${XML}<Types xmlns="${OPC}/content-types">` +
                    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
                    '<Default Extension="xml" ContentType="application/xml"/>' +
                    '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>' +
                    (styles === undefined
                        ? ''
                        : '<Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>') +
                    '</Types>',
            ),
        ],
        [
            '_rels/.rels',
            text(
                `${XML}<Relationships xmlns="${OPC}/relationships">` +
                    `<Relationship Id="rId1" Type="${REL}/officeDocument" Target="word/document.xml"/></Relationships>`,
            ),
        ],
        ['word/document.xml', text(document)],
        ...looks,
    ]);
}
