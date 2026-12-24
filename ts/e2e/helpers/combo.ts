import { expect, type Page } from '@playwright/test';
import { appendStoredEntry } from '../zip-append';
import { pageCard } from './bands';
import { readZipEntry } from './docx';
import { ribbonTool, settle } from './editor';
import { decideAll, setTracking } from './review';
import { openDocx } from './tables';

/* One feature inside another (`combo-text-*.spec.ts`): a list in a footnote, a
 * replace in a header, an Enter in a table cell with review mode on.
 *
 * Every combination is asked what a person expects without thinking of it:
 * Ctrl+Z goes back exactly one step and Ctrl+Y forward again; Reject All leaves
 * the document as it was, Accept All the one the same keys make without review
 * mode; the saved file, opened again, is the same document.
 *
 * They are asked of the FILE, not of the page: `describe` tells a saved package
 * line by line. Its reader is its own and shares nothing with the engine's. */

/* ---------- what a file says ---------- */

interface Element {
    name: string;
    attrs: Record<string, string>;
    children: Array<Element | string>;
}

const isElement = (child: Element | string): child is Element => typeof child !== 'string';

const plain = (xml: string): string =>
    xml
        .replace(/&lt;/g, '<')
        .replace(/&gt;/g, '>')
        .replace(/&quot;/g, '"')
        .replace(/&amp;/g, '&');

function parse(xml: string): Element {
    const root: Element = { name: '', attrs: {}, children: [] };
    const open = [root];
    for (const [token] of xml.matchAll(/<[^>]*>|[^<]+/g)) {
        const parent = open[open.length - 1]!;
        if (!token.startsWith('<')) {
            parent.children.push(plain(token));
        } else if (token.startsWith('</')) {
            open.pop();
        } else if (!token.startsWith('<?')) {
            const attrs: Record<string, string> = {};
            for (const [, name, value] of token.matchAll(/\s(?:\w+:)?(\w+)="([^"]*)"/g)) {
                attrs[name!] = plain(value!);
            }
            const element = { name: /^<(?:\w+:)?(\w+)/.exec(token)![1]!, attrs, children: [] };
            parent.children.push(element);
            if (!token.endsWith('/>')) open.push(element);
        }
    }
    return root;
}

const child = (of: Element | undefined, name: string): Element | undefined =>
    of?.children.filter(isElement).find((c) => c.name === name);

/** Who changed something and when, and the ids of the save: not what the
 *  document says. */
const NOT_SAID = /^(id|author|date|paraId|textId|rsid\w*)$/;

/** `<w:numPr><w:ilvl w:val="0"/><w:numId w:val="2"/></w:numPr>` is
 *  `numPr(ilvl=0 numId=2)`; `''` for properties that say nothing. */
function look(props: Element | undefined): string {
    const said = (e: Element): string => {
        const values = Object.entries(e.attrs)
            .filter(([name]) => !NOT_SAID.test(name))
            .map(([name, value]) => (name === 'val' ? value : `${name}:${value}`));
        const inner = look(e);
        return e.name + (values.length ? `=${values.join(',')}` : '') + (inner ? `(${inner})` : '');
    };
    return (props?.children ?? []).filter(isElement).map(said).join(' ');
}

/** What stands in a run besides its text. */
const IN_RUN: Record<string, (e: Element) => string> = {
    t: (e) => e.children.join(''),
    delText: (e) => e.children.join(''),
    instrText: (e) => e.children.join('').trim(),
    tab: () => '\t',
    br: (e) => (e.attrs.type ? `{${e.attrs.type} break}` : '{line break}'),
    fldChar: (e) => ({ begin: '{', separate: '|', end: '}' })[e.attrs.fldCharType!] ?? '?',
    footnoteReference: (e) => `{footnote ${e.attrs.id}}`,
    footnoteRef: () => '{number}',
    commentReference: () => '{comment}',
    drawing: () => '{drawing}',
    AlternateContent: () => '{text box}',
};

/** The inside of a paragraph: `"The quick "<b bCs>"fox"<>" jumps"`, a stretch of
 *  one look written once however many runs the file has for it. */
