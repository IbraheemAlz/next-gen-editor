import { appendStoredEntry } from '../zip-append';
import { documentXml, storedDocx } from './docx';

/* A `.docx` with comments as other programs write them, one paragraph of text
 * for each: "text 0", "text 1", … */

const W = 'http://schemas.openxmlformats.org/wordprocessingml/2006/main';
const W14 = 'http://schemas.microsoft.com/office/word/2010/wordml';
const W15 = 'http://schemas.microsoft.com/office/word/2012/wordml';
const MC = 'http://schemas.openxmlformats.org/markup-compatibility/2006';
const REL = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const EXTENDED_REL = 'http://schemas.microsoft.com/office/2011/relationships/commentsExtended';
const TYPE = 'application/vnd.openxmlformats-officedocument.wordprocessingml';

/** The parts, `comments` and `rows` being the elements in them. */
export const commentsXml = (comments: string): string =>
    `<w:comments xmlns:w="${W}" xmlns:mc="${MC}" xmlns:w14="${W14}" mc:Ignorable="w14">${comments}</w:comments>`;
export const extendedXml = (rows: string): string =>
    `<w15:commentsEx xmlns:w15="${W15}">${rows}</w15:commentsEx>`;

/** `text` with the comment `id` on it. */
const under = (id: number, text: string): string =>
    `<w:commentRangeStart w:id="${id}"/><w:r><w:t>${text}</w:t></w:r>` +
    `<w:commentRangeEnd w:id="${id}"/><w:r><w:commentReference w:id="${id}"/></w:r>`;

/** The package around `body`, the last paragraph's section and `parts`. */
function commentPackage(body: string, parts: Record<string, string>): Uint8Array {
    const names = Object.keys(parts);
    const kind = (part: string): string => part.replace(/\d+$/, '');
    const types = names.map(
        (part) =>
            `<Override PartName="/word/${part}.xml" ContentType="${TYPE}.${kind(part)}+xml"/>`,
    );
    const rels = names.map((part) => {
        const type = part === 'commentsExtended' ? EXTENDED_REL : `${REL}/${kind(part)}`;
        return `<Relationship Id="rId_${part}" Type="${type}" Target="${part}.xml"/>`;
    });
    let zip = storedDocx(documentXml(body), undefined, undefined, {
        contentTypes:
            '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
            '<Default Extension="xml" ContentType="application/xml"/>' +
            `<Override PartName="/word/document.xml" ContentType="${TYPE}.document.main+xml"/>` +
            `${types.join('')}</Types>`,
        documentRels:
            '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
            `${rels.join('')}</Relationships>`,
    });
    const enc = new TextEncoder();
    for (const [part, xml] of Object.entries(parts))
        zip = appendStoredEntry(zip, `word/${part}.xml`, enc.encode(xml));
    return zip;
}

/** The package: `count` paragraphs, each with the comment of its number. */
export function commentedDocx(
    count: number,
    comments: string,
    rows: string,
    settings?: string,
): Uint8Array {
    const paragraphs = Array.from({ length: count }, (_, id) => `<w:p>${under(id, `text ${id}`)}</w:p>`);
    return commentPackage(paragraphs.join(''), {
        ...(settings === undefined ? {} : { settings }),
        comments: commentsXml(comments),
        commentsExtended: extendedXml(rows),
    });
}

/** Issue #264 — "body" with comment 0 on it, "the head" in the header with
 *  comment 1 on "head", and "the foot" in a footnote with comment 2 on "foot";
 *  comment `n` says "about n". */
export function storyCommentsDocx(): Uint8Array {
    const comments = [0, 1, 2].map(
        (id) =>
            `<w:comment w:id="${id}" w:author="Ada" w:date="2026-12-24T09:00:00Z" w:initials="A">` +
            `<w:p w14:paraId="0000000${id + 1}"><w:r><w:t>about ${id}</w:t></w:r></w:p></w:comment>`,
    );
    const the = '<w:r><w:t xml:space="preserve">the </w:t></w:r>';
    const line = (id: number, name: string): string =>
        `<w:footnote w:type="${name}" w:id="${id}"><w:p><w:r><w:${name}/></w:r></w:p></w:footnote>`;
    return commentPackage(
        `<w:p>${under(0, 'body')}<w:r><w:footnoteReference w:id="1"/></w:r></w:p>` +
            `<w:sectPr><w:headerReference xmlns:r="${REL}" w:type="default" r:id="rId_header1"/></w:sectPr>`,
        {
            header1: `<w:hdr xmlns:w="${W}"><w:p>${the}${under(1, 'head')}</w:p></w:hdr>`,
            footnotes:
                `<w:footnotes xmlns:w="${W}">` +
                line(-1, 'separator') +
                line(0, 'continuationSeparator') +
                `<w:footnote w:id="1"><w:p><w:r><w:footnoteRef/></w:r>${the}${under(2, 'foot')}</w:p></w:footnote>` +
                '</w:footnotes>',
            comments: commentsXml(comments.join('')),
            commentsExtended: extendedXml(''),
        },
    );
}
