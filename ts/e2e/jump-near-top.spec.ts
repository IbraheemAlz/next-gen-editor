/* Issue #1092, point 7 — a jump to a place in the document brings it near the
 * top of the view, as in Word for the web (measured 2026-12-24: its line stands
 * 110 to 115 px under the upper edge, also when it was in view already): a line
 * of the table of contents, a heading of the navigation pane, a cross-reference,
 * a link and its card, a bookmark. Typing, the arrow keys and Find keep the
 * smallest scroll. Real mouse and keys. */
import { test, expect, type Page } from '@playwright/test';
import { boot, ribbonTool, scrollViewportTo, settle, viewAtRest, viewportScroll } from './helpers/editor';
import { documentXml, storedDocx, stylesXml } from './helpers/docx';
import { block, caretRectAt, client, openDocx, p } from './helpers/tables';

test.use({ viewport: { width: 1280, height: 1000 } });
/* A document of 40 pages, and many jumps in it. */
test.describe.configure({ timeout: 90_000 });

const STYLES = stylesXml(
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
        '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/>' +
        '<w:pPr><w:outlineLvl w:val="0"/></w:pPr></w:style>',
);

interface Words {
    contents: string;
    chapter: string;
    see: string;
    text: string;
    annex: string;
    back: string;
    /** What the paragraphs say of themselves. */
    ppr: string;
}
const ENGLISH: Words = {
    contents: 'Contents',
    chapter: 'Chapter',
    see: 'See ',
    text: 'This line belongs to chapter',
    annex: 'Annex',
    back: 'Back to the contents',
    ppr: '',
};
const ARABIC: Words = {
    contents: 'المحتويات',
    chapter: 'الفصل',
    see: 'راجع ',
    text: 'هذا السطر من الفصل',
    annex: 'ملحق',
    back: 'العودة إلى المحتويات',
    ppr: '<w:bidi/>',
};