function inline(paragraph: Element, address: (id: string) => string): string {
    let out = '';
    let last: string | undefined;
    const walk = (parent: Element): void => {
        for (const e of parent.children.filter(isElement)) {
            if (e.name === 'r') {
                const as = look(child(e, 'rPr'));
                const text = e.children
                    .filter(isElement)
                    .map((c) => IN_RUN[c.name]?.(c) ?? '')
                    .join('');
                if (text === '') continue;
                if (as === last) out = out.slice(0, -1);
                else out += `${as || last !== undefined ? `<${as}>` : ''}"`;
                out += `${text}"`;
                last = as;
            } else if (/^(ins|del|hyperlink|sdt)$/.test(e.name)) {
                const to = e.name === 'hyperlink' ? `:${e.attrs.anchor ?? address(e.attrs.id!)}` : '';
                out += `[${e.name}${to} `;
                last = undefined;
                walk(e.name === 'sdt' ? child(e, 'sdtContent')! : e);
                out += ']';
                last = undefined;
            }
        }
    };
    walk(paragraph);
    return out;
}

function blocks(parent: Element, address: (id: string) => string, indent = ''): string[] {
    return parent.children.filter(isElement).flatMap((e): string[] => {
        if (e.name === 'p') {
            const as = look(child(e, 'pPr'));
            const boxes: Element[] = [];
            const find = (at: Element): void => {
                for (const c of at.children.filter(isElement)) {
                    if (c.name === 'txbxContent') boxes.push(c);
                    else if (c.name !== 'Fallback') find(c);
                }
            };
            find(e);
            return [
                `${indent}P${as && `(${as})`}: ${inline(e, address)}`.trimEnd(),
                ...boxes.flatMap((box) => [
                    `${indent}  BOX`,
                    ...blocks(box, address, `${indent}    `),
                ]),
            ];
        }
        if (e.name === 'tr') {
            const as = look(child(e, 'trPr'));
            return [`${indent}ROW${as && `(${as})`}`, ...blocks(e, address, `${indent}  `)];
        }
        if (e.name === 'tc') return [`${indent}CELL`, ...blocks(e, address, `${indent}  `)];
        /* The line and the notice between the text and its notes. */
        if (/note$/.test(e.name) && e.attrs.type) return [];
        return blocks(e, address, indent);
    });
}

/** The parts of a package a reader sees, line by line: the body, then what
 *  stands in its headers, footers and notes, each under its own name. */
export function describe(zip: Uint8Array): Record<string, string[]> {
    const names = [
        ...readZipEntry(zip, '[Content_Types].xml').matchAll(
            /PartName="\/word\/((?:header|footer|footnotes)\d*)\.xml"/g,
        ),
    ].map(([, name]) => name!);
    const out: Record<string, string[]> = {};
    for (const name of ['document', ...names.sort()]) {
        let rels = '';
        try {
            rels = readZipEntry(zip, `word/_rels/${name}.xml.rels`);
        } catch {
            /* A part without links has none. */
        }
        const address = (id: string): string => {
            const rel = [...rels.matchAll(/<Relationship\s[^>]*>/g)].find(([r]) =>
                r.includes(` Id="${id}"`),
            );
            return /\sTarget="([^"]*)"/.exec(rel?.[0] ?? '')?.[1] ?? id;
        };
        const lines = blocks(parse(readZipEntry(zip, `word/${name}.xml`)), address);
        if (lines.length > 0) out[name] = lines;
    }
    return out;
}

/** The package a save would write now. The request waits behind every key pressed
 *  so far, so no `settle` is needed; what the shell sends in its own time (a
 *  paste, the painter) an {@link Act} has to wait for itself. */
export async function savedPackage(page: Page): Promise<Uint8Array> {
    const base64 = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(`SAVE_DOCX -> ${evt.message}`);
        let text = '';
        for (const byte of evt.bytes as Uint8Array) text += String.fromCharCode(byte);
        return btoa(text);
    });
    return new Uint8Array(Buffer.from(base64, 'base64'));
}

/** {@link describe} of the document as it is now. */
export async function said(page: Page): Promise<Record<string, string[]>> {
    return describe(await savedPackage(page));
}

/* ---------- a document as Word writes one ---------- */

const NAMESPACES =
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' +
    'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"';
const HEAD = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';

