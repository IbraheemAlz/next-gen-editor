/* Test helper (issues #1193, #1197): a small file of each of Word's kinds, a
 * signed one, and a workbook. Made here: nobody's macro, nobody's signature. */
import { appendStoredEntry } from '../zip-append';
import { documentXml, readZipEntry } from './docx';

const TYPES = {
    docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml',
    dotx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml',
    docm: 'application/vnd.ms-word.document.macroEnabled.main+xml',
    dotm: 'application/vnd.ms-word.template.macroEnabledTemplate.main+xml',
} as const;
export type WordKind = keyof typeof TYPES;

const XML = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';
const PACKAGE = 'http://schemas.openxmlformats.org/package/2006/';
const SIGNATURE = 'application/vnd.openxmlformats-package.digital-signature-';

/** What the macro project of a `.docm` / `.dotm` made here says. */
export const MACROS = 'no code of anybody';

type Row = readonly [type: string, target: string];

const rels = (...rows: Row[]): string =>
    `${XML}<Relationships xmlns="${PACKAGE}relationships">` +
    rows.map(([type, to], i) => `<Relationship Id="rId${i + 1}" Type="${type}" Target="${to}"/>`).join('') +
    '</Relationships>';

const types = (rows: string): string =>
    `${XML}<Types xmlns="${PACKAGE}content-types">` +
    `<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>` +
    `<Default Extension="xml" ContentType="application/xml"/>${rows}</Types>`;

const override = (part: string, type: string): string =>
    `<Override PartName="/${part}" ContentType="${type}"/>`;

function pack(parts: Record<string, string>): Uint8Array {
    const end = Buffer.alloc(22);
    end.writeUInt32LE(0x06054b50, 0);
    return Object.entries(parts).reduce(
        (zip, [name, text]) => appendStoredEntry(zip, name, new TextEncoder().encode(text)),
        new Uint8Array(end) as Uint8Array,
    );
}

const MAIN_PART: Row = [
    'http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument',
    'word/document.xml',
];

/** A file that says `text`, signed by nobody when `signed`. */
export function wordFile(kind: WordKind, text: string, signed = false): Uint8Array {
    const macros = kind.endsWith('m');
    const origin: Row[] = signed
        ? [[`${PACKAGE}relationships/digital-signature/origin`, '_xmlsignatures/origin.sigs']]
        : [];
    return pack({
        '[Content_Types].xml': types(
            (signed ? `<Default Extension="sigs" ContentType="${SIGNATURE}origin"/>` : '') +
                override('word/document.xml', TYPES[kind]) +
                (macros ? override('word/vbaProject.bin', 'application/vnd.ms-office.vbaProject') : '') +
                (signed ? override('_xmlsignatures/sig1.xml', `${SIGNATURE}xmlsignature+xml`) : ''),
        ),
        '_rels/.rels': rels(MAIN_PART, ...origin),
        'word/document.xml': documentXml(`<w:p><w:r><w:t>${text}</w:t></w:r></w:p>`),
        ...(macros && {
            'word/_rels/document.xml.rels': rels([
                'http://schemas.microsoft.com/office/2006/relationships/vbaProject',
                'vbaProject.bin',
            ]),
            'word/vbaProject.bin': MACROS,
        }),
        ...(signed && {
            '_xmlsignatures/origin.sigs': '',
            '_xmlsignatures/_rels/origin.sigs.rels': rels([
                `${PACKAGE}relationships/digital-signature/signature`,
                'sig1.xml',
            ]),
            '_xmlsignatures/sig1.xml': `${XML}<Signature xmlns="http://www.w3.org/2000/09/xmldsig#"/>`,
        }),
    });
}

/** An empty workbook of Excel's. */
export function workbook(): Uint8Array {
    const main = 'http://schemas.openxmlformats.org/spreadsheetml/2006/main';
    return pack({
        '[Content_Types].xml': types(
            override(
                'xl/workbook.xml',
                'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml',
            ),
        ),
        '_rels/.rels': rels([MAIN_PART[0], 'xl/workbook.xml']),
        'xl/workbook.xml': `${XML}<workbook xmlns="${main}"><sheets/></workbook>`,
    });
}

/** Which of Word's files `bytes` says it is. */
export function kindOf(bytes: Uint8Array): string {
    const declared = readZipEntry(bytes, '[Content_Types].xml');
    const kinds = Object.entries(TYPES).filter(([, type]) => declared.includes(`"${type}"`));
    return kinds.map(([kind]) => kind).join(' and ');
}

/** The names of the parts in `bytes`. */
export function partNames(bytes: Uint8Array): string[] {
    const buf = Buffer.from(bytes);
    const end = buf.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
    const names: string[] = [];
    let at = buf.readUInt32LE(end + 16);
    for (let left = buf.readUInt16LE(end + 10); left > 0; left--) {
        const length = buf.readUInt16LE(at + 28);
        names.push(buf.toString('utf8', at + 46, at + 46 + length));
        at += 46 + length + buf.readUInt16LE(at + 30) + buf.readUInt16LE(at + 32);
    }
    return names;
}
