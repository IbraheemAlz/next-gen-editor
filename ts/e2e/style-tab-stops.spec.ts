import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { openFile, saveFile } from './helpers/files';
import { block, DOCX_MIME, openDocx } from './helpers/tables';

/* Issue #1073: the tab stops of a paragraph style (Word's "Header": centre and
 * right). The text stands at them, the ruler shows them, and an edit on the
 * ruler is saved as what the paragraph changes: `w:val="clear"` takes one of
 * the style's away. Every edit under test is a mouse gesture or a key. */

const INPUT = 'textarea[data-nge-hidden-input]';
const PAGE = '.editor-page[data-page-index="0"]';
const MARKER = '.nge-ruler__tab';
/** A4 with 1-inch margins, in points. */
const PAGE_PT = 595.3;
const MARGIN_PT = 72;
/** Word's stops on such a page, in points: 4513 and 9026 twips. */
const CENTER_PT = 225.65;
const RIGHT_PT = 451.3;
/** Liberation Sans' digits at 24 pt. */
const DIGIT_PT = 0.55615 * 24;

const HEADER_STYLE =
    '<w:docDefaults><w:rPrDefault><w:rPr>' +
    '<w:rFonts w:ascii="Liberation Sans" w:hAnsi="Liberation Sans"/><w:sz w:val="48"/>' +
    '</w:rPr></w:rPrDefault></w:docDefaults>' +
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Header"><w:name w:val="header"/>' +
    '<w:basedOn w:val="Normal"/><w:pPr><w:tabs><w:tab w:val="center" w:pos="4513"/>' +
    '<w:tab w:val="right" w:pos="9026"/></w:tabs></w:pPr></w:style>';

const BODY =
    '<w:p><w:pPr><w:pStyle w:val="Header"/></w:pPr><w:r><w:t>11</w:t><w:tab/><w:t>2222</w:t>' +
    '<w:tab/><w:t>333</w:t></w:r></w:p><w:p><w:r><w:t>Plain.</w:t></w:r></w:p>' +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" ' +
    'w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>';

const SOURCE = storedDocx(documentXml(BODY), stylesXml(HEADER_STYLE));

test.use({ viewport: { width: 1280, height: 1000 } });

/** Where the caret stands, in points from the left margin. */
async function caretAt(page: Page): Promise<number> {
    await settle(page);
    await expect(page.locator('.caret')).toHaveCount(1);
    const { x, width } = await page.evaluate((card) => {
        const c = document.querySelector('.caret')!.getBoundingClientRect();
        const p = document.querySelector(card)!.getBoundingClientRect();
        return { x: c.left - p.left, width: p.width };
    }, PAGE);
    return (x * PAGE_PT) / width - MARGIN_PT;
}

function near(got: number, pt: number, what: string): void {
    expect(Math.abs(got - pt), `${what}: ${got.toFixed(2)} pt, not ${pt}`).toBeLessThan(0.9);
}

/** The markers on the ruler: kind and place, in points from the margin. */
async function markers(page: Page): Promise<Array<[string, number]>> {
    await settle(page);
    const read = await page.evaluate((marker) => {
        const strip = document.querySelector('.nge-ruler__strip')!.getBoundingClientRect();
        return [...document.querySelectorAll(marker)].map((m) => {
            const r = m.getBoundingClientRect();
            const kind = m.getAttribute('title')!.split(' ')[0]!;
            return [kind, (r.left + r.width / 2 - strip.left) / strip.width] as [string, number];
        });
    }, MARKER);
    return read.map(([kind, at]) => [kind, at * PAGE_PT - MARGIN_PT]);
}

async function expectMarkers(page: Page, want: Array<[string, number]>): Promise<void> {
    await expect(page.locator(MARKER)).toHaveCount(want.length);
    const got = await markers(page);
    expect(got.map(([kind]) => kind)).toEqual(want.map(([kind]) => kind));
    /* A marker is placed on whole pixels and is drawn beside its line. */
    want.forEach(([, pt], i) => expect(Math.abs(got[i]![1] - pt)).toBeLessThan(6));
}

/** Drag marker `i` by `dx`, `dy` CSS px. */
async function dragMarker(page: Page, i: number, dx: number, dy: number): Promise<void> {
    const box = (await page.locator(MARKER).nth(i).boundingBox())!;
    const x = box.x + box.width / 2;
    const y = box.y + box.height / 2;
    await page.mouse.move(x, y);
    await page.mouse.down();
    await page.mouse.move(x + dx / 2, y + dy / 2, { steps: 4 });
    await page.mouse.move(x + dx, y + dy, { steps: 4 });
    await page.mouse.up();
    await settle(page);
}

