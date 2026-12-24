import { readFileSync } from 'node:fs';
import { test, expect, type Page } from '@playwright/test';
import { boot, openTab, ribbonTool, settle } from './helpers/editor';
import { documentXml, readZipEntry, storedDocx } from './helpers/docx';
import { pickTableSize } from './helpers/tables';

/* Issues #662 / #677 / #755 — paragraph formatting and structure made with
 * Track Changes on, resolved from the review UI.
 *
 * #662: the toolbar's alignment and indent buttons used to change the
 * paragraph untracked — no review row, nothing in the saved file, Reject
 * could not undo them. Now each paragraph they change records its
 * `<w:pPrChange>`: one "Paragraph formatted" row (one record, the
 * original, however many commands), saved as the element, Reject gives
 * the paragraph back, Accept keeps it.
 *
 * #677: Enter typed in an EMPTY Heading 1 (whose `<w:next>` is Normal)
 * made the original paragraph Normal; Reject All then left one empty
 * Normal paragraph. The next-style switch is now a recorded change too.
 *
 * #755: Delete / Backspace from the start of a paragraph into a table
 * with Track Changes on left that paragraph's mark, so Accept All left an
 * empty paragraph the untracked delete removes (#615).
 *
 * Real UI: the toolbar's Track changes toggle and paragraph buttons, keys
 * on the hidden textarea, pointer clicks on the page canvas, the review
 * pane's rows and Accept / Reject buttons, the toolbar's Accept all /
 * Reject all, File → Open / Save. `__dispatch` only seeds text and reads
 * caret rects for click targets (setup). Evidence: the toolbar's
 * `aria-pressed`, the review pane, the accessibility mirror and the saved
 * `word/document.xml` (engine truth, valid under headless Chrome). */

test.use({ viewport: { width: 1280, height: 1000 } });

const INPUT = 'textarea[data-nge-hidden-input]';

/** File → Save; the downloaded `word/document.xml`. */
async function savedDocumentXml(page: Page): Promise<string> {
    const download = page.waitForEvent('download');
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm__item[data-nge-command="SAVE_DOCUMENT"]').first().click();
    const bytes = readFileSync(await (await download).path());
    return readZipEntry(new Uint8Array(bytes), 'word/document.xml');
}

/** File → Open of an in-memory package. */
async function openThroughFileMenu(page: Page, bytes: Uint8Array): Promise<void> {
    await page.locator('.nge-fm__trigger').click();
    await page.locator('.nge-fm input[type="file"]').setInputFiles({
        name: 'tracked-paragraph.docx',
        mimeType: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
        buffer: Buffer.from(bytes),
    });
    await expect(page.locator('.nge-fm__error')).toHaveCount(0);
}

async function trackChangesOn(page: Page): Promise<void> {
    const track = await ribbonTool(page, 'Review', 'Track changes');
    await track.click();
    await expect(track).toHaveAttribute('aria-pressed', 'true');
}

function reviewRows(page: Page) {
    const sidebar = page.getByRole('complementary', { name: 'Track changes' });
    return { refresh: sidebar.getByRole('button', { name: 'Refresh' }), rows: sidebar.locator('.nge-tc__row') };
}

/** The `<w:p>` elements of the saved body, in order. */
function paragraphsOf(xml: string): string[] {
    return xml.match(/<w:p[ >][\s\S]*?<\/w:p>|<w:p\/>/g) ?? [];
}

/** "First" / "Second", the caret parked inside "First" (setup). */
async function seedTwoParagraphs(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const dispatch = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
        const pos = (idx: number, offset: number) => ({
            path: { steps: [{ kind: 'BLOCK', idx }] },
            offset,
        });
        await dispatch({ type: 'SELECT_ALL' });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'First' });
        await dispatch({ type: 'SPLIT_PARAGRAPH', at: undefined });
        await dispatch({ type: 'INSERT_TEXT', at: undefined, text: 'Second' });
        await dispatch({ type: 'SET_SELECTION', range: { start: pos(0, 2), end: pos(0, 2) }, caret: pos(0, 2) });
    });
    await settle(page);
}

