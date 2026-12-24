import { test, expect, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { REL, docxPackage, sectPr } from './helpers/picture-docx';
import { openFile } from './helpers/files';

/* Issue #730 — Word's default bullet is `lvlText` U+F0B7 in the `Symbol`
 * font; the editor ships no Symbol face, so every Word-authored bulleted
 * list opened with NO marker. The symbol-font code pages (Symbol,
 * Wingdings, Wingdings 2 / 3) now read as the Unicode characters they stand
 * for, for list markers, `<w:sym>` and runs set in the face — while the
 * stored text stays Word's private-use codes.
 *
 * Every document goes through the REAL File > Open input. The evidence is
 * the worker-side pixel read-back of the page surface (`probePagePixels`:
 * headless Chrome never composites the interactive canvas, CLAUDE.md) over
 * the marker's gutter, the a11y mirror, and a REAL Ctrl+A / Ctrl+C. A save
 * (a query) shows the part and the codes come back exactly as written. */

test.use({ viewport: { width: 1280, height: 900 } });

const W_NS = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"';
const XML_DECL = '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>';

/** Word's bullet level: `lvlText` in `font`, the stock 720 / 360 indents. */
function numberingXml(lvlText: string, font: string): string {
    return (
        `${XML_DECL}<w:numbering ${W_NS}><w:abstractNum w:abstractNumId="0">` +
        '<w:multiLevelType w:val="hybridMultilevel"/>' +
        '<w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="bullet"/>' +
        `<w:lvlText w:val="${lvlText}"/><w:lvlJc w:val="left"/>` +
        '<w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>' +
        `<w:rPr><w:rFonts w:ascii="${font}" w:hAnsi="${font}" w:hint="default"/></w:rPr></w:lvl>` +
        '</w:abstractNum><w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num></w:numbering>'
    );
}

const LIST_ITEM =
    '<w:p><w:pPr><w:pStyle w:val="ListParagraph"/><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/>' +
    '</w:numPr></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>';
/** The control: the same paragraph at the list's text indent (720 twips, no
 *  hanging) with no list, so its text starts where the list item's does and
 *  the gutter in front of it is empty. */
const PLAIN_ITEM = '<w:p><w:pPr><w:ind w:left="720"/></w:pPr><w:r><w:t>Item</w:t></w:r></w:p>';
/** A run set in Symbol whose text is the bullet's private-use code. */
const SYMBOL_RUN =
    '<w:p><w:r><w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol" w:hint="default"/></w:rPr>' +
    '<w:t>\uF0B7</w:t></w:r><w:r><w:t xml:space="preserve"> after the symbol run</w:t></w:r></w:p>';
/** A Wingdings `<w:sym>` (the small black square). */
const SYM_ELEMENT =
    '<w:p><w:r><w:sym w:font="Wingdings" w:char="F0A7"/></w:r>' +
    '<w:r><w:t xml:space="preserve"> after the sym</w:t></w:r></w:p>';

/** The page: A4, 1 in margins. `first` is the first paragraph (a list item
 *  or the control). */
function bulletDocx(first: string, numbering: string): Uint8Array {
    return docxPackage({
        body: first + SYMBOL_RUN + SYM_ELEMENT + sectPr(1440),
        docRels: [['rId1', `${REL}numbering`, 'numbering.xml']],
        numbering,
    });
}

/** File > Open, through the real input; waits for the first paragraph. */
async function openThroughFileMenu(page: Page, bytes: Uint8Array): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await openFile(page, {
        name: 'symbol-bullets.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(bytes),
    });
    await expect(page.locator('.a11y-mirror p').first()).toHaveText('Item', { timeout: 15_000 });
}

/** What the first line's marker gutter holds: from 4 pt right of the left
 *  margin to 2 pt before the text's own start (the list level's `w:left`
 *  720 twips = 36 pt), down the first 18 pt of the text area. Only a marker
 *  can put ink there. `ink` counts opaque non-white pixels; `filled` says
 *  whether the middle of the ink's bounding box is solid (a bullet disc, a
 *  small black square) rather than empty (the hollow stand-in square, the
 *  ring of an `o`). */
interface Gutter {
    ink: number;
    filled: boolean;
}

async function gutter(page: Page): Promise<Gutter> {
    const surfacePxPerPt = await page.evaluate(() => {
        const canvas = document.querySelector<HTMLCanvasElement>('canvas.editor-canvas')!;
        /* The surface is `clientWidth x devicePixelRatio` device px wide
           (EditorCanvas); the A4 page is 11906 twips = 595.3 pt. */
        return (canvas.clientWidth * window.devicePixelRatio) / (11906 / 20);
    });
    const points: Array<{ x: number; y: number }> = [];
    for (let y = Math.round(72 * surfacePxPerPt); y < Math.round(90 * surfacePxPerPt); y++) {
        for (let x = Math.round(76 * surfacePxPerPt); x < Math.round(106 * surfacePxPerPt); x++) {
            points.push({ x, y });
        }
    }
    const read = (pts: Array<{ x: number; y: number }>): Promise<Array<number[] | null>> =>
        page.evaluate((p) => (window as any).__engineClient.probePagePixels(0, p), pts);
    const inked = (p: number[] | null): boolean =>
        !!p && p[3] === 255 && (p[0]! < 240 || p[1]! < 240 || p[2]! < 240);
    const dark = (p: number[] | null): boolean =>
        !!p && p[3] === 255 && p[0]! < 130 && p[1]! < 130 && p[2]! < 130;
    let hits: Array<{ x: number; y: number }> = [];
    await expect
        .poll(
            async () => {
                const px = await read(points);
                hits = points.filter((_, i) => inked(px[i]!));
                return px.some((p) => p !== null);
            },
            { message: 'the page surface is readable', timeout: 15_000 },
        )
        .toBe(true);
    if (hits.length === 0) return { ink: 0, filled: false };
    const xs = hits.map((p) => p.x);
    const ys = hits.map((p) => p.y);
    const cx = Math.round((Math.min(...xs) + Math.max(...xs)) / 2);
    const cy = Math.round((Math.min(...ys) + Math.max(...ys)) / 2);
    const middle: Array<{ x: number; y: number }> = [];
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) middle.push({ x: cx + dx, y: cy + dy });
    const solid = (await read(middle)).filter((p) => dark(p)).length;
    return { ink: hits.length, filled: solid >= 6 };
}

