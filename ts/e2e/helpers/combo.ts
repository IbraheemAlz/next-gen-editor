import { expect, type Locator, type Page } from '@playwright/test';
import { inflateRawSync } from 'node:zlib';
import { boot, openTab, settle, type RibbonTab } from './editor';
import { openFile, saveFile } from './files';
import { images } from './images';
import { pdfPagePieces } from './pdf-text';
import { NS, REL, XML, docxPackage, pictureRun, png, type Rel } from './picture-docx';
import { DOCX_MIME } from './tables';

/* One feature inside another (`combo-pages-*.spec.ts`): documents of several
 * sections with their own paper, headers and footers, and the questions every
 * combination is asked: is it one undo step and does redo bring it back, and
 * does the saved file open as the same pages. */

export const INPUT = 'textarea[data-nge-hidden-input]';

/* ---- documents ----------------------------------------------------------- */

/** 11 pt Liberation Sans without paragraph spacing, so a line is a line; the
 *  styles a person uses most. */
export const STYLES =
    `${XML}<w:styles ${NS}><w:docDefaults><w:rPrDefault><w:rPr>` +
    '<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans" w:cs="Amiri"/>' +
    '<w:sz w:val="22"/><w:szCs w:val="22"/></w:rPr></w:rPrDefault></w:docDefaults>' +
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
    '<w:next w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>' +
    '<w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr>' +
    '<w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:left w:w="108" w:type="dxa"/><w:right w:w="108" w:type="dxa"/>' +
    '</w:tblCellMar></w:tblPr></w:style>' +
    '<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/>' +
    '<w:tblPr><w:tblBorders>' +
    ['top', 'left', 'bottom', 'right', 'insideH', 'insideV']
        .map((e) => `<w:${e} w:val="single" w:sz="4" w:space="0" w:color="auto"/>`)
        .join('') +
    '</w:tblBorders></w:tblPr></w:style></w:styles>';

const ARABIC = /[\u0600-\u06FF]/;

/** A paragraph; an Arabic text is a right-to-left one, as Word writes it. */
export function para(text: string, ppr = ''): string {
    const rtl = ARABIC.test(text);
    const props = `${ppr}${rtl ? '<w:bidi/>' : ''}`;
    const run = text && `<w:r>${rtl ? '<w:rPr><w:rtl/></w:rPr>' : ''}<w:t xml:space="preserve">${text}</w:t></w:r>`;
    return `<w:p>${props && `<w:pPr>${props}</w:pPr>`}${run}</w:p>`;
}

export const heading = (text: string): string => para(text, '<w:pStyle w:val="Heading1"/>');

/** `n` paragraphs "<what> 1" … "<what> n". */
export const lines = (what: string, n: number): string =>
    Array.from({ length: n }, (_, i) => para(`${what} ${i + 1}`)).join('');

export interface TableLook {
    /** A right-to-left table. */
    rtl?: boolean;
    /** The first row repeats on every page. */
    header?: boolean;
    /** The columns, twips (default: 2,000 each). */
    grid?: number[];
}

/** A Table Grid table of `rows`; an entry that starts with `<w:p` is the
 *  cell's own markup. */
export function grid(rows: string[][], look: TableLook = {}): string {
    const widths = look.grid ?? rows[0]!.map(() => 2000);
    const cell = (c: string, i: number): string =>
        `<w:tc><w:tcPr><w:tcW w:w="${widths[i]}" w:type="dxa"/></w:tcPr>${c.startsWith('<w:') ? c : para(c)}</w:tc>`;
    return (
        '<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/>' +
        `${look.rtl ? '<w:bidiVisual/>' : ''}<w:tblW w:w="0" w:type="auto"/></w:tblPr>` +
        `<w:tblGrid>${widths.map((w) => `<w:gridCol w:w="${w}"/>`).join('')}</w:tblGrid>` +
        rows
            .map(
                (r, i) =>
                    `<w:tr>${look.header && i === 0 ? '<w:trPr><w:tblHeader/></w:trPr>' : ''}${r.map(cell).join('')}</w:tr>`,
            )
            .join('') +
        '</w:tbl>'
    );
}

