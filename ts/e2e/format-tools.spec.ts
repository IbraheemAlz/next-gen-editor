import { test, expect, type Page } from '@playwright/test';
import { boot, burst, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx, stylesXml } from './helpers/docx';
import { pageCard } from './helpers/bands';
import { block, caretRectsAt, client, drag, inCell, openDocx, p, tbl, type Step } from './helpers/tables';

/* Issue #847 - Clear All Formatting, the Format Painter and Change Case,
 * through the toolbar, the keys and the mouse. The evidence is the saved
 * `word/document.xml`. `__dispatch` only looks up click positions (before
 * the act) and saves. */

const INPUT = 'textarea[data-nge-hidden-input]';

async function savedXml(page: Page): Promise<string> {
    await settle(page);
    const bytes = await page.evaluate(async () => {
        const evt = await (window as any).__dispatch({ type: 'SAVE_DOCX' });
        return Array.from(evt.bytes as Uint8Array);
    });
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

const run = (rpr: string, text: string): string =>
    `<w:r>${rpr && `<w:rPr>${rpr}</w:rPr>`}<w:t xml:space="preserve">${text}</w:t></w:r>`;

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
        '<w:pPr><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style>',
);

const BODY =
    '<w:p><w:pPr><w:pStyle w:val="Heading1"/><w:jc w:val="center"/></w:pPr>' +
    run('<w:i/>', 'Title ') +
    `<w:hyperlink w:anchor="_top">${run('<w:b/>', 'link')}</w:hyperlink></w:p>` +
    tbl(
        [3000, 3000],
        [
            [
                `<w:p><w:pPr><w:jc w:val="right"/></w:pPr>${run('<w:b/><w:sz w:val="36"/>', 'cell one')}</w:p>`,
                p('cell two'),
            ],
        ],
    ) +
    p('plain words here') +
    p('more plain text');

/** A heading with a link, a table, two plain paragraphs. */
const docx = (): Uint8Array => storedDocx(documentXml(BODY), STYLES);

const HEADING = block(0);
const CELL = inCell(block(1), 0, 0);
const PLAIN = block(2);
const MORE = block(3);

async function open(page: Page): Promise<void> {
    await boot(page);
    await openDocx(page, 'tools.docx', docx());
    await expect(page.locator('.a11y-mirror')).toContainText('more plain text');
}

/** The paragraph that holds `text`, as saved. */
const paragraph = (xml: string, text: string): string =>
    xml.match(/<w:p[ >](?:(?!<w:p[ >])[\s\S])*?<\/w:p>/g)!.find((x) => x.replace(/<[^>]*>/g, '').includes(text)) ?? '';

/** Client points at `offsets` of the paragraph at `steps` (moves the caret:
 *  look them up before the act). */
async function points(page: Page, steps: Step[], ...offsets: number[]) {
    const rects = await caretRectsAt(
        page,
        offsets.map((offset) => ({ steps, offset })),
    );
    return rects.map((r) => ({ x: r.x, y: r.y + r.h / 2 }));
}

const click = async (page: Page, at: { x: number; y: number }): Promise<void> => {
    const c = await client(page, at.x, at.y);
    await page.mouse.click(c.x, c.y);
    await settle(page);
};

const tool = (page: Page, name: string) => page.getByRole('button', { name, exact: true });

test('Clear All Formatting takes a heading and a table cell back to Normal, keeps the link', async ({
    page,
}) => {
    await open(page);
    const original = await savedXml(page);
    expect(original).toContain('<w:pStyle w:val="Heading1"/>');
    await page.locator(INPUT).focus();
    await page.keyboard.press('Control+KeyA');
    await tool(page, 'Clear all formatting').click();
    const cleared = await savedXml(page);
    expect(cleared).not.toMatch(/<w:(b|i|sz|jc)[ /]/);
    expect(cleared).not.toContain('Heading1');
    expect(cleared).toContain('<w:hyperlink w:anchor="_top">');
    expect(cleared).toContain('>cell one<');
    /* A paragraph that had nothing to clear is the same bytes. */
    expect(paragraph(cleared, 'plain words')).toBe(paragraph(original, 'plain words'));
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.press('Control+KeyZ');
    expect(await savedXml(page), 'one undo step').toBe(original);
});