const STYLES =
    `${HEAD}<w:styles ${NAMESPACES}><w:docDefaults><w:rPrDefault><w:rPr>` +
    '<w:rFonts w:ascii="Arial" w:hAnsi="Arial" w:eastAsia="Arial" w:cs="Arial"/>' +
    '<w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr>' +
    '<w:spacing w:after="160" w:line="278" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults>' +
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
    '<w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:spacing w:before="360" w:after="80"/>' +
    '<w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:color w:val="0F4761"/><w:sz w:val="40"/><w:szCs w:val="40"/></w:rPr></w:style>' +
    '<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/>' +
    '<w:qFormat/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>' +
    '<w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/>' +
    '<w:rPr><w:color w:val="467886"/><w:u w:val="single"/></w:rPr></w:style></w:styles>';

/** `numId` 1 has bullets, 2 counts 1. a. i. */
const NUMBERING = ((): string => {
    const levels = (format: (i: number) => [string, string]): string =>
        [0, 1, 2, 3, 4, 5, 6, 7, 8]
            .map((i) => {
                const [fmt, text] = format(i);
                return (
                    `<w:lvl w:ilvl="${i}"><w:start w:val="1"/><w:numFmt w:val="${fmt}"/><w:lvlText w:val="${text}"/>` +
                    `<w:lvlJc w:val="left"/><w:pPr><w:ind w:left="${720 * (i + 1)}" w:hanging="360"/></w:pPr></w:lvl>`
                );
            })
            .join('');
    const counted = ['decimal', 'lowerLetter', 'lowerRoman'];
    return (
        `${HEAD}<w:numbering ${NAMESPACES}>` +
        `<w:abstractNum w:abstractNumId="0"><w:multiLevelType w:val="hybridMultilevel"/>${levels(() => ['bullet', '•'])}</w:abstractNum>` +
        `<w:abstractNum w:abstractNumId="1"><w:multiLevelType w:val="hybridMultilevel"/>${levels((i) => [counted[i % 3]!, `%${i + 1}.`])}</w:abstractNum>` +
        '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num><w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num></w:numbering>'
    );
})();

/** A run of `text` with the look `rpr`. */
export const run = (text: string, rpr = ''): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;

/** A paragraph of `inner` (runs, or plain text) with the properties `ppr`. */
export const para = (inner: string, ppr = ''): string =>
    `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}${inner === '' || inner.startsWith('<') ? inner : run(inner)}</w:p>`;

export const heading = (text: string): string => para(text, '<w:pStyle w:val="Heading1"/>');

export const item = (inner: string, level = 0, num = 2): string =>
    para(
        inner,
        `<w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="${level}"/><w:numId w:val="${num}"/></w:numPr>`,
    );

/** A right-to-left paragraph, its mark included, as Word writes one. */
export const arabic = (text: string): string =>
    para(text === '' ? '' : run(text, '<w:rtl/>'), '<w:bidi/><w:rPr><w:rtl/></w:rPr>');

/** The link of {@link wordDocx}, to `https://example.com/`. */
export const link = (text: string): string =>
    `<w:hyperlink r:id="rIdLink">${run(text, '<w:rStyle w:val="Hyperlink"/>')}</w:hyperlink>`;

/** A field that shows `result`. */
export const field = (code: string, result: string): string =>
    '<w:r><w:fldChar w:fldCharType="begin"/></w:r>' +
    `<w:r><w:instrText xml:space="preserve"> ${code} </w:instrText></w:r>` +
    `<w:r><w:fldChar w:fldCharType="separate"/></w:r>${run(result)}` +
    '<w:r><w:fldChar w:fldCharType="end"/></w:r>';

/** A form field for text that still shows its prompt. */
export const formField = (prompt: string): string =>
    '<w:sdt><w:sdtPr><w:alias w:val="Name"/><w:id w:val="7"/><w:showingPlcHdr/><w:text/></w:sdtPr>' +
    `<w:sdtContent>${run(prompt, '<w:color w:val="666666"/>')}</w:sdtContent></w:sdt>`;

/** A package with Word's usual styles and lists around `body`; `lists` may
 *  change the lists. */