type Kind = 'default' | 'first' | 'even';
export interface Section {
    /** The section's blocks; the last one is a paragraph. */
    body: string;
    landscape?: boolean;
    /** Every margin, twips (default an inch). */
    margin?: number;
    continuous?: boolean;
    columns?: number;
    titlePage?: boolean;
    /** The text (or the markup) of its own headers and footers. */
    headers?: Partial<Record<Kind, string>>;
    footers?: Partial<Record<Kind, string>>;
    /** Further children of its `<w:sectPr>`, behind the margins. */
    more?: string;
}

export interface BookParts {
    /** Odd and even pages differ. */
    evenOdd?: boolean;
    /** The texts of the footnotes 1, 2, …; `note(n)` refers to one. */
    footnotes?: string[];
    /** A 64 x 32 picture; `picture()` shows it. */
    picture?: [number, number, number];
}

const HEADER_TYPE = 'application/vnd.openxmlformats-officedocument.wordprocessingml.';

/** The run that refers to footnote `n`. */
export const note = (n: number): string =>
    `<w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteReference w:id="${n}"/></w:r>`;

/** The run that shows the book's picture, 1 in x 1/2 in. */
export const picture = (): string => pictureRun('rIdPic');

/** A PAGE field. */
export const pageField = (): string =>
    '<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> PAGE </w:instrText></w:r>' +
    '<w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>';

/** A Letter document of these sections. */
export function book(sections: Section[], parts: BookParts = {}): Uint8Array {
    const rels: Rel[] = [['rIdStyles', `${REL}styles`, 'styles.xml']];
    const extra: Array<{ name: string; type: string; xml: string; rels?: Rel[] }> = [];
    const pictureRel: Rel = ['rIdPic', `${REL}image`, 'media/image1.png'];
    const bands = (s: Section): string => {
        let refs = '';
        for (const [area, root, texts] of [
            ['header', 'hdr', s.headers],
            ['footer', 'ftr', s.footers],
        ] as const) {
            for (const [kind, text] of Object.entries(texts ?? {})) {
                const name = `${area}${extra.length + 1}.xml`;
                const id = `rIdBand${extra.length + 1}`;
                rels.push([id, `${REL}${area}`, name]);
                extra.push({
                    name: `word/${name}`,
                    type: `${HEADER_TYPE}${area}+xml`,
                    xml: `${XML}<w:${root} ${NS}>${text!.startsWith('<w:') ? text : para(text!)}</w:${root}>`,
                    ...(parts.picture ? { rels: [pictureRel] } : {}),
                });
                refs += `<w:${area}Reference w:type="${kind}" r:id="${id}"/>`;
            }
        }
        return refs;
    };
    const setup = (s: Section): string => {
        const m = s.margin ?? 1440;
        return (
            `<w:sectPr>${bands(s)}${s.continuous ? '<w:type w:val="continuous"/>' : ''}` +
            (s.landscape
                ? '<w:pgSz w:w="15840" w:h="12240" w:orient="landscape"/>'
                : '<w:pgSz w:w="12240" w:h="15840"/>') +
            `<w:pgMar w:top="${m}" w:right="${m}" w:bottom="${m}" w:left="${m}" w:header="720" w:footer="720" w:gutter="0"/>` +
            `${s.more ?? ''}<w:cols ${s.columns ? `w:num="${s.columns}" ` : ''}w:space="720"/>` +
            `${s.titlePage ? '<w:titlePg/>' : ''}</w:sectPr>`
        );
    };
    let body = '';
    sections.forEach((s, i) => {
        const sect = setup(s);
        if (i === sections.length - 1) {
            body += s.body + sect;
            return;
        }
        /* The section's setup lives in its last paragraph. */
        const at = s.body.lastIndexOf('<w:p>');
        const [front, last] = [s.body.slice(0, at), s.body.slice(at + '<w:p>'.length)];
        body +=
            front +
            (last.startsWith('<w:pPr>')
                ? `<w:p>${last.replace('</w:pPr>', `${sect}</w:pPr>`)}`
                : `<w:p><w:pPr>${sect}</w:pPr>${last}`);
    });
    if (parts.footnotes) {
        rels.push(['rIdNotes', `${REL}footnotes`, 'footnotes.xml']);
        extra.push({
            name: 'word/footnotes.xml',
            type: `${HEADER_TYPE}footnotes+xml`,
            xml:
                `${XML}<w:footnotes ${NS}>` +
                '<w:footnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:footnote>' +
                '<w:footnote w:type="continuationSeparator" w:id="0"><w:p><w:r><w:continuationSeparator/></w:r></w:p></w:footnote>' +
                parts.footnotes
                    .map(
                        (text, i) =>
                            `<w:footnote w:id="${i + 1}"><w:p><w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:footnoteRef/></w:r>` +
                            `<w:r><w:t xml:space="preserve"> ${text}</w:t></w:r></w:p></w:footnote>`,
                    )
                    .join('') +
                '</w:footnotes>',
        });
    }
    if (parts.evenOdd) rels.push(['rIdSettings', `${REL}settings`, 'settings.xml']);
    if (parts.picture) rels.push(pictureRel);
    return docxPackage({
        body,
        docRels: rels,
        styles: STYLES,
        parts: extra,
        ...(parts.evenOdd
            ? { settings: `${XML}<w:settings ${NS}><w:evenAndOddHeaders/></w:settings>` }
            : {}),
        ...(parts.picture
            ? { media: [['word/media/image1.png', png(64, 32, parts.picture)] as [string, Uint8Array]] }
            : {}),
    });
}

