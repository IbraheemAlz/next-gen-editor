import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { appendStoredEntry } from '../zip-append';
import { documentXml, storedDocx } from './docx';

/* Fonts nobody has, made of one the editor ships, and documents that bring
 * theirs along: no font file of anybody else is in the repository. */

const SANS = readFileSync(
    fileURLToPath(new URL('../../public/fonts/LiberationSans-Regular.ttf', import.meta.url)),
);

export interface MadeFont {
    family: string;
    bold?: boolean;
    /** `fsType` of `OS/2`: 2 = not for use inside a file. */
    rights?: number;
    /** How wide its letters are, times those of Liberation Sans. */
    wide?: number;
}

/** Several fonts in one file, as a computer keeps them (`.ttc`). */
export function collectionOf(fonts: readonly Buffer[]): Buffer {
    const head = Buffer.alloc(12 + 4 * fonts.length);
    head.write('ttcf');
    head.writeUInt32BE(0x10000, 4);
    head.writeUInt32BE(fonts.length, 8);
    let at = head.length;
    const parts = fonts.map((font, i) => {
        const part = Buffer.from(font);
        for (let row = 12; row < 12 + 16 * part.readUInt16BE(4); row += 16) {
            part.writeUInt32BE(part.readUInt32BE(row + 8) + at, row + 8);
        }
        head.writeUInt32BE(at, 12 + 4 * i);
        at += part.length;
        return part;
    });
    return Buffer.concat([head, ...parts]);
}

/** Liberation Sans under another name, each letter 1.4 times as wide. */
export function madeFont({ family, bold = false, rights = 0, wide = 1.4 }: MadeFont): Buffer {
    const tables: [string, Buffer][] = [];
    for (let i = 0; i < SANS.readUInt16BE(4); i += 1) {
        const row = 12 + 16 * i;
        const at = SANS.readUInt32BE(row + 8);
        const table = SANS.subarray(at, at + SANS.readUInt32BE(row + 12));
        tables.push([SANS.toString('latin1', row, row + 4), Buffer.from(table)]);
    }
    const of = (tag: string): Buffer => tables.find(([name]) => name === tag)![1];
    const widths = of('hmtx');
    for (let i = 0; i < of('hhea').readUInt16BE(34); i += 1) {
        widths.writeUInt16BE(Math.round(widths.readUInt16BE(4 * i) * wide), 4 * i);
    }
    of('OS/2').writeUInt16BE(bold ? 700 : 400, 4);
    of('OS/2').writeUInt16BE(rights, 8);
    of('OS/2').writeUInt16BE(bold ? 0x20 : 0x40, 62);
    of('head').writeUInt16BE(bold ? 1 : 0, 44);
    tables.find(([name]) => name === 'name')![1] = names(family, bold ? 'Bold' : 'Regular');

    const head = Buffer.from(SANS.subarray(0, 12 + 16 * tables.length));
    let at = head.length;
    const parts = tables.map(([, table], i) => {
        head.writeUInt32BE(at, 12 + 16 * i + 8);
        head.writeUInt32BE(table.length, 12 + 16 * i + 12);
        const padded = Buffer.concat([table, Buffer.alloc(-table.length & 3)]);
        at += padded.length;
        return padded;
    });
    return Buffer.concat([head, ...parts]);
}

function names(family: string, style: string): Buffer {
    const rows: [number, string][] = [
        [1, family],
        [2, style],
        [4, `${family} ${style}`],
        [6, `${family.replace(/[^A-Za-z0-9]/g, '')}-${style}`],
    ];
    const head = Buffer.alloc(6 + 12 * rows.length);
    head.writeUInt16BE(rows.length, 2);
    head.writeUInt16BE(head.length, 4);
    const texts: Buffer[] = [];
    let at = 0;
    rows.forEach(([id, text], i) => {
        const utf16 = Buffer.from(text, 'utf16le').swap16();
        [3, 1, 0x409, id, utf16.length, at].forEach((value, k) =>
            head.writeUInt16BE(value, 6 + 12 * i + 2 * k),
        );
        texts.push(utf16);
        at += utf16.length;
    });
    return Buffer.concat([head, ...texts]);
}

const KEY = '{1DFC96A9-B7F4-4C32-92A5-1A5B5D1B2A0E}';

/** ECMA-376 Part 1, 17.8.1: the first 32 bytes mixed with the key, whose digits
 *  are read from behind. */
function mixed(font: Buffer): Buffer {
    const key = Buffer.from(KEY.replace(/[{}-]/g, ''), 'hex').reverse();
    const out = Buffer.from(font);
    for (let i = 0; i < 32; i += 1) out[i]! ^= key[i % 16]!;
    return out;
}

const escaped = (text: string): string => text.replace(/&/g, '&amp;');

/** One line of text in `family`, of letters that differ in width. */
export function lineIn(family: string): string {
    const name = escaped(family);
    const fonts = `<w:rFonts w:ascii="${name}" w:hAnsi="${name}" w:cs="${name}"/>`;
    const text = 'aaaa eeee aaaa eeee';
    return `<w:p><w:r><w:rPr>${fonts}<w:sz w:val="28"/></w:rPr><w:t>${text}</w:t></w:r></w:p>`;
}

/** A document of one line in `family`, for File > Open. */
export const documentIn = (family: string) => picked(storedDocx(documentXml(lineIn(family))));

/** The same, with the font in it (Word: "Embed fonts in the file"). */
export function documentWith(font: MadeFont) {
    const xml = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
    const office = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
    const packaged = 'http://schemas.openxmlformats.org/package/2006';
    const types = 'application/vnd.openxmlformats-officedocument';
    const rels = (type: string, target: string): string =>
        `${xml}<Relationships xmlns="${packaged}/relationships">` +
        `<Relationship Id="rId1" Type="${office}/${type}" Target="${target}"/></Relationships>`;
    const contentTypes =
        `${xml}<Types xmlns="${packaged}/content-types">` +
        `<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>` +
        `<Default Extension="xml" ContentType="application/xml"/>` +
        `<Default Extension="odttf" ContentType="${types}.obfuscatedFont"/>` +
        `<Override PartName="/word/document.xml" ContentType="${types}.wordprocessingml.document.main+xml"/>` +
        `<Override PartName="/word/fontTable.xml" ContentType="${types}.wordprocessingml.fontTable+xml"/></Types>`;
    const table =
        `${xml}<w:fonts xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="${office}">` +
        `<w:font w:name="${escaped(font.family)}"><w:embedRegular r:id="rId1" w:fontKey="${KEY}"/></w:font></w:fonts>`;
    let zip = storedDocx(documentXml(lineIn(font.family)), undefined, undefined, {
        contentTypes,
        documentRels: rels('fontTable', 'fontTable.xml'),
    });
    for (const [name, data] of [
        ['word/fontTable.xml', Buffer.from(table)],
        ['word/_rels/fontTable.xml.rels', Buffer.from(rels('font', 'fonts/font1.odttf'))],
        ['word/fonts/font1.odttf', mixed(madeFont(font))],
    ] as const) {
        zip = appendStoredEntry(zip, name, data);
    }
    return picked(zip);
}

function picked(docx: Uint8Array) {
    return {
        name: 'line.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(docx),
    };
}
