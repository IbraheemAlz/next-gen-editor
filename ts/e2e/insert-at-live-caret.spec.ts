import { test, expect, type Page } from '@playwright/test';
import { boot, burst, openTab, settle, type BurstStep, type RibbonTab } from './helpers/editor';
import { dispatch } from './helpers/images';
import { outline, paragraphProps, savedXml } from './helpers/outline';

/* Issue #964 — a toolbar command goes where the ENGINE's caret is when its
 * turn comes, not where the shell last heard it was.
 *
 * The caret is at the end of the second line. In ONE task the user clicks into
 * the first line, types two letters and uses the control: no reply of the
 * engine can come in between, so a control that names a position names the old
 * one (the end of the second line). One test per insert, then the paragraph
 * commands and the section's. Shown to fail with a facade that sends its
 * mirrored caret (`at: currentCaret()`, as it was). */

test.use({ viewport: { width: 1600, height: 1200 } });

const caretAt = (block: number, offset: number) => {
    const pos = { path: { steps: [{ kind: 'BLOCK', idx: block }] }, offset };
    return { type: 'SET_SELECTION', range: { start: pos, end: pos }, caret: pos };
};

/** `first` / `second line`, the caret behind the second. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('first');
    await page.keyboard.press('Enter');
    await page.keyboard.type('second line');
    await settle(page);
}

/** A press on the place between `fi` and `rst`, with the caret at the end of
 *  `second line` (paragraph `last`) until then. */
async function pressIntoFirst(page: Page, last = 1): Promise<BurstStep[]> {
    const { caret } = await dispatch(page, caretAt(0, 2));
    await dispatch(page, caretAt(last, 'second line'.length));
    return [
        { pointerdown: { x: caret.x, y: caret.y + caret.h / 2 } },
        { pointerup: true },
    ];
}

const labelled = (label: string) => `button[aria-label="${label}"]`;
const FIELD = '.nge-fields__trigger';
const fieldItem = (n: number) => `.nge-fields__menu > li:nth-child(${n}) button`;
const menuItem = (n: number) => `.nge-layout-menu__list > li:nth-child(${n}) button`;

/** Every insert: its tab, the clicks that make it, and the document after. */
const INSERTS: ReadonlyArray<[string, RibbonTab, string[], string[]]> = [
    ['a page break', 'Layout', [labelled('Insert break'), menuItem(1)], ['fixy', '[page break]', 'rst']],
    ['a section break', 'Layout', [labelled('Insert break'), menuItem(4)], ['[section]fixy', 'rst']],
    ['a page number', 'Insert', [FIELD, fieldItem(1)], ['fixy[field]1rst']],
    ['a table of contents', 'References', [FIELD, fieldItem(8)], ['fixy', '[field]No table of contents entries found.', 'rst']],
    ['a footnote', 'References', [labelled('Insert footnote')], ['fixy[footnote]rst']],
    ['an endnote', 'References', [labelled('Insert endnote')], ['fixy[endnote]rst']],
    ['a text box', 'Insert', [labelled('Insert text box')], ['fixy[text box]rst']],
    ['a table', 'Insert', [labelled('Insert table'), labelled('3 × 3 table')], ['fixy', '[table]', 'rst']],
    ['a horizontal line', 'Insert', [labelled('Horizontal line')], ['fixy[line]rst']],
    ['a symbol', 'Insert', [labelled('Insert symbol'), '.nge-symbols [aria-label="Em dash"]'], ['fixy\u2014rst']],
];