test('part of a paragraph loses only its characters\' formatting', async ({ page }) => {
    await open(page);
    const [from, to] = await points(page, CELL, 0, 4);
    await drag(page, from!, to!);
    await tool(page, 'Clear all formatting').click();
    const cell = paragraph(await savedXml(page), 'cell one');
    expect(cell).toContain('<w:jc w:val="right"/>');
    expect(cell).toMatch(/<w:r><w:t[^>]*>cell<\/w:t><\/w:r>/);
    expect(cell).toMatch(/<w:b\/><w:sz w:val="36"\/><\/w:rPr><w:t[^>]*> one</);
});

test('the Format Painter paints the clicked word once', async ({ page }) => {
    await open(page);
    const [plain] = await points(page, PLAIN, 8);
    const [more] = await points(page, MORE, 7);
    const [from, to] = await points(page, CELL, 0, 4);
    await drag(page, from!, to!);
    const painter = tool(page, 'Format Painter');
    const cursor = () =>
        page.locator('.editor-canvas').first().evaluate((c) => getComputedStyle(c).cursor);
    expect(await cursor()).toBe('text');
    await painter.click();
    await expect(painter).toHaveAttribute('aria-pressed', 'true');
    expect(await cursor()).toContain('url(');
    await click(page, plain!);
    await expect(painter).toHaveAttribute('aria-pressed', 'false');
    expect(await cursor()).toBe('text');
    await click(page, more!);
    const xml = await savedXml(page);
    expect(paragraph(xml, 'plain words')).toMatch(
        /<w:t[^>]*>plain <\/w:t><\/w:r><w:r><w:rPr><w:b\/><w:sz w:val="36"\/>.*?<\/w:rPr><w:t[^>]*>words<\/w:t><\/w:r><w:r><w:t[^>]*> here</,
    );
    expect(paragraph(xml, 'more plain'), 'once').not.toContain('<w:b/>');
});

/* Word for the web and Google Docs, measured 2026-12-24. */
test('from a bare caret the Format Painter takes the paragraph along', async ({ page }) => {
    await open(page);
    const [plain] = await points(page, PLAIN, 8);
    const [source] = await points(page, CELL, 2);
    await click(page, source!);
    await tool(page, 'Format Painter').click();
    await click(page, plain!);
    const painted = paragraph(await savedXml(page), 'plain words');
    expect(painted, 'the paragraph').toContain('<w:jc w:val="right"/>');
    expect(painted, 'the clicked word alone').toMatch(
        /<w:t[^>]*>plain <\/w:t><\/w:r><w:r><w:rPr><w:b\/><w:sz w:val="36"\/>.*?<\/w:rPr><w:t[^>]*>words<\/w:t><\/w:r><w:r><w:t[^>]*> here</,
    );
});

test('a double click keeps the painter on until Escape', async ({
    page,
}) => {
    await open(page);
    /* The whole heading: its style and alignment are copied too. */
    const heading = (await points(page, HEADING, 2))[0]!;
    const plain = await points(page, PLAIN, 0, 11);
    const cellTwo = (await points(page, inCell(block(1), 0, 1), 2))[0]!;
    const more = (await points(page, MORE, 7))[0]!;
    const h = await client(page, heading.x, heading.y);
    await page.mouse.click(h.x, h.y, { clickCount: 3 });
    await settle(page);
    const painter = tool(page, 'Format Painter');
    await painter.dblclick();
    await expect(painter).toHaveAttribute('data-locked', 'true');

    await drag(page, plain[0]!, plain[1]!);
    await click(page, cellTwo);
    await expect(painter).toHaveAttribute('aria-pressed', 'true');
    let xml = await savedXml(page);
    expect(paragraph(xml, 'plain words')).toMatch(/<w:i\/>.*?<w:t[^>]*>plain words</);
    /* The clicked word, and the paragraph it stands in. */
    expect(paragraph(xml, 'cell two')).toMatch(
        /<w:jc w:val="center"\/><\/w:pPr><w:r><w:rPr><w:i\/><\/w:rPr><w:t[^>]*>cell<\/w:t><\/w:r><w:r><w:t[^>]*> two</,
    );

    await page.locator(INPUT).focus();
    await page.keyboard.press('Escape');
    await expect(painter).toHaveAttribute('aria-pressed', 'false');
    await click(page, more);
    xml = await savedXml(page);
    expect(paragraph(xml, 'more plain'), 'put down').not.toContain('<w:i/>');
});