const CHAPTERS = 100;
/** The lines of the table of contents, one for every tenth chapter. */
const LISTED = [10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
/** The paragraph with the cross-reference, behind the table of contents. */
const REFERENCE = 1 + LISTED.length;
/** The lines above the heading "Annex" on the last page. */
const ABOVE_ANNEX = 30;
/** The last paragraph, right behind it: a link to the top. */
const BACK = REFERENCE + CHAPTERS * 14 + ABOVE_ANNEX + 2;

const run = (text: string): string => `<w:r><w:t xml:space="preserve">${text}</w:t></w:r>`;
const mark = (kind: string): string => `<w:r><w:fldChar w:fldCharType="${kind}"/></w:r>`;
const code = (text: string): string =>
    `<w:r><w:instrText xml:space="preserve"> ${text} </w:instrText></w:r>`;

/** Contents, a cross-reference, a hundred chapters of 14 paragraphs each, an
 *  annex at the lower end of the last page and a link back to the top. */
function report(words: Words): Uint8Array {
    const line = (inner: string, ppr = words.ppr) =>
        `<w:p>${ppr && `<w:pPr>${ppr}</w:pPr>`}${inner}</w:p>`;
    const listed = LISTED.map((n, i) =>
        line(
            (i === 0 ? mark('begin') + code('TOC \\o "1-1" \\h') + mark('separate') : '') +
                `<w:hyperlink w:anchor="c${n}">${run(`${words.chapter} ${n}`)}</w:hyperlink>` +
                (i === LISTED.length - 1 ? mark('end') : ''),
        ),
    );
    const chapters = Array.from({ length: CHAPTERS }, (_, i) => {
        const n = i + 1;
        const heading =
            `<w:bookmarkStart w:id="${n}" w:name="c${n}"/>` +
            `${run(`${words.chapter} ${n}`)}<w:bookmarkEnd w:id="${n}"/>`;
        return (
            line(heading, `<w:pStyle w:val="Heading1"/>${words.ppr}`) +
            p(`${words.text} ${n}`, words.ppr).repeat(13)
        );
    });
    const start = `<w:bookmarkStart w:id="0" w:name="top"/>${run(words.contents)}<w:bookmarkEnd w:id="0"/>`;
    const reference =
        run(words.see) + mark('begin') + code('REF c40 \\h') + mark('separate') +
        run(`${words.chapter} 40`) + mark('end');
    const body = [
        line(start),
        ...listed,
        line(reference),
        ...chapters,
        p(words.text, `<w:pageBreakBefore/>${words.ppr}`),
        p(words.text, words.ppr).repeat(ABOVE_ANNEX - 1),
        line(run(words.annex), `<w:pStyle w:val="Heading1"/>${words.ppr}`),
        line(`<w:hyperlink w:anchor="top">${run(words.back)}</w:hyperlink>`),
    ];
    return storedDocx(documentXml(body.join('')), STYLES);
}

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');

/** How far (CSS px) the caret's line stands under the upper edge of the view. */
async function underTop(page: Page): Promise<number> {
    await viewAtRest(page);
    return page.evaluate(() => {
        const view = document.querySelector<HTMLElement>('.editor-viewport')!;
        const caret = document.querySelector('.caret');
        if (!caret) return Number.NaN;
        return caret.getBoundingClientRect().top - view.getBoundingClientRect().top - view.clientTop;
    });
}

/** The caret is at the start of `text`, near the top of the view. */
async function expectNearTop(page: Page, text: string, how: string): Promise<void> {
    const at = await underTop(page);
    expect(at, how).toBeGreaterThan(107);
    expect(at, how).toBeLessThan(117);
    expect(await lineAtCaret(page), how).toBe(text);
}

/** The text from the caret to the end of its line; the caret stays. */
async function lineAtCaret(page: Page): Promise<string> {
    return page.evaluate(async () => {
        const dispatch = (window as any).__dispatch;
        const line = await dispatch({ type: 'MOVE_CARET', direction: 'LineEnd', extend: true });
        const text = (await dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' })).plain as string;
        const at = line.range.start;
        await dispatch({ type: 'SET_SELECTION', range: { start: at, end: at }, caret: at });
        return text;
    });
}

/** Ctrl+click a character of paragraph `idx` on the first page. */
async function follow(page: Page, idx: number, offset: number): Promise<void> {
    const r = await caretRectAt(page, block(idx), offset);
    await viewAtRest(page);
    const at = await client(page, r.x, r.y + r.h / 2);
    await page.keyboard.down('Control');
    await page.mouse.click(at.x, at.y);
    await page.keyboard.up('Control');
    await settle(page);
}

async function openHeadings(page: Page) {
    await page.getByRole('button', { name: 'Find', exact: true }).click();
    await page.getByRole('tab', { name: 'Headings' }).click();
    const list = page.getByRole('list', { name: 'Headings' }).getByRole('button');
    await expect(list).toHaveCount(CHAPTERS + 1);
    return list;
}

for (const [language, words] of [
    ['English', ENGLISH],
    ['Arabic', ARABIC],
] as const) {
    test(`${language}: a jump shows its target near the top, going down and going up`, async ({
        page,
    }) => {
        await boot(page);
        await openDocx(page, 'report.docx', report(words));
        const chapter = (n: number) => `${words.chapter} ${n}`;

        /* A line of the table of contents, to a page not laid out yet. */
        const counter = page.getByRole('button', { name: /Go to page$/ });
        await expect(counter).toHaveText(/^Page 1 of \d+\+$/);
        await follow(page, LISTED.indexOf(80) + 1, 3);
        await expectNearTop(page, chapter(80), 'the table of contents');

        /* Headings of the pane: up, down, and one that is in view already. */
        const headings = await openHeadings(page);
        for (const n of [12, 60, 61]) {
            await headings.nth(n - 1).click();
            await expectNearTop(page, chapter(n), `heading ${n}`);
        }
        /* The caret is there already, the view is not. */
        await scrollViewportTo(page, 0);
        await headings.nth(60).click();
        await expectNearTop(page, chapter(61), 'the same heading once more');

        /* The cross-reference. */
        await follow(page, REFERENCE, words.see.length + 3);
        await expectNearTop(page, chapter(40), 'the cross-reference');

        /* The annex cannot get there: the document ends right below it. */
        await headings.nth(CHAPTERS).click();
        const low = await underTop(page);
        const end = await viewportScroll(page);
        expect(end.scrollTop + end.clientHeight).toBeGreaterThan(end.scrollHeight - 2);
        expect(low, 'as high as it gets').toBeGreaterThan(117);
        expect(low, 'in view').toBeLessThan(end.clientHeight - 60);
        expect(await lineAtCaret(page)).toBe(words.annex);

        /* Alt+Enter on the link behind it, back to the first line of all. */
        await caretRectAt(page, block(BACK), 2);
        await input(page).press('Alt+Enter');
        await settle(page);
        expect(await lineAtCaret(page)).toBe(words.contents);
        expect(await underTop(page), 'as high as it gets').toBeLessThan(170);
        expect((await viewportScroll(page)).scrollTop).toBeLessThan(60);
    });
}

test('the card of a link, the dialog and the menu of the page bring it there too', async ({
    page,
}) => {
    await boot(page);
    await openDocx(page, 'report.docx', report(ENGLISH));

    /* A plain click shows the card, a click on its title goes there. */
    const r = await caretRectAt(page, block(1), 3);
    await viewAtRest(page);
    const at = await client(page, r.x, r.y + r.h / 2);
    await page.mouse.click(at.x, at.y);
    await page.getByRole('dialog', { name: 'Link' }).locator('.nge-linkcard__title').click();
    await settle(page);
    await expectNearTop(page, 'Chapter 10', 'the card');

    await (await ribbonTool(page, 'Insert', 'Bookmark')).click();
    const dialog = page.getByRole('dialog', { name: 'Bookmark' });
    await dialog.getByRole('listbox').selectOption('c50');
    await dialog.getByRole('button', { name: 'Go to' }).click();
    await expect(dialog).toBeHidden();
    await settle(page);
    /* It selects what the bookmark covers: the place begins at the caret. */
    const top = await underTop(page);
    expect(top).toBeGreaterThan(107);
    expect(top).toBeLessThan(117);

    /* The right button's menu, on the link of the first page. */
    await scrollViewportTo(page, 0);
    await page.mouse.click(at.x, at.y, { button: 'right' });
    await page
        .getByRole('menu', { name: 'Page menu' })
        .getByRole('menuitem', { name: 'Go to the linked place' })
        .click();
    await settle(page);
    await expectNearTop(page, 'Chapter 10', 'the menu');
});

test('what one types and searches there keeps the view as it is', async ({ page }) => {
    await boot(page);
    await openDocx(page, 'report.docx', report(ENGLISH));
    const headings = await openHeadings(page);
    await headings.nth(29).click();
    await expectNearTop(page, 'Chapter 30', 'the heading');
    const { scrollTop, clientHeight } = await viewportScroll(page);

    await page.keyboard.type('Our ');
    for (let i = 0; i < 5; i++) await page.keyboard.press('ArrowDown');
    await viewAtRest(page);
    expect((await viewportScroll(page)).scrollTop).toBe(scrollTop);

    /* A match below comes in at the lower edge: the heading of chapter 34, in
     * front of the 13 lines that name it. */
    await page.keyboard.press('Control+f');
    await page.keyboard.type('Chapter 34');
    await expect(page.locator('.nge-navigation__count')).toContainText('Result 1 of 14');
    expect(await underTop(page)).toBeGreaterThan(clientHeight - 80);
});
