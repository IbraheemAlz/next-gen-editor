import { appendStoredEntry } from '../zip-append';
import { documentXml, storedDocx } from './docx';

/* A `.docx` with comments as other programs write them, one paragraph of text
 * for each: "text 0", "text 1", … */

const W = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main';
const W14 = 'http://schemas.microsoft.com/office/word/2010/wordml';
const W15 = 'http://schemas.microsoft.com/office/word/2012/wordml';
const MC = 'http://schemas.openxmlformats.org/markup-compatibility/2006';
const PARTS = [
    [
        'comments',
        'http://schemas.openxmlformats.org/officeDocument/2006/relationships/comments',
        'application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml',
    ],
    [
        'commentsExtended',
        'http://schemas.microsoft.com/office/2011/relationships/commentsExtended',
        'application/vnd.openxmlformats-officedocument.wordprocessingml.commentsExtended+xml',
    ],
] as const;

/** The parts, `comments` and `rows` being the elements in them. */
export const commentsXml = (comments: string): string =>
    `<w:comments xmlns:w="${W}" xmlns:mc="${MC}" xmlns:w14="${W14}" mc:Ignorable="w14">${comments}</w:comments>`;
export const extendedXml = (rows: string): string =>
    `<w15:commentsEx xmlns:w15="${W15}">${rows}</w15:commentsEx>`;

/** The package: `count` paragraphs, each with the comment of its number. */
export function commentedDocx(
    count: number,
    comments: string,
    rows: string,
    settings?: string,
): Uint8Array {
    const paragraphs = Array.from(
        { length: count },
        (_, id) =>
            `<w:p><w:commentRangeStart w:id="${id}"/><w:r><w:t>text ${id}</w:t></w:r>` +
            `<w:commentRangeEnd w:id="${id}"/><w:r><w:commentReference w:id="${id}"/></w:r></w:p>`,
    );
    const types = PARTS.map(
        ([part, , type]) => `<Override PartName="/word/${part}.xml" ContentType="${type}"/>`,
    );
    const rels = PARTS.map(
        ([part, type], n) =>
            `<Relationship Id="rIdC${n}" Type="${type}" Target="${part}.xml"/>`,
    );
    const main = 'application/vnd.openxmlformats-officedocument.wordprocessingml';
    /* `storedDocx` adds the row of the settings part to a self-closing root. */
    let zip = storedDocx(documentXml(paragraphs.join('')), undefined, undefined, {
        contentTypes:
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
            '<Default Extension="xml" ContentType="application/xml"/>' +
            `<Override PartName="/word/document.xml" ContentType="${main}.document.main+xml"/>` +
            (settings ? `<Override PartName="/word/settings.xml" ContentType="${main}.settings+xml"/>` : '') +
            `${types.join('')}</Types>`,
        documentRels:
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
            (settings
                ? '<Relationship Id="rIdS" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/settings" Target="settings.xml"/>'
                : '') +
            `${rels.join('')}</Relationships>`,
    });
    const enc = new TextEncoder();
    if (settings) zip = appendStoredEntry(zip, 'word/settings.xml', enc.encode(settings));
    zip = appendStoredEntry(zip, 'word/comments.xml', enc.encode(commentsXml(comments)));
    return appendStoredEntry(zip, 'word/commentsExtended.xml', enc.encode(extendedXml(rows)));
}