test.describe('a click, two letters and the control in one task', () => {
    for (const [what, tab, clicks, after] of INSERTS) {
        test(`${what} goes to the clicked place, behind the letters`, async ({ page }) => {
            await start(page);
            await openTab(page, tab);
            await burst(page, [
                ...(await pressIntoFirst(page)),
                'x',
                'y',
                ...clicks.map((click) => ({ click })),
            ]);
            await settle(page);
            expect(outline(await savedXml(page))).toEqual([...after, 'second line']);
        });
    }

    /* The picture's own race (seen as a picture one letter too early): its
     * file is read and decoded first. Both are answered at once here, so the
     * insert is posted before any reply of the engine is delivered. */
    test('a picture goes to the clicked place, behind the letters', async ({ page }) => {
        await start(page);
        await openTab(page, 'Insert');
        const press = await pressIntoFirst(page);
        await page.evaluate(async () => {
            const canvas = document.createElement('canvas');
            canvas.width = 40;
            canvas.height = 30;
            canvas.getContext('2d')!.fillRect(0, 0, 40, 30);
            const png = await new Promise<Blob>((done) => canvas.toBlob((b) => done(b!), 'image/png'));
            const bytes = await png.arrayBuffer();
            Blob.prototype.arrayBuffer = () => Promise.resolve(bytes);
            window.createImageBitmap = (() =>
                Promise.resolve({ width: 40, height: 30, close: () => {} })) as any;
            const input = document.querySelector<HTMLInputElement>(
                'input[type=file][accept*="image/png"]',
            )!;
            const files = new DataTransfer();
            files.items.add(new File([png], 'picture.png', { type: 'image/png' }));
            /* What the file box does once a file was picked, as a click. */
            const picked = document.createElement('button');
            picked.id = 'picture-picked';
            picked.onclick = () => {
                input.files = files.files;
                input.dispatchEvent(new Event('change', { bubbles: true }));
            };
            document.body.append(picked);
        });
        await burst(page, [...press, 'x', 'y', { click: '#picture-picked' }]);
        await settle(page);
        expect(outline(await savedXml(page))).toEqual(['fixy[picture]rst', 'second line']);
    });
});

/** The controls that change a paragraph, and what they leave in its `pPr`. */
const PARAGRAPH: ReadonlyArray<[string, RibbonTab, string[], RegExp]> = [
    ['Align center', 'Home', [labelled('Align center')], /<w:jc w:val="center"\/>/],
    ['Right to left', 'Home', [labelled('Right to left')], /<w:bidi\/>/],
    ['Bulleted list', 'Home', [labelled('Bulleted list')], /<w:numPr>/],
    ['Increase indent', 'Home', [labelled('Increase indent')], /<w:ind [^>]*w:(left|start)="720"/],
    ['Suppress for Current Paragraph', 'Layout', ['button[title^="Line Numbers"]', menuItem(5)], /<w:suppressLineNumbers\/>/],
    ['Drop Cap', 'Layout', ['button[title^="Drop Cap"]', menuItem(2)], /<w:framePr /],
];

test.describe('a click and a paragraph control in one task', () => {
    for (const [name, tab, clicks, made] of PARAGRAPH) {
        test(`${name} changes the clicked paragraph`, async ({ page }) => {
            await start(page);
            await openTab(page, tab);
            const before = await savedXml(page);
            await burst(page, [
                ...(await pressIntoFirst(page)),
                ...clicks.map((click) => ({ click })),
            ]);
            await settle(page);
            const xml = await savedXml(page);
            expect(paragraphProps(xml, 0)).toMatch(made);
            expect(paragraphProps(xml, xml.split('<w:p>').length - 2)).toBe(paragraphProps(before, 1));
        });
    }
});

test('a click into another section and Margins in one task change that section', async ({ page }) => {
    await start(page);
    await openTab(page, 'Layout');
    /* `second line` becomes a section of its own (the paragraph in front of
       it ends the first one). */
    await dispatch(page, caretAt(1, 0));
    await page.locator(labelled('Insert break')).click();
    await page.getByRole('menuitem', { name: 'Section Break (Continuous)' }).click();
    await burst(page, [
        ...(await pressIntoFirst(page, 2)),
        { click: 'button[title^="Set the margins"]' },
        { click: menuItem(2) },
    ]);
    await settle(page);
    const xml = await savedXml(page);
    const margins = [...xml.matchAll(/<w:pgMar [^>]*w:left="(\d+)"/g)].map((m) => Number(m[1]));
    expect(margins).toHaveLength(2);
    expect(margins[0]).not.toBe(1440);
    expect(margins[1]).toBe(1440);
});