export function wordDocx(
    body: string,
    lists: (numbering: string) => string = (numbering) => numbering,
): Uint8Array {
    const office = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
    const relationships = (inner: string): string =>
        `${HEAD}<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">${inner}</Relationships>`;
    const type = (part: string, of: string): string =>
        `<Override PartName="/word/${part}.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.${of}+xml"/>`;
    const empty = Buffer.alloc(22);
    empty.writeUInt32LE(0x06054b50, 0);
    return (
        [
            [
                '[Content_Types].xml',
                `${HEAD}<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">` +
                    '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
                    '<Default Extension="xml" ContentType="application/xml"/>' +
                    `${type('document', 'document.main')}${type('styles', 'styles')}${type('numbering', 'numbering')}</Types>`,
            ],
            [
                '_rels/.rels',
                relationships(
                    `<Relationship Id="rId1" Type="${office}/officeDocument" Target="word/document.xml"/>`,
                ),
            ],
            [
                'word/document.xml',
                `${HEAD}<w:document ${NAMESPACES}><w:body>${body}<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>` +
                    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="708" w:footer="708" w:gutter="0"/>' +
                    '</w:sectPr></w:body></w:document>',
            ],
            [
                'word/_rels/document.xml.rels',
                relationships(
                    `<Relationship Id="rIdStyles" Type="${office}/styles" Target="styles.xml"/>` +
                        `<Relationship Id="rIdLists" Type="${office}/numbering" Target="numbering.xml"/>` +
                        `<Relationship Id="rIdLink" Type="${office}/hyperlink" Target="https://example.com/" TargetMode="External"/>`,
                ),
            ],
            ['word/styles.xml', STYLES],
            ['word/numbering.xml', lists(NUMBERING)],
        ] as const
    ).reduce(
        (zip, [name, xml]) => appendStoredEntry(zip, name, new TextEncoder().encode(xml)),
        new Uint8Array(empty) as Uint8Array,
    );
}

/* ---------- where it happens ---------- */

export interface Place {
    name: string;
    /** Opens a document and puts the caret into the empty place. */
    enter: (page: Page) => Promise<void>;
    /** The lines of the place alone, without their indentation. */
    lines: (all: Record<string, string[]>) => string[];
}

/** Opens `body`, the caret at its start. */
export async function openBody(
    page: Page,
    body: string,
    lists?: (numbering: string) => string,
): Promise<void> {
    await openDocx(page, 'combo.docx', wordDocx(body, lists));
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
}

/** The caret goes down into the second block. */
async function openBetween(page: Page, place: string): Promise<void> {
    await openBody(page, para('Before') + place + para('After'));
    await page.keyboard.press('ArrowDown');
    await settle(page);
}

/** A table of one row: `inner` and a cell beside it. */
export const table = (inner: string): string =>
    '<w:tbl><w:tblPr><w:tblW w:w="0" w:type="auto"/></w:tblPr>' +
    '<w:tblGrid><w:gridCol w:w="4508"/><w:gridCol w:w="4508"/></w:tblGrid><w:tr>' +
    [inner, para('beside')]
        .map((c) => `<w:tc><w:tcPr><w:tcW w:w="4508" w:type="dxa"/></w:tcPr>${c}</w:tc>`)
        .join('') +
    '</w:tr></w:tbl>';

/** What is indented under the first line that is `head`. */
function under(lines: string[], head: string): string[] {
    const indent = (line: string): number => /^ */.exec(line)![0].length;
    const from = lines.findIndex((l) => l.trim() === head);
    if (from < 0) return [];
    const rest = lines.slice(from + 1);
    const to = rest.findIndex((l) => indent(l) <= indent(lines[from]!));
    return rest.slice(0, to < 0 ? undefined : to).map((l) => l.trim());
}

/** The body, between two paragraphs, in the empty `paragraph`. */
export const inBody = (name: string, paragraph = para('')): Place => ({
    name,
    enter: (page) => openBetween(page, paragraph),
    lines: (all) => all.document!.slice(1, -1),
});

/** The first cell of a table, in the empty `paragraph`. */
export const inCell = (name: string, paragraph = para('')): Place => ({
    name,
    enter: (page) => openBetween(page, table(paragraph)),
    lines: (all) => under(all.document!, 'CELL'),
});