/** Boots, opens `docx` through File > Open, the caret at its start. */
export async function start(page: Page, docx: Uint8Array): Promise<void> {
    await boot(page);
    await open(page, docx);
}

/** File > Open of `docx`, the caret at its start and the keys in the page. */
export async function open(page: Page, docx: Uint8Array): Promise<void> {
    await openFile(page, { name: 'book.docx', mimeType: DOCX_MIME, buffer: Buffer.from(docx) });
    await keys(page, 'Control+Home');
}

/* ---- hands --------------------------------------------------------------- */

/** Keys into the document. */
export async function keys(page: Page, ...names: string[]): Promise<void> {
    await page.locator(INPUT).focus();
    for (const name of names) await page.keyboard.press(name);
    await settle(page);
}

/** Letters into the document. */
export async function type(page: Page, text: string): Promise<void> {
    await page.locator(INPUT).focus();
    await page.keyboard.type(text);
    await settle(page);
}

/** Opens the ribbon menu `name` and presses the entry `item`. */
export async function choose(
    page: Page,
    tab: RibbonTab,
    name: string | RegExp,
    item: string | RegExp,
): Promise<void> {
    await openTab(page, tab);
    await page.getByRole('button', { name, exact: true }).first().click();
    const entry: Locator = page
        .getByRole('menu')
        .last()
        .locator('[role^="menuitem"]')
        .filter({ hasText: item })
        .first();
    await entry.click();
    await settle(page);
}

/* ---- what the document is ------------------------------------------------ */

/** The parts of a package that say what the document is, by name. */
export function partsOf(zip: Uint8Array): Record<string, string> {
    const buf = Buffer.from(zip);
    const eocd = buf.lastIndexOf(Buffer.from([0x50, 0x4b, 0x05, 0x06]));
    const out: Record<string, string> = {};
    let at = buf.readUInt32LE(eocd + 16);
    for (let n = buf.readUInt16LE(eocd + 10); n > 0; n--) {
        const [method, size] = [buf.readUInt16LE(at + 10), buf.readUInt32LE(at + 20)];
        const [name, extra, comment] = [28, 30, 32].map((o) => buf.readUInt16LE(at + o)) as [
            number,
            number,
            number,
        ];
        const local = buf.readUInt32LE(at + 42);
        const from = local + 30 + buf.readUInt16LE(local + 26) + buf.readUInt16LE(local + 28);
        const raw = buf.subarray(from, from + size);
        const data = method === 8 ? inflateRawSync(raw) : raw;
        const file = buf.toString('utf8', at + 46, at + 46 + name);
        out[file] = /\.(xml|rels)$/.test(file) ? data.toString('utf8') : `${data.length} bytes`;
        at += 46 + name + extra + comment;
    }
    return out;
}

const bytesOf = async (page: Page, cmd: unknown, reply: string): Promise<Buffer> => {
    const bytes = await page.evaluate(
        async ([cmd, reply]) => {
            const evt = await (window as any).__dispatch(cmd);
            if (evt.type !== reply) throw new Error(JSON.stringify(evt).slice(0, 300));
            return Array.from(evt.bytes as Uint8Array);
        },
        [cmd, reply] as const,
    );
    return Buffer.from(bytes);
};

