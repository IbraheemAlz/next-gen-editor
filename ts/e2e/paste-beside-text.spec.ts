import { expect, test, type Page } from '@playwright/test';
import { copied, editorPage, pasteKeys, putOnClipboard, savedXml } from './helpers/clipboard';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { settle } from './helpers/editor';
import { outline, paragraphProps } from './helpers/outline';
import { decideAll, setTracking } from './helpers/review';
import { openDocx } from './helpers/tables';

/* Issues #1114, #373 and #1107 — a word pasted in front of a heading made
 * plain text of the heading: what was pasted decided how the whole line looks.
 * The look of a paragraph belongs to the end of it, which no paste touches. */

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>' +
        '<w:basedOn w:val="Normal"/><w:pPr><w:outlineLvl w:val="0"/></w:pPr>' +
        '<w:rPr><w:b/><w:sz w:val="40"/></w:rPr></w:style>',
);

const LINES: Array<[look: string, text: string]> = [
    ['<w:pStyle w:val="Heading1"/>', 'Report'],
    ['<w:jc w:val="center"/>', 'centred'],
    ['<w:bidi/>', 'مرحبا'],
    ['', ''],
    ['', 'the end'],
];

const DOCUMENT = documentXml(
    LINES.map(([look, text]) => {
        const mark = look === '<w:bidi/>' ? '<w:rtl/>' : '';
        const rpr = mark && `<w:rPr>${mark}</w:rPr>`;
        const run = text && `<w:r>${rpr}<w:t>${text}</w:t></w:r>`;
        return `<w:p><w:pPr>${look}${rpr}</w:pPr>${run}</w:p>`;
    }).join(''),
);

async function opened(page: Page): Promise<string> {
    await openDocx(page, 'look.docx', storedDocx(DOCUMENT, STYLES));
    await expect.poll(() => page.locator('.a11y-mirror').textContent()).toContain('the end');
    return savedXml(page);
}

/** The caret in front of the first letter of line `line`, by keyboard. */
async function goTo(page: Page, line: number): Promise<void> {
    await page.keyboard.press('Control+Home');
    for (let i = 0; i < line; i += 1) await page.keyboard.press('Control+ArrowDown');
    await settle(page);
}

const RED = '<p style="text-align:right"><span style="color:#c00000">new </span></p>';

test('a word pasted in front of a line leaves the line as it is', async ({ context }) => {
    test.setTimeout(90_000);
    const page = await editorPage(context);
    const before = await opened(page);
    for (const [line, [look, text]] of LINES.slice(0, 3).entries()) {
        await putOnClipboard(page, RED, 'new ');
        await goTo(page, line);
        await pasteKeys(page);
        const xml = await savedXml(page);
        const lines = outline(xml);
        expect(lines[line]!.replaceAll(' ', '')).toBe(`new${text}`);
        expect(lines).toHaveLength(LINES.length);
        expect(paragraphProps(xml, line)).toContain(look);
        expect(paragraphProps(xml, line)).not.toContain('<w:jc w:val="right"/>');
        /* The word brings its own colour, the text behind it gets none. */
        expect(xml).toMatch(/<w:color w:val="C00000"\/>/i);
        await page.keyboard.press('Control+z');
        await settle(page);
        expect(await savedXml(page)).toBe(before);
    }
    /* An empty line has no look to keep: it takes the one that comes. */
    await goTo(page, 3);
    await pasteKeys(page);
    expect(paragraphProps(await savedXml(page), 3)).toMatch(/<w:jc w:val="(right|end)"\/>/);
});

test('behind several pasted paragraphs the rest of the line keeps its look', async ({
    context,
}) => {
    test.setTimeout(90_000);
    const page = await editorPage(context);
    await opened(page);
    await putOnClipboard(page, '<p>one</p><p>two</p><p>three</p>', 'one\ntwo\nthree');
    await goTo(page, 0);
    for (let i = 0; i < 3; i += 1) await page.keyboard.press('ArrowRight');
    await pasteKeys(page);
    const xml = await savedXml(page);
    expect(outline(xml).slice(0, 3)).toEqual(['Repone', 'two', 'threeort']);
    for (const line of [0, 2]) expect(paragraphProps(xml, line)).toContain('Heading1');
    expect(paragraphProps(xml, 1)).not.toContain('Heading1');
});

test('Reject All takes the look of a paste back', async ({ context }) => {
    test.setTimeout(90_000);
    const page = await editorPage(context);
    /* The heading, copied with Ctrl+C. */
    await opened(page);
    await goTo(page, 0);
    await page.keyboard.press('Shift+End');
    await copied(page, () => page.keyboard.press('Control+c'));
    const before = await savedXml(page);

    await setTracking(page, true);
    await goTo(page, 3);
    await pasteKeys(page);
    const pasted = await savedXml(page);
    expect(outline(pasted)[3]).toContain('Report');
    expect(pasted).toContain('<w:ins ');
    await decideAll(page, 'Reject');
    await setTracking(page, false);
    expect(outline(await savedXml(page))).toEqual(outline(before));
    expect(paragraphProps(await savedXml(page), 3)).toBe(paragraphProps(before, 3));
});