export const HEADER: Place = {
    name: 'the header',
    enter: async (page) => {
        await openBetween(page, para(''));
        const card = await pageCard(page, 0);
        await page.mouse.dblclick((card.left + card.right) / 2, card.top + 40);
        await expect(page.locator('.story-band')).toHaveCount(1);
        await settle(page);
    },
    lines: (all) => all.header1 ?? [],
};

export const FOOTNOTE: Place = {
    name: 'a footnote',
    enter: async (page) => {
        await openBetween(page, para(''));
        await (await ribbonTool(page, 'References', 'Insert footnote')).click();
        await settle(page);
    },
    /* A note opens with its number and a space, which nobody typed. */
    lines: (all) =>
        (all.footnotes ?? []).map((l) =>
            l.replace(/<[^>]*>"\{number\}"(?:<>)?(<[^>]+>)?" /, '$1"'),
        ),
};

export const TEXT_BOX: Place = {
    name: 'a text box',
    enter: async (page) => {
        await openBetween(page, para(''));
        await (await ribbonTool(page, 'Insert', 'Insert text box')).click();
        await settle(page);
    },
    lines: (all) => under(all.document!, 'BOX'),
};

/* ---------- what is asked of every combination ---------- */

/** One thing the user does, and how many undo steps it takes. */
export interface Act {
    what: string;
    do: (page: Page) => Promise<unknown>;
    steps?: number;
}

/** Keys, one after the other; what starts with a quote is typed. */
export const keys = (...keys: string[]) => async (page: Page): Promise<void> => {
    for (const key of keys) {
        if (key.startsWith('"')) await page.keyboard.type(key.slice(1));
        else await page.keyboard.press(key);
    }
};

const pressTimes = async (page: Page, key: string, times: number): Promise<void> => {
    for (let i = 0; i < times; i++) await page.keyboard.press(key);
};

/** Does `acts`, takes them back one by one with Ctrl+Z and does them again with
 *  Ctrl+Y: every stop on the way is the document as it was there, and in the end
 *  the caret (or the selection) stands where one typed on the first time.
 *  Answers what the document says. */
export async function thereAndBack(page: Page, acts: Act[]): Promise<Record<string, string[]>> {
    const stops = [await said(page)];
    for (const act of acts) {
        await act.do(page);
        stops.push(await said(page));
        expect(stops.at(-1), `${act.what}: the document changes`).not.toEqual(stops.at(-2));
    }
    const at = await selected(page);
    for (let i = acts.length - 1; i >= 0; i--) {
        await pressTimes(page, 'Control+z', acts[i]!.steps ?? 1);
        expect(await said(page), `Ctrl+Z takes back: ${acts[i]!.what}`).toEqual(stops[i]);
    }
    for (let i = 0; i < acts.length; i++) {
        await pressTimes(page, 'Control+y', acts[i]!.steps ?? 1);
        expect(await said(page), `Ctrl+Y does again: ${acts[i]!.what}`).toEqual(stops[i + 1]);
    }
    expect(await selected(page), 'the caret is where it was').toEqual(at);
    return stops.at(-1)!;
}

/** Where the caret or the selection is, as the engine says it. */
const selected = (page: Page): Promise<unknown> =>
    page.evaluate(
        async () =>
            (await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' })).range,
    );

/** The document as it is now, saved and opened: the same one. */
export async function reopens(page: Page): Promise<void> {
    const zip = await savedPackage(page);
    await openDocx(page, 'saved.docx', zip);
    expect(await said(page), 'the saved file says the same').toEqual(describe(zip));
}

/** All of it, for `acts` in the document `enter` opens: without review mode,
 *  then with it, where the changes are saved, rejected and accepted. Answers
 *  what the document says without review mode. */
export async function everyWay(
    page: Page,
    enter: (page: Page) => Promise<void>,
    acts: Act[],
): Promise<Record<string, string[]>> {
    await enter(page);
    const after = await thereAndBack(page, acts);
    await reopens(page);

    await enter(page);
    await setTracking(page, true);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    const before = await said(page);
    await thereAndBack(page, acts);
    await reopens(page);
    await decideAll(page, 'Reject');
    expect(await said(page), 'Reject All leaves the document as it was').toEqual(before);
    await page.keyboard.press('Control+z');
    await decideAll(page, 'Accept');
    expect(await said(page), 'Accept All leaves what the keys make without review mode').toEqual(
        after,
    );
    return after;
}
