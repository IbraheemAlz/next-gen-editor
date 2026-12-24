import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { storedDocx } from './helpers/docx';
import { openFile } from './helpers/files';
import { outline, savedXml } from './helpers/outline';
import { decide, reviewRows } from './helpers/review';

/* What an equation does on the page with the text it is in: it takes the size
 * and the colour set over both (issue #1027), goes over several lines when it
 * is too wide for one, and a change Word recorded in it is one row of the
 * review pane (issue #899). */

const INPUT = 'textarea[data-nge-hidden-input]';
const math = (page: Page): Locator => page.locator('.a11y-mirror [role="math"]');
const frame = (page: Page): Locator => page.locator('.nge-equation-frame');

async function start(page: Page): Promise<void> {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Backspace');
    await settle(page);
}

const box = async (page: Page, what: Locator) => {
    await settle(page);
    return (await what.boundingBox())!;
};

/** The sizes the equation of the file is written in, half points. */
const sizes = (xml: string): string[] => {
    const formula = /<m:oMath[ >].*<\/m:oMath>/s.exec(xml)?.[0] ?? '';
    return [...new Set([...formula.matchAll(/<w:sz w:val="(\d+)"\/>/g)].map((m) => m[1]!))];
};

test.use({ viewport: { width: 1500, height: 1000 } });

test('a font size chosen for the text is the equation’s too, and one Undo takes it back', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.type('Let ');
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('x^2 +1');
    await page.waitForFunction(() => (window as any).__fontRegistry.isLoaded('dejavu-math'));
    const before = await box(page, frame(page));
    await page.keyboard.press('Escape');
    const typed = sizes(await savedXml(page));
    await page.keyboard.press('ControlOrMeta+a');
    const size = page.getByLabel('Font size (pt)');
    await size.fill(String(2 * Number(await size.inputValue())));
    await size.press('Enter');
    await settle(page);
    const doubled = sizes(await savedXml(page));
    expect(doubled).toHaveLength(1);
    expect(doubled).not.toEqual(typed);

    /* Into the formula from behind it: its frame has grown with it. */
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('ArrowLeft');
    const after = await box(page, frame(page));
    expect(after.height / before.height).toBeCloseTo(2, 0);
    expect(after.width / before.width).toBeCloseTo(2, 0);
    /* What is typed into it now is as large as the rest. */
    await page.keyboard.type('7');
    await settle(page);
    await expect(math(page)).toHaveAttribute('aria-label', 'x^2+17');
    expect(sizes(await savedXml(page))).toEqual(doubled);

    await page.keyboard.press('ControlOrMeta+z');
    await page.keyboard.press('ControlOrMeta+z');
    await settle(page);
    expect(sizes(await savedXml(page))).toEqual(typed);
});

test('an equation too wide for the column goes over lines the arrow keys walk through', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.press('Alt+Equal');
    await page.keyboard.type('y=1');
    const one = await box(page, frame(page));
    await page.keyboard.type('+abcdefghij'.repeat(12));
    await settle(page);
    await expect(math(page)).toHaveAttribute('aria-label', `y=1${'+abcdefghij'.repeat(12)}`);
    const all = await box(page, frame(page));
    const paper = await box(page, page.locator('.editor-page').first());
    expect(all.height).toBeGreaterThan(1.8 * one.height);
    expect(all.x + all.width).toBeLessThan(paper.x + paper.width - 50);

    const caret = () => box(page, page.locator('.caret'));
    const last = await caret();
    await page.keyboard.press('ArrowUp');
    const above = await caret();
    expect(above.y).toBeLessThan(last.y - one.height / 2);
    expect(Math.abs(above.x - last.x)).toBeLessThan(20);
    await page.keyboard.press('ArrowDown');
    expect(Math.abs((await caret()).y - last.y)).toBeLessThan(1);
    await expect(frame(page)).toHaveCount(1);
});

const RUN = (text: string): string =>
    `<m:r><w:rPr><w:rFonts w:ascii="Cambria Math" w:hAnsi="Cambria Math"/></w:rPr><m:t>${text}</m:t></m:r>`;
const WHO = 'w:author="Mona" w:date="2026-05-04T10:00:00Z"';
const MARK = (tag: string, id: number, text: string): string =>
    `<${tag} w:id="${id}" ${WHO}>${RUN(text)}</${tag}>`;
const LINE = (text: string, formula: string): string =>
    `<w:p><w:r><w:t xml:space="preserve">${text} </w:t></w:r><m:oMath>${formula}</m:oMath></w:p>`;
const RECORDED =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document ' +
    'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" ' +
    'xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><w:body>' +
    LINE('new', `${MARK('w:ins', 1, 'a=')}<m:sSup><m:e>${MARK('w:ins', 2, 'b')}</m:e><m:sup>${MARK('w:ins', 3, '2')}</m:sup></m:sSup>`) +
    LINE('old', MARK('w:del', 4, 'c+d')) +
    '<w:sectPr><w:pgSz w:w="11906" w:h="16838"/>' +
    '<w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440"/></w:sectPr>' +
    '</w:body></w:document>';

test('an equation Word recorded as inserted or deleted is one change to decide', async ({
    page,
}) => {
    await boot(page);
    await page.locator('.nge-fm__trigger').click();
    await openFile(page, {
        name: 'recorded.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(storedDocx(RECORDED)),
    });
    await expect(math(page)).toHaveCount(2, { timeout: 15_000 });
    await expect(reviewRows(page)).toHaveCount(2);

    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(1);
    await expect(math(page)).toHaveCount(1);
    await expect(math(page)).toHaveAttribute('aria-label', 'c+d');
    await decide(reviewRows(page).first(), 'Reject');
    await expect(reviewRows(page)).toHaveCount(0);
    await settle(page);
    const xml = await savedXml(page);
    expect(outline(xml)).toEqual(['new ', 'old [equation]']);
    expect(xml).not.toMatch(/<w:(ins|del) /);
    expect(xml).toContain('<m:t>c+d</m:t>');
});
