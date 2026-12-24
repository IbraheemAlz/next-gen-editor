import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, settle } from './helpers/editor';
import { readZipEntry } from './helpers/docx';
import { pixels } from './helpers/images';
import { packageMarkers, shownMarkers } from './helpers/lists';
import { REL, XML, docxPackage, sectPr } from './helpers/picture-docx';
import { openThroughFileMenu, saveThroughFileMenu } from './helpers/review';
import { block, caretRectAt, client, type Rect } from './helpers/tables';

/* Issues #885 / #886 — a list's number stands where Word puts it and looks as
 * Word shows it: the paragraph mark's formatting under the level's own, the
 * text behind it by `<w:suff>`, `<w:lvlJc>` and the level's indents. Made,
 * restyled, saved and opened again through the real UI; the number itself is
 * read off the page's pixels, its place off the caret in front of the text. */

const INPUT = 'textarea[data-nge-hidden-input]';

/** Device px per point. */
const scale = (page: Page): Promise<number> =>
    page.evaluate(() => ((window.devicePixelRatio || 1) * 96) / 72);

/** The caret in front of the text of top-level paragraph `i`. */
const textStart = (page: Page, i: number): Promise<Rect> => caretRectAt(page, block(i));

type Ink = 'none' | 'black' | 'red';

/** What is painted between the margin (72 pt) and paragraph `i`'s text. */
async function numberInk(page: Page, i: number): Promise<Ink> {
    const text = await textStart(page, i);
    const points = [];
    for (let x = 72 * (await scale(page)); x < text.x - 1; x += 1) {
        for (let y = 0; y < text.h; y += 1) points.push({ x, y: text.y + y });
    }
    /* The rest of a glyph's box is transparent. */
    const dark = (await pixels(page, points)).filter((p) => p && p[3] > 200 && p[1] < 110 && p[2] < 110);
    if (dark.length === 0) return 'none';
    return dark.every((p) => p && p[0] > 200) ? 'red' : 'black';
}

/** Selects the whole of paragraph `i`, its mark included. */
async function tripleClick(page: Page, i: number): Promise<void> {
    const text = await textStart(page, i);
    const at = await client(page, text.x + 6, text.y + text.h / 2);
    await page.mouse.click(at.x, at.y, { clickCount: 3 });
    await settle(page);
}

test('a list made and restyled here has the same numbers when it is opened again', async ({ page }) => {
    test.setTimeout(90_000);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    await openTab(page, 'Home');
    await page.getByRole('button', { name: 'Numbered list', exact: true }).click();
    await page.locator(INPUT).focus();
    await page.keyboard.type('one');
    await page.keyboard.press('Enter');
    await page.keyboard.type('two');
    await settle(page);
    const looks = async (n: number): Promise<Ink[]> => {
        const out: Ink[] = [];
        for (let i = 0; i < n; i++) out.push(await numberInk(page, i));
        return out;
    };
    expect(await looks(2)).toEqual(['black', 'black']);

    /* Only the text: Word leaves the number as it is. */
    const text = await textStart(page, 0);
    const inside = await client(page, text.x + 6, text.y + text.h / 2);
    const pick = async (hex: string): Promise<void> => {
        await page.getByRole('button', { name: 'Text colour' }).click();
        await page.getByRole('gridcell', { name: hex }).click();
        await settle(page);
    };
    await page.mouse.dblclick(inside.x, inside.y);
    await pick('#ff0000');
    expect(await looks(2)).toEqual(['black', 'black']);

    /* The whole item, its mark included: the number goes along. */
    await tripleClick(page, 1);
    await pick('#ff0000');
    expect(await looks(2)).toEqual(['black', 'red']);

    /* Enter hands the look on to the next item. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await page.keyboard.type('three');
    await settle(page);
    expect(await looks(3)).toEqual(['black', 'red', 'red']);
    const starts = [await textStart(page, 0), await textStart(page, 1), await textStart(page, 2)];

    const saved = await saveThroughFileMenu(page);
    expect(packageMarkers(saved)).toEqual([
        { text: 'one', marker: '1.' },
        { text: 'two', marker: '2.' },
        { text: 'three', marker: '3.' },
    ]);
    /* The look is the mark's: the list's definition says nothing of it. */
    expect(readZipEntry(saved, 'word/numbering.xml')).not.toContain('FF0000');

    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.press('Delete');
    await openThroughFileMenu(page, saved);
    await expect.poll(async () => (await shownMarkers(page)).map((l) => l.text)).toEqual(['one', 'two', 'three']);
    expect(await looks(3)).toEqual(['black', 'red', 'red']);
    expect([await textStart(page, 0), await textStart(page, 1), await textStart(page, 2)]).toEqual(starts);
});