const mainPart = (zip: Buffer): string => readZipEntry(zip, 'word/document.xml');

/** The document as it was opened, with `own` in the first paragraph. */
const withOwn = (own: string): string =>
    documentXml(BODY).replace('<w:pStyle w:val="Header"/>', `$&<w:tabs>${own}</w:tabs>`);

async function open(page: Page): Promise<void> {
    await boot(page);
    await openDocx(page, 'letterhead.docx', SOURCE);
    await expect(page.locator('.a11y-mirror p').last()).toContainText('Plain.');
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
}

test('#1073: a tab goes to the stops of the style, and the ruler shows them', async ({ page }) => {
    await open(page);
    await expectMarkers(page, [
        ['Center', CENTER_PT],
        ['Right', RIGHT_PT],
    ]);
    await page.keyboard.press('End');
    near(await caretAt(page), RIGHT_PT, 'the end of the line');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
    near(await caretAt(page), CENTER_PT + 2 * DIGIT_PT, 'the end of the middle');
    for (let i = 0; i < 4; i++) await page.keyboard.press('ArrowLeft');
    near(await caretAt(page), CENTER_PT - 2 * DIGIT_PT, 'its start');
    /* Typing there keeps it centred. */
    await page.keyboard.type('22');
    near(await caretAt(page), CENTER_PT - DIGIT_PT, 'behind two more digits');
    /* A paragraph without such a style has none. */
    await page.keyboard.press('ArrowDown');
    await expectMarkers(page, []);
});

test('#1073: a stop of the style taken off the ruler is saved as cleared, one undo brings it back', async ({
    page,
}) => {
    await open(page);
    await dragMarker(page, 1, 0, 90);
    await expectMarkers(page, [['Center', CENTER_PT]]);
    /* The text behind the second tab stands at an automatic stop now. */
    await page.keyboard.press('End');
    near(await caretAt(page), 288 + 3 * DIGIT_PT, 'the end of the line');
    const saved = await saveFile(page);
    expect(mainPart(saved)).toBe(withOwn('<w:tab w:val="clear" w:pos="9026"/>'));
    expect(readZipEntry(saved, 'word/styles.xml')).toBe(stylesXml(HEADER_STYLE));

    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+z');
    await expectMarkers(page, [
        ['Center', CENTER_PT],
        ['Right', RIGHT_PT],
    ]);
    expect(mainPart(await saveFile(page))).toBe(documentXml(BODY));

    /* The saved file opens as it was left. */
    await openFile(page, { name: 'again.docx', mimeType: DOCX_MIME, buffer: saved });
    await expectMarkers(page, [['Center', CENTER_PT]]);
});

test('#1073: a stop of the style dragged along the ruler takes the text with it', async ({
    page,
}) => {
    await open(page);
    /* 96 CSS px are an inch at 100 %. */
    const scale = (await page.locator('.nge-ruler__strip').boundingBox())!.width / PAGE_PT;
    await dragMarker(page, 0, -50 * scale, 0);
    const [moved, right] = await markers(page);
    expect(moved![0]).toBe('Center');
    expect(right![0]).toBe('Right');
    expect(Math.abs(moved![1] - (CENTER_PT - 50))).toBeLessThan(6);
    const xml = mainPart(await saveFile(page));
    const own = /<w:tabs><w:tab w:val="center" w:pos="(\d+)"\/><w:tab w:val="clear" w:pos="4513"\/><\/w:tabs>/;
    const at = Number(own.exec(xml)?.[1]) / 20;
    expect(xml.replace(own, ''), 'nothing else changed').toBe(documentXml(BODY));
    expect(Math.abs(at - (CENTER_PT - 50)), `${at} pt`).toBeLessThan(6);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    for (let i = 0; i < 3; i++) await page.keyboard.press('ArrowRight');
    near(await caretAt(page), at - 2 * DIGIT_PT, 'the middle text');
    /* A new paragraph behind it has the same stops. */
    await page.keyboard.press('End');
    await page.keyboard.press('Enter');
    await expectMarkers(page, [
        ['Center', at],
        ['Right', RIGHT_PT],
    ]);
    const first = await page.evaluate(async (steps) => {
        const at = { path: { steps }, offset: 0 };
        const range = { start: at, end: at };
        const evt = await (window as any).__dispatch({ type: 'SET_SELECTION', range, caret: at });
        return evt.tab_stops.length;
    }, block(0));
    expect(first).toBe(2);
});