/** The parts of the document as it would be saved now. */
export const parts = async (page: Page): Promise<Record<string, string>> =>
    partsOf(await bytesOf(page, { type: 'SAVE_DOCX' }, 'DOCUMENT_SAVED'));

export const documentXmlOf = async (page: Page): Promise<string> =>
    (await parts(page))['word/document.xml']!;

/** The cells of a part's first table, one line a row: `a | b`. */
export const cellsOf = (xml: string): string[] =>
    (/<w:tbl>.*?<\/w:tbl>/s.exec(xml)?.[0] ?? '')
        .split('</w:tr>')
        .slice(0, -1)
        .map((row) =>
            row
                .split('</w:tc>')
                .slice(0, -1)
                .map((cell) =>
                    [...cell.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map((t) => t[1]).join(''),
                )
                .join(' | '),
        );

/** What a reader takes out of a PDF: one string a page, its lines between
 *  `|`. */
export const pdfPages = (pdf: Buffer): string[] =>
    pdfPagePieces(pdf).map((pieces) =>
        pieces
            .join('')
            .split('\n')
            .filter((l) => l !== '')
            .join('|'),
    );

/** What stands on every page, header, footer and notes with it. */
export async function pages(page: Page): Promise<string[]> {
    await settle(page);
    return pdfPages(
        await bytesOf(page, { type: 'EXPORT_PDF', conformance: 'Plain' }, 'PDF_EXPORTED'),
    );
}

export interface Look {
    parts: Record<string, string>;
    pages: string[];
    pictures: string[];
}

/** The whole document, as a file and as pages. */
export async function look(page: Page): Promise<Look> {
    return {
        parts: await parts(page),
        pages: await pages(page),
        pictures: (await images(page)).map((i) => {
            const r = [i.rect.x, i.rect.y, i.rect.w, i.rect.h].map(Math.round);
            return `${r} ${i.width_emu}x${i.height_emu}`;
        }),
    };
}

/** `act` is ONE undo step: Ctrl+Z gives back exactly what was there, Ctrl+Y
 *  what `act` made. Answers the document behind it. */
export async function oneStep(
    page: Page,
    act: () => Promise<unknown>,
    what = 'the step',
): Promise<Look> {
    const before = await look(page);
    await act();
    await settle(page);
    const after = await look(page);
    expect(after, `${what} changes the document`).not.toEqual(before);
    await keys(page, 'Control+z');
    expect(await look(page), `${what}, undone`).toEqual(before);
    await keys(page, 'Control+y');
    expect(await look(page), `${what}, redone`).toEqual(after);
    return after;
}

/** File > Save, File > Open: the same pages, and saving what was only opened
 *  gives the same file. */
export async function sameAfterReopening(page: Page): Promise<Buffer> {
    const before = await look(page);
    const file = await saveFile(page);
    await open(page, file);
    const after = await look(page);
    expect(after.pages, 'the reopened pages').toEqual(before.pages);
    expect(partsOf(await saveFile(page)), 'saved without an edit').toEqual(partsOf(file));
    return file;
}

/** The caret: its page (from 0) and its place on it, CSS px. */
export async function caretAt(
    page: Page,
): Promise<{ page: number; x: number; y: number; h: number } | null> {
    await settle(page);
    return page.evaluate(() => {
        const el = document.querySelector<HTMLElement>('.editor-page .caret');
        if (!el) return null;
        return {
            page: Number(el.closest<HTMLElement>('.editor-page')!.dataset.pageIndex),
            x: parseFloat(el.style.left),
            y: parseFloat(el.style.top),
            h: parseFloat(el.style.height),
        };
    });
}

/** A click on page `n` (from 0) at `(x, y)` CSS px of the page. */
export async function clickPage(
    page: Page,
    n: number,
    x: number,
    y: number,
    how: { double?: boolean; right?: boolean } = {},
): Promise<void> {
    const card = page.locator(`.editor-page[data-page-index="${n}"]`);
    await card.scrollIntoViewIfNeeded();
    const box = (await card.boundingBox())!;
    const at = [box.x + x, box.y + y] as const;
    await page.mouse.click(...at, {
        clickCount: how.double ? 2 : 1,
        ...(how.right ? { button: 'right' as const } : {}),
    });
    await settle(page);
}