for (const action of ['Reject', 'Accept'] as const) {
    test(`toolbar alignment + indent with Track changes on record one paragraph change; ${action.toLowerCase()} resolves it (#662)`, async ({
        page,
    }) => {
        test.setTimeout(120_000);
        await boot(page);
        await seedTwoParagraphs(page);
        await trackChangesOn(page);

        await openTab(page, 'Home');
        const centre = page.getByRole('button', { name: 'Align center' });
        const start = page.getByRole('button', { name: 'Align start' });
        await centre.click();
        await expect(centre).toHaveAttribute('aria-pressed', 'true');
        await page.getByRole('button', { name: 'Increase indent' }).click();
        await settle(page);

        /* ONE row: the paragraph's change, recorded before the first
           command (the original), whatever followed. */
        const { refresh, rows } = reviewRows(page);
        await refresh.click();
        await expect(rows).toHaveCount(1);
        await expect(rows.first()).toContainText('Paragraph formatted');

        /* Saved as the paragraph's <w:pPrChange>: the recorded paragraph
           properties (no alignment, no indent), a numeric id. */
        let xml = await savedDocumentXml(page);
        const [first, second] = paragraphsOf(xml);
        expect(first).toContain('<w:jc w:val="center"/>');
        expect(first).toMatch(/<w:ind w:start="\d+"\/>/);
        expect(first).toMatch(
            /<w:pPrChange w:id="\d+" w:author="[^"]*" w:date="[^"]*"><w:pPr(\/>|>((?!<w:jc|<w:ind)[\s\S])*?<\/w:pPr>)<\/w:pPrChange><\/w:pPr>/,
        );
        expect(second).not.toContain('pPrChange');

        await rows.first().getByRole('button', { name: `${action} revision` }).click();
        await expect(rows).toHaveCount(0);
        xml = await savedDocumentXml(page);
        expect(xml).not.toContain('pPrChange');
        if (action === 'Reject') {
            /* The paragraph is back: start-aligned, no indent. */
            await expect(start).toHaveAttribute('aria-pressed', 'true');
            expect(xml).not.toContain('<w:jc ');
            expect(xml).not.toContain('<w:ind ');
        } else {
            await expect(centre).toHaveAttribute('aria-pressed', 'true');
            expect(xml).toContain('<w:jc w:val="center"/>');
            expect(xml).toMatch(/<w:ind w:start="\d+"\/>/);
        }
    });
}

const HEADING_STYLES =
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">' +
    '<w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style>' +
    '<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/>' +
    '<w:next w:val="Normal"/><w:pPr><w:keepNext/><w:spacing w:before="240"/></w:pPr><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style>' +
    '</w:styles>';

test('Enter in an empty Heading 1 with Track changes on, then Reject all, leaves one empty Heading 1 (#677)', async ({
    page,
}) => {
    test.setTimeout(120_000);
    await boot(page);
    await openThroughFileMenu(
        page,
        storedDocx(
            documentXml(
                '<w:p><w:r><w:t>Intro</w:t></w:r></w:p>' +
                    '<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr></w:p><w:sectPr/>',
            ),
            HEADING_STYLES,
        ),
    );
    const paragraphs = page.locator('.a11y-mirror > p');
    await expect(paragraphs).toHaveCount(2, { timeout: 15_000 });
    await trackChangesOn(page);

    /* Into the empty heading with the keyboard, then Enter. */
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+End');
    await page.keyboard.press('Enter');
    await expect(paragraphs).toHaveCount(3);
    let xml = await savedDocumentXml(page);
    let paras = paragraphsOf(xml);
    expect(paras).toHaveLength(3);
    expect(paras[1]).toContain('<w:pStyle w:val="Heading1"/>');
    /* The new paragraph is Normal, its Heading 1 recorded as the change. */
    expect(paras[2]).toMatch(/^<w:p><w:pPr><w:pStyle w:val="Normal"\/>/);
    expect(paras[2]).toMatch(/<w:pPrChange [^>]*><w:pPr><w:pStyle w:val="Heading1"\/><\/w:pPr><\/w:pPrChange>/);

    const { refresh, rows } = reviewRows(page);
    await refresh.click();
    await expect(rows).toHaveCount(2);

    await (await ribbonTool(page, 'Review', 'Reject all revisions')).click();
    await expect(paragraphs).toHaveCount(2);
    xml = await savedDocumentXml(page);
    paras = paragraphsOf(xml);
    expect(paras).toHaveLength(2);
    expect(paras[1]).toContain('<w:pStyle w:val="Heading1"/>');
    expect(xml).not.toContain('pPrChange');
    expect(xml).not.toContain('<w:ins ');
});

/* ---- #755 ---------------------------------------------------------- */

type Step = { kind: 'BLOCK'; idx: number } | { kind: 'CELL'; row: number; col: number };
interface Pos {
    path: { steps: Step[] };
    offset: number;
}
interface Rect {
    x: number;
    y: number;
    w: number;
    h: number;
}
const LABEL = (r: number, c: number): string => `${'abc'[r]}${c + 1}`;
const BEFORE_START: Pos = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
const IN_B2: Pos = {
    path: {
        steps: [
            { kind: 'BLOCK', idx: 1 },
            { kind: 'CELL', row: 1, col: 1 },
            { kind: 'BLOCK', idx: 0 },
        ],
    },
    offset: 1,
};

