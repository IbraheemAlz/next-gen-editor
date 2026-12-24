import type { Page } from '@playwright/test';
import { readZipEntry } from './docx';

/* What a saved document holds and WHERE, for the specs that ask in which place
 * a command landed (issues #964, #1024, #903). Read off `word/document.xml` by
 * a scanner of its own: it shares nothing with the engine's reader. */

/** The objects a paragraph can hold, as {@link outline} names them. */
const INLINE: ReadonlyArray<[RegExp, string]> = [
    [/^<w:br\b[^>]*w:type="page"/, '[page break]'],
    [/^<w:br\b[^>]*w:type="column"/, '[column break]'],
    [/^<w:fldChar\b[^>]*w:fldCharType="begin"|^<w:fldSimple\b/, '[field]'],
    [/^<w:footnoteReference\b/, '[footnote]'],
    [/^<w:endnoteReference\b/, '[endnote]'],
    [/^<w:sectPr\b/, '[section]'],
];

/** `word/document.xml` of the document as it would be saved now. */
export async function savedXml(page: Page): Promise<string> {
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(`SAVE_DOCX -> ${evt.type}`);
        return Array.from(evt.bytes as Uint8Array);
    });
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

const drawnAs = (drawn: string): string => {
    if (drawn.includes('txbxContent')) return 'text box';
    if (/<c:chart\b/.test(drawn)) return 'chart';
    return drawn.includes('<wps:wsp') ? 'shape' : 'picture';
};

/** One line per body paragraph, in document order: its text, with the objects
 *  in it named where they stand. A table is the line `[table]` (its cells left
 *  out), an object drawn by Word is `[picture]`, `[text box]`, `[chart]`,
 *  `[line]` or `[equation]`. The
 *  body's own `<w:sectPr>` is not listed. */
export function outline(xml: string): string[] {
    const body = xml
        .slice(xml.indexOf('<w:body'), xml.lastIndexOf('</w:body>'))
        .replace(/<w:sectPr\b(?:(?!<w:sectPr\b)[\s\S])*$/, '')
        .replace(/<w:tbl>[\s\S]*?<\/w:tbl>/g, '<w:p><w:t>[table]</w:t></w:p>')
        .replace(
            /<mc:AlternateContent>[\s\S]*?<\/mc:AlternateContent>|<w:drawing\b[^>]*>[\s\S]*?<\/w:drawing>/g,
            (drawn) => `<w:t>[${drawnAs(drawn)}]</w:t>`,
        )
        .replace(/<w:pict\b[\s\S]*?<\/w:pict>/g, '<w:t>[line]</w:t>')
        .replace(/<m:(oMathPara|oMath)(?=[\s>])[\s\S]*?<\/m:\1>/g, '<w:t>[equation]</w:t>');
    const lines: string[] = [];
    let line: string | undefined;
    let shown = false;
    for (const [token] of body.matchAll(/<[^>]*>|[^<]+/g)) {
        if (/^<w:p(?=[\s/>])/.test(token)) {
            line = '';
            if (token.endsWith('/>')) {
                lines.push(line);
                line = undefined;
            }
        } else if (token === '</w:p>') {
            lines.push(line ?? '');
            line = undefined;
        } else if (/^<w:t(?=[\s>])/.test(token)) {
            shown = !token.endsWith('/>');
        } else if (token === '</w:t>') {
            shown = false;
        } else if (line !== undefined) {
            if (!token.startsWith('<')) {
                if (shown) line += token;
            } else {
                line += INLINE.find(([tag]) => tag.test(token))?.[1] ?? '';
            }
        }
    }
    return lines;
}

/** The `<w:pPr>` of body paragraph `index` (`''`: it has none). */
export function paragraphProps(xml: string, index: number): string {
    const p = [...xml.matchAll(/<w:p(?=[\s>])[^>]*>[\s\S]*?<\/w:p>|<w:p\/>/g)][index]?.[0];
    if (p === undefined) throw new Error(`no paragraph ${index}`);
    return /<w:pPr>[\s\S]*?<\/w:pPr>/.exec(p)?.[0] ?? '';
}

/** For each paragraph of the saved file: does its mark have the size `pt`?
 *  Beside text a mark has no height (#1232), so the page does not tell. */
export async function marksOfSize(page: Page, pt: number): Promise<boolean[]> {
    const paragraphs = (await savedXml(page)).match(/<w:p[ >].*?<\/w:p>/gs) ?? [];
    return paragraphs.map((p) => {
        const mark = /<w:pPr>.*?<w:rPr>(.*?)<\/w:rPr>.*?<\/w:pPr>/s.exec(p)?.[1] ?? '';
        return mark.includes(`<w:sz w:val="${pt * 2}"/>`);
    });
}