/** The marker draws: the list's first line has ink in its gutter, which the
 *  same paragraph WITHOUT the list has not. `filled` tells the glyph apart
 *  from the visible stand-in (a hollow square) the page paints for a
 *  character no shipped face draws. */
const MARKERS: Array<[title: string, lvlText: string, font: string, filled: boolean]> = [
    ["Word's default bullet: U+F0B7 in Symbol is a solid bullet", '\uF0B7', 'Symbol', true],
    ['the Wingdings U+F0A7 is the small black square', '\uF0A7', 'Wingdings', true],
    ['Courier New "o" stays an `o` (an ordinary face is not read through a table)', 'o', 'Courier New', false],
];

test('the first line of a paragraph without a list has no ink in the marker gutter', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openThroughFileMenu(page, bulletDocx(PLAIN_ITEM, numberingXml('o', 'Courier New')));
    expect(await gutter(page)).toEqual({ ink: 0, filled: false });
});

for (const [title, lvlText, font, filled] of MARKERS) {
    test(`a list marker paints: ${title}`, async ({ page }) => {
        test.setTimeout(60_000);
        await boot(page);
        await openThroughFileMenu(page, bulletDocx(LIST_ITEM, numberingXml(lvlText, font)));
        /* A bullet is a few dozen opaque pixels at body size; an absent
           marker is exactly none. */
        const got = await gutter(page);
        expect(got.ink).toBeGreaterThan(8);
        expect(got.filled, 'a solid glyph, or the hollow stand-in').toBe(filled);
    });
}

/* Issue #763 - the boot faces have no Dingbats: the check mark is the hollow
 * stand-in until the symbols face the page asked for is there. */
test('a list marker paints: the Wingdings check mark U+F0FC is ✔, from the symbols face', async ({ page }) => {
    test.setTimeout(60_000);
    await boot(page);
    await openThroughFileMenu(page, bulletDocx(LIST_ITEM, numberingXml('\uF0FC', 'Wingdings')));
    /* Fetched (in time or not is no matter), then painted with. */
    await expect
        .poll(() => page.evaluate(() => (window as any).__fontRegistry.isLoaded('noto-symbols2')))
        .toBe(true);
    await page.evaluate(() => (window as any).__fontRegistry.settled());
    const check = await gutter(page);
    expect(check.ink).toBeGreaterThan(8);
    /* An unrelated character without a face still is the box: other ink. */
    await openThroughFileMenu(page, bulletDocx(LIST_ITEM, numberingXml('\u4E2D', 'Arial')));
    const box = await gutter(page);
    expect(box.filled).toBe(false);
    expect(box.ink).not.toBe(check.ink);
});

test('a Symbol run and a Wingdings <w:sym> read as their characters; the stored codes survive a save', async ({
    page,
    context,
}) => {
    test.setTimeout(60_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);
    await boot(page);
    const source = bulletDocx(LIST_ITEM, numberingXml('\uF0B7', 'Symbol'));
    await openThroughFileMenu(page, source);

    /* The a11y mirror: the list marker and the Symbol run are `•`, the
       Wingdings `<w:sym>` `▪`. */
    await expect(page.locator('.a11y-mirror .a11y-marker')).toHaveText('\u2022');
    const paragraphs = page.locator('.a11y-mirror p');
    await expect(paragraphs.nth(1)).toHaveText('\u2022 after the symbol run');
    await expect(paragraphs.nth(2)).toHaveText('\u25AA after the sym');

    /* A real Ctrl+A / Ctrl+C: the clipboard's plain text carries them too. */
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Control+C');
    await expect
        .poll(() => page.evaluate(() => navigator.clipboard.readText()), { timeout: 10_000 })
        .toContain('\u2022 after the symbol run');
    const copied = await page.evaluate(() => navigator.clipboard.readText());
    expect(copied).toContain('\u25AA after the sym');
    expect(copied).not.toContain('\uF0B7');
    expect(copied).not.toContain('\uF0A7');

    /* A save (a query) returns Word's codes: the numbering part is the
       exact bytes the document came with, the document part still holds the
       private-use text and the `<w:sym>` code, in their fonts. */
    const saved: number[] = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' });
        if (evt.type !== 'DOCUMENT_SAVED') throw new Error(JSON.stringify(evt));
        return Array.from(evt.bytes as Uint8Array);
    });
    const savedZip = new Uint8Array(saved);
    expect(readZipEntry(savedZip, 'word/numbering.xml')).toBe(readZipEntry(source, 'word/numbering.xml'));
    const documentXml = readZipEntry(savedZip, 'word/document.xml');
    expect(documentXml).toContain('<w:t>\uF0B7</w:t>');
    expect(documentXml).toContain('w:char="F0A7"');
    expect(documentXml).toContain('w:ascii="Symbol"');
    expect(documentXml).not.toContain('\u2022');
});