test('the brush survives the double click that enters the header and paints there', async ({
    page,
}) => {
    await open(page);
    const [from, to] = await points(page, CELL, 0, 4);
    await drag(page, from!, to!);
    const painter = tool(page, 'Format Painter');
    await painter.click();
    const top = await pageCard(page, 0);
    await page.mouse.dblclick((top.left + top.right) / 2, top.top + 40);
    await expect(page.locator('.story-band').first()).toBeVisible();
    await expect(painter, 'not used up on the body').toHaveAttribute('aria-pressed', 'true');
    await page.keyboard.type('head');
    const bold = tool(page, 'Bold');
    await settle(page);
    await expect(bold).toHaveAttribute('aria-pressed', 'false');
    const caret = (await page.locator('.caret').first().boundingBox())!;
    await page.mouse.click(caret.x - 6, caret.y + caret.height / 2);
    await expect(painter).toHaveAttribute('aria-pressed', 'false');
    await expect(bold).toHaveAttribute('aria-pressed', 'true');
    expect(paragraph(await savedXml(page), 'Title')).not.toContain('w:val="36"');
});

test('Ctrl+Alt+C and Ctrl+Alt+V copy and paste a whole paragraph\'s formatting', async ({ page }) => {
    await open(page);
    const heading = (await points(page, HEADING, 2))[0]!;
    const plain = (await points(page, PLAIN, 3))[0]!;
    const at = await client(page, heading.x, heading.y);
    const to = await client(page, plain.x, plain.y);
    await page.mouse.click(at.x, at.y, { clickCount: 3 });
    await page.keyboard.press('Control+Alt+KeyC');
    const original = await savedXml(page);
    await page.mouse.click(to.x, to.y, { clickCount: 3 });
    await page.keyboard.press('Control+Alt+KeyV');
    const painted = paragraph(await savedXml(page), 'plain words');
    expect(painted).toContain('<w:pStyle w:val="Heading1"/>');
    expect(painted).toContain('<w:jc w:val="center"/>');
    expect(painted).toContain('<w:i/>');
    expect(painted).not.toContain('<w:hyperlink');
    await page.keyboard.press('Control+KeyZ');
    expect(await savedXml(page)).toBe(original);
});

test('Shift+F3 goes round and the menu sets a case', async ({ page }) => {
    await open(page);
    const at = (await points(page, PLAIN, 0))[0]!;
    await click(page, at);
    await page.keyboard.press('Shift+End');
    const shown = async (): Promise<string> =>
        paragraph(await savedXml(page), 'ords').replace(/<[^>]*>/g, '') ||
        paragraph(await savedXml(page), 'ORDS').replace(/<[^>]*>/g, '');
    const seen: string[] = [];
    for (let i = 0; i < 3; i++) {
        await page.keyboard.press('Shift+F3');
        seen.push(await shown());
    }
    /* A phrase, no sentence: each word gets its capital. */
    expect(seen).toEqual(['Plain Words Here', 'PLAIN WORDS HERE', 'plain words here']);
    for (const [item, text] of [
        ['Capitalize Each Word', 'Plain Words Here'],
        ['tOGGLE cASE', 'pLAIN wORDS hERE'],
        ['UPPERCASE', 'PLAIN WORDS HERE'],
        ['Sentence case.', 'Plain words here'],
        ['lowercase', 'plain words here'],
    ] as const) {
        await (await ribbonTool(page, 'Home', 'Change case')).click();
        await page.getByRole('menuitem', { name: item, exact: true }).click();
        expect(await shown()).toBe(text);
    }
    /* By keyboard: the menu opens on the trigger and Enter takes a row. */
    await (await ribbonTool(page, 'Home', 'Change case')).focus();
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Enter');
    expect(await shown()).toBe('PLAIN WORDS HERE');
});

/* The brush posts its paint behind the click's own command and the button its
 * copy behind the typing: nothing reads the lagging mirror. */
test('a paint right after the copy, and a caret move right after the paint, stay in order', async ({
    page,
}) => {
    await open(page);
    const [from] = await points(page, CELL, 2);
    const [to] = await points(page, MORE, 7);
    await points(page, PLAIN, 0);
    await settle(page);
    await burst(page, [
        { pointerdown: { x: from!.x, y: from!.y } },
        { pointerup: true },
        { click: 'button[aria-label="Format Painter"]' },
        { pointerdown: { x: to!.x, y: to!.y } },
        { pointerup: true },
        { key: 'Home', code: 'Home', ctrl: true },
        'X',
    ]);
    const xml = await savedXml(page);
    expect(paragraph(xml, 'more plain')).toMatch(
        /<w:b\/><w:sz w:val="36"\/>(?:(?!<w:t)[\s\S])*<w:t[^>]*>plain</,
    );
    expect(paragraph(xml, 'Title')).toMatch(/<w:t[^>]*>XTitle /);
    expect(paragraph(xml, 'Title')).not.toContain('<w:sz ');
});