/** The body paragraphs and the top-level table's rows of cell texts. */
async function mirror(page: Page): Promise<{ body: string[]; rows: string[][] }> {
    await settle(page);
    return page.evaluate(() => {
        const root = document.querySelector('.a11y-mirror');
        if (!root) throw new Error('no a11y mirror');
        const body = [...root.querySelectorAll(':scope > p')].map((p) => p.textContent ?? '');
        const rows: string[][] = [];
        for (const td of root.querySelectorAll<HTMLElement>(':scope > table > tbody > tr > td')) {
            const r = Number(td.dataset.row);
            const c = Number(td.dataset.col);
            (rows[r] ??= [])[c] = [...td.querySelectorAll(':scope > p')].map((p) => p.textContent ?? '').join('\n');
        }
        return { body, rows };
    });
}

/** `Before`, the toolbar's 3 x 3 table filled `a1 .. c3`, `After`. */
async function tableDoc(page: Page): Promise<void> {
    await boot(page);
    const input = page.locator(INPUT);
    await input.focus();
    await page.keyboard.press('Control+A');
    await page.keyboard.type('Before');
    await pickTableSize(page);
    await expect(page.locator('.a11y-mirror td[role="gridcell"]')).toHaveCount(9);
    await input.focus();
    for (let r = 0; r < 3; r++) {
        for (let c = 0; c < 3; c++) {
            await page.keyboard.type(LABEL(r, c));
            if (r < 2 || c < 2) await page.keyboard.press('Tab');
        }
    }
    await page.keyboard.press('Control+End');
    await page.keyboard.type('After');
    expect((await mirror(page)).body).toEqual(['Before', 'After']);
}

/** Viewport points at the start of `Before` and inside `b2` (setup: the
 *  engine's caret rects, the caret then parked at the document end). */
async function targets(page: Page): Promise<{ before: { x: number; y: number }; b2: { x: number; y: number } }> {
    const rects = await page.evaluate(
        async ({ a, b }) => {
            const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
            const rectOf = async (p: unknown): Promise<Rect> => {
                const e = await d({ type: 'SET_SELECTION', range: { start: p, end: p }, caret: p });
                if (e.type !== 'SELECTION_CHANGED') throw new Error(e.type);
                return e.caret as Rect;
            };
            const ra = await rectOf(a);
            const rb = await rectOf(b);
            const end = { path: { steps: [{ kind: 'BLOCK', idx: 2 }] }, offset: 5 };
            await d({ type: 'SET_SELECTION', range: { start: end, end }, caret: end });
            return { ra, rb };
        },
        { a: BEFORE_START, b: IN_B2 },
    );
    const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
    await canvas.scrollIntoViewIfNeeded();
    const box = await canvas.boundingBox();
    if (!box) throw new Error('page canvas has no box');
    const dpr = await page.evaluate(() => window.devicePixelRatio || 1);
    const point = (r: Rect) => ({ x: box.x + (r.x + 1) / dpr, y: box.y + (r.y + r.h / 2) / dpr });
    return { before: point(rects.ra), b2: point(rects.rb) };
}

for (const [key, accepted] of [
    [
        'Delete',
        {
            body: ['After'],
            rows: [
                ['', '', ''],
                ['', '', ''],
                ['c1', 'c2', 'c3'],
            ],
        },
    ],
    ['Backspace', { body: ['After'], rows: [['c1', 'c2', 'c3']] }],
] as const) {
    test(`a tracked ${key} from the start of a paragraph into a table, accepted, removes the paragraph like the untracked ${key} (#755)`, async ({
        page,
    }) => {
        test.setTimeout(120_000);
        await tableDoc(page);
        const p = await targets(page);
        await trackChangesOn(page);

        /* Click at the start of `Before`, Shift+click inside `b2` (the
           selection snaps to rows 1-2, #615), then the key. */
        await page.mouse.click(p.before.x, p.before.y);
        await page.keyboard.down('Shift');
        await page.mouse.click(p.b2.x, p.b2.y);
        await page.keyboard.up('Shift');
        await settle(page);
        await page.keyboard.press(key);
        /* Tracked: nothing is removed yet. */
        expect((await mirror(page)).body).toEqual(['Before', 'After']);

        await (await ribbonTool(page, 'Review', 'Accept all revisions')).click();
        await expect.poll(async () => (await mirror(page)).body).toEqual([...accepted.body]);
        expect((await mirror(page)).rows).toEqual(accepted.rows.map((r) => [...r]));
    });
}
