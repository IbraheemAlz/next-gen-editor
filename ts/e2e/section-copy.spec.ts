/* Issue #1207 - text copied across a section break takes the break along: the
 * landscape page, the columns and the header of the copied part. With real keys,
 * between two tabs and within one document, from left to right and from right to
 * left, with review mode on, taken back, saved and opened again. */
import { expect, test, type BrowserContext, type Page } from '@playwright/test';
import { appendStoredEntry } from './zip-append';
import { bandBox, box, pageCard } from './helpers/bands';
import { copied } from './helpers/clipboard';
import { documentXml, storedDocx } from './helpers/docx';
import { boot, documentText, scrollViewportTo, settle, viewportScroll } from './helpers/editor';
import { crash } from './helpers/event-log';
import { saveFile } from './helpers/files';
import { decideAll, setTracking } from './helpers/review';
import { openDocx, p } from './helpers/tables';

type Size = [width: number, height: number];
const TALL: Size = [8000, 10000];
const WIDE: Size = [10000, 8000];
const SQUARE: Size = [9000, 9000];

const R_NS = 'http://schemas.openxmlformats.org/officeDocument/2006/relationships';
const RELS = 'http://schemas.openxmlformats.org/package/2006/relationships';

/** The end of a section with pages of `size` and the header `head`. */
const sect = ([w, h]: Size, head?: number, more = ''): string =>
    '<w:sectPr>' +
    (head === undefined ? '' : `<w:headerReference w:type="default" r:id="rIdH${head}"/>`) +
    `<w:pgSz w:w="${w}" w:h="${h}"/>` +
    '<w:pgMar w:top="1400" w:right="1000" w:bottom="1000" w:left="1000" ' +
    `w:header="600" w:footer="400" w:gutter="0"/>${more}</w:sectPr>`;

const line = (text: string, rtl: boolean, end = ''): string =>
    p(text, (rtl ? '<w:bidi/>' : '') + end).replaceAll('<w:r>', rtl ? '<w:r><w:rPr><w:rtl/></w:rPr>' : '<w:r>');

function withHeaders(body: string, heads: string[], rtl = false): Uint8Array {
    const rows = heads.map(
        (_, i) => `<Relationship Id="rIdH${i + 1}" Type="${R_NS}/header" Target="header${i + 1}.xml"/>`,
    );
    const documentRels = `<Relationships xmlns="${RELS}">${rows.join('')}</Relationships>`;
    const document = documentXml(body).replace('<w:document', `<w:document xmlns:r="${R_NS}"`);
    let zip = storedDocx(document, undefined, undefined, { documentRels });
    heads.forEach((text, i) => {
        const part = documentXml(line(text, rtl))
            .replace('<w:document', '<w:hdr')
            .replace('</w:document>', '</w:hdr>')
            .replace(/<\/?w:body>/g, '');
        zip = appendStoredEntry(zip, `word/header${i + 1}.xml`, new TextEncoder().encode(part));
    });
    return zip;
}

const COLUMNS = '<w:cols w:num="2" w:space="500"/>';

const from = withHeaders(
    line('A one', false, sect(TALL, 1)) +
        line('A two', false, sect(WIDE, 2, COLUMNS)) +
        line('A three', false) +
        sect(TALL),
    ['HEAD A1', 'HEAD A2'],
);
const into = withHeaders(
    line('B one', false) +
        line('B two two', false, sect(SQUARE, 1)) +
        line('B three', false) +
        sect(SQUARE),
    ['HEAD B'],
);

async function opened(context: BrowserContext, docx: Uint8Array, text: string): Promise<Page> {
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    const page = await context.newPage();
    await boot(page);
    await openDocx(page, 'sections.docx', docx);
    await expect(page.locator('.a11y-mirror')).toContainText(text);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+Home');
    await settle(page);
    return page;
}

/** Each page: its size in twips. */
async function pages(page: Page): Promise<string[]> {
    const count = await page.locator('.editor-page').count();
    const out: string[] = [];
    for (let i = 0; i < count; i += 1) {
        const card = await pageCard(page, i);
        const twips = (px: number): number => Math.round((px * 1440) / 96 / 100) * 100;
        out.push(`${twips(card.right - card.left)}x${twips(card.bottom - card.top)}`);
    }
    return out;
}

/** What all the headers of the document read, in no order. */
const headers = async (page: Page): Promise<string[]> =>
    [...new Set(await page.locator('.a11y-mirror [role="banner"]').allInnerTexts())].sort();

/** The header page `i` shows: a double-click on it, and all of it copied. */
async function headerOf(page: Page, i: number): Promise<string> {
    const at = await pageCard(page, i);
    const viewport = (await box(page, '.editor-viewport'))!;
    const { scrollTop } = await viewportScroll(page);
    await scrollViewportTo(page, scrollTop + at.top - viewport.top - 100);
    const card = await pageCard(page, i);
    await page.mouse.dblclick((card.left + card.right) / 2, card.top + 30);
    await bandBox(page, i, false);
    await press(page, 'Control+a');
    const copy = await copied(page, () => page.keyboard.press('Control+c'));
    await press(page, 'Escape');
    return String(copy['text/plain']).trim();
}