test("a Word list keeps its numbers' places through an edit, a save and a reopen", async ({ page }) => {
    test.setTimeout(90_000);
    const definition = (id: number, body: string): string =>
        `<w:abstractNum w:abstractNumId="${id}"><w:multiLevelType w:val="singleLevel"/>` +
        `<w:lvl w:ilvl="0"><w:start w:val="1"/>${body}` +
        '<w:rPr><w:b/><w:color w:val="C00000"/></w:rPr></w:lvl></w:abstractNum>';
    const ind = '<w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr>';
    const level = (format: string, suffix: string, jc: string): string =>
        `<w:numFmt w:val="${format}"/>${suffix}<w:lvlText w:val="%1."/><w:lvlJc w:val="${jc}"/>${ind}`;
    const numbering =
        `${XML}<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">` +
        definition(0, level('decimal', '', 'left')) +
        definition(1, level('decimal', '<w:suff w:val="space"/>', 'left')) +
        definition(2, level('decimal', '<w:suff w:val="nothing"/>', 'left')) +
        definition(3, level('lowerRoman', '', 'right')) +
        [1, 2, 3, 4]
            .map((n) => `<w:num w:numId="${n}"><w:abstractNumId w:val="${n - 1}"/></w:num>`)
            .join('') +
        '</w:numbering>';
    const size = '<w:rPr><w:sz w:val="22"/></w:rPr>';
    const item = (num: number, text: string): string =>
        `<w:p><w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="${num}"/></w:numPr>${size}</w:pPr>` +
        `<w:r>${size}<w:t>${text}</w:t></w:r></w:p>`;
    const docx = docxPackage({
        body: [1, 2, 3, 4].map((n) => item(n, `list ${n}`)).join('') + sectPr(1440),
        docRels: [['rId1', `${REL}numbering`, 'numbering.xml']],
        numbering,
    });

    await boot(page);
    const pt = await scale(page);
    /** Where each text starts, in points from the page's text area. */
    const places = async (n: number): Promise<number[]> => {
        const out = [];
        for (let i = 0; i < n; i++) out.push((await textStart(page, i)).x / pt - 72);
        return out;
    };
    const open = async (bytes: Uint8Array, last: string): Promise<void> => {
        await openThroughFileMenu(page, Buffer.from(bytes));
        await expect(page.locator('.a11y-mirror')).toContainText(last, { timeout: 15_000 });
        await page.locator(INPUT).focus();
    };
    await open(docx, 'list 4');

    const [tab, space, nothing, right] = (await places(4)) as [number, number, number, number];
    /* A tab goes to the indent; a space and nothing stand behind the number,
       which starts at 18 pt; the end of a right-aligned one stands there. */
    expect(tab).toBeCloseTo(36, 0);
    expect(right).toBeCloseTo(36, 0);
    expect(nothing).toBeGreaterThan(22);
    expect(nothing).toBeLessThan(32);
    expect(space - nothing).toBeGreaterThan(1.5);
    expect(space - nothing).toBeLessThan(5);

    /* Enter in the second list: its next item stands alike. */
    await caretRectAt(page, block(1), 'list 2'.length);
    await page.keyboard.press('Enter');
    await page.keyboard.type('more');
    await settle(page);
    const edited = [tab, space, space, nothing, right];
    const close = (got: number[]): void =>
        got.forEach((x, i) => expect(x, `item ${i}`).toBeCloseTo(edited[i] as number, 0));
    close(await places(5));
    await expect
        .poll(async () => (await shownMarkers(page)).map((l) => l.marker))
        .toEqual(['1.', '1.', '2.', '1.', 'i.']);

    const saved = await saveThroughFileMenu(page);
    expect(readZipEntry(saved, 'word/numbering.xml')).toBe(numbering);
    await open(saved, 'more');
    close(await places(5));
});