const press = async (page: Page, ...keys: string[]): Promise<void> => {
    for (const key of keys) await page.keyboard.press(key);
    await settle(page);
};

const BEFORE = ['9000x9000', '9000x9000'];
const PASTED = ['8000x10000', '10000x8000', '9000x9000', '9000x9000'];
const WORDS = 'B one\nB two A one\nA two\nA threetwo\nB three';

/** All of `from`, pasted into the second line of `into`. */
async function pastedInto(context: BrowserContext): Promise<Page> {
    const a = await opened(context, from, 'A three');
    expect(await pages(a)).toEqual(['8000x10000', '10000x8000', '8000x10000']);
    await press(a, 'Control+a');
    await copied(a, () => a.keyboard.press('Control+c'));
    const b = await opened(context, into, 'B three');
    expect(await pages(b)).toEqual(BEFORE);
    await press(b, 'ArrowDown', 'Home', ...Array<string>(6).fill('ArrowRight'));
    await press(b, 'Control+v');
    await expect.poll(() => pages(b)).toEqual(PASTED);
    return b;
}

test('a landscape page with its header goes into another document', async ({ context }) => {
    test.setTimeout(120_000);
    const b = await pastedInto(context);
    expect(await documentText(b)).toBe(WORDS);
    expect(await headers(b)).toEqual(['HEAD A1', 'HEAD A2', 'HEAD B']);

    /* One step back, one forward. */
    await press(b, 'Control+z');
    await expect.poll(() => pages(b)).toEqual(BEFORE);
    expect(await headers(b)).toEqual(['HEAD B']);
    await press(b, 'Control+y');
    await expect.poll(() => pages(b)).toEqual(PASTED);
});

test('it is there after a crash, and in the file', async ({ context }) => {
    test.setTimeout(180_000);
    const b = await pastedInto(context);
    await crash(b);
    await expect.poll(() => pages(b)).toEqual(PASTED);
    const file = await saveFile(b);
    const again = await opened(context, new Uint8Array(file), 'B three');
    expect(await pages(again)).toEqual(PASTED);
    expect(await documentText(again)).toBe(WORDS);
    expect(await headers(again)).toEqual(['HEAD A1', 'HEAD A2', 'HEAD B']);
    for (const [i, head] of ['HEAD A1', 'HEAD A2', 'HEAD B', 'HEAD B'].entries()) {
        expect(await headerOf(again, i), `page ${i + 1}`).toBe(head);
    }
});

test('cut and pasted back, and moved to the front', async ({ context }) => {
    test.setTimeout(60_000);
    const a = await opened(context, from, 'A three');
    const before = await pages(a);
    /* "A two" with the break behind it. */
    await press(a, 'ArrowDown', 'Home', 'Shift+ArrowDown');
    await copied(a, () => a.keyboard.press('Control+x'));
    await expect.poll(() => pages(a)).toEqual(['8000x10000', '8000x10000']);
    await press(a, 'Control+v');
    await expect.poll(() => pages(a)).toEqual(before);
    expect(await documentText(a)).toBe('A one\nA two\nA three');

    await press(a, 'Control+z', 'Control+Home', 'Control+v');
    await expect.poll(() => pages(a)).toEqual(['10000x8000', '8000x10000', '8000x10000']);
    expect(await documentText(a)).toBe('A two\nA one\nA three');
    expect(await headerOf(a, 0)).toBe('HEAD A2');
});

test('with review mode on it is recorded, and rejected it is gone', async ({ context }) => {
    test.setTimeout(60_000);
    const a = await opened(context, from, 'A three');
    await press(a, 'Control+a');
    await copied(a, () => a.keyboard.press('Control+c'));
    const b = await opened(context, into, 'B three');
    const before = await pages(b);
    await setTracking(b, true);
    await b.locator('textarea[data-nge-hidden-input]').focus();
    await press(b, 'Control+End', 'Control+v');
    await expect.poll(() => pages(b)).toHaveLength(4);
    await decideAll(b, 'Reject');
    await expect.poll(() => pages(b)).toEqual(before);
    expect(await documentText(b)).toBe('B one\nB two two\nB three');
    expect(await headers(b)).toEqual(['HEAD B']);
});

test('from right to left too', async ({ context }) => {
    test.setTimeout(60_000);
    const bidi = `${COLUMNS}<w:bidi/>`;
    const arabic = withHeaders(
        line('الباب الأول', true, sect(TALL, 1, '<w:bidi/>')) +
            line('جدول عريض', true, sect(WIDE, 2, bidi)) +
            line('الخاتمة', true) +
            sect(TALL, undefined, '<w:bidi/>'),
        ['رأس الأول', 'رأس العريض'],
        true,
    );
    const a = await opened(context, arabic, 'الخاتمة');
    await press(a, 'Control+a');
    await copied(a, () => a.keyboard.press('Control+c'));
    const b = await opened(context, into, 'B three');
    await press(b, 'Control+End', 'Enter', 'Control+v');
    await expect
        .poll(() => pages(b))
        .toEqual(['9000x9000', '8000x10000', '10000x8000', '9000x9000']);
    expect(await headers(b)).toEqual(['HEAD B', 'رأس الأول', 'رأس العريض']);
    expect(await documentText(b)).toContain('جدول عريض');
});
