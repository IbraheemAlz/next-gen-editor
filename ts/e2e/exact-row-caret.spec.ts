import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { savedXml } from './helpers/outline';
import { block, caretRectAt, client, inCell, openDocx, p } from './helpers/tables';

/* Issue #255 - a table row of an exact height does not grow with its text, and
 * what it has no room for is not shown. A click or an arrow key meant for the
 * text below the table went into those hidden lines. Real clicks and keys, the
 * saved document and the caret on the screen. */

test.use({ viewport: { width: 1280, height: 1000 } });

const LINES = 8;

async function open(page: Page): Promise<void> {
    await boot(page);
    const lines = (word: string, n: number) =>
        Array.from({ length: n }, (_, i) => p(`${word} ${i}`)).join('');
    const cell = (inner: string) =>
        `<w:tc><w:tcPr><w:tcW w:w="4000" w:type="dxa"/></w:tcPr>${inner}</w:tc>`;
    const table =
        '<w:tbl><w:tblPr/><w:tblGrid><w:gridCol w:w="4000"/><w:gridCol w:w="4000"/></w:tblGrid>' +
        '<w:tr><w:trPr><w:trHeight w:val="800" w:hRule="exact"/></w:trPr>' +
        `${cell(lines('cell', LINES))}${cell(p('beside'))}</w:tr></w:tbl>`;
    const body = p('above') + table + lines('below', 10);
    await openDocx(page, 'exact.docx', storedDocx(documentXml(body)));
    await settle(page);
}

/** Types a letter and says which paragraph has it. */
async function typedInto(page: Page): Promise<string | undefined> {
    await page.keyboard.type('X');
    await settle(page);
    /* The cells too, which `outline` leaves out. */
    const lines = [...(await savedXml(page)).matchAll(/<w:p[ >][\s\S]*?<\/w:p>/g)].map(([xml]) =>
        [...xml.matchAll(/<w:t(?: [^>]*)?>([^<]*)<\/w:t>/g)].map(([, text]) => text).join(''),
    );
    const found = lines.find((line) => line.includes('X'));
    await press(page, 'Control+z');
    return found;
}

test('a click below the row goes to the text that is seen there', async ({ page }) => {
    await open(page);
    /* Every line below the table, where the hidden ones would stand. */
    for (const i of [0, 1, 2]) {
        const at = await caretRectAt(page, block(2 + i), 0);
        const to = await client(page, at.x + 1, at.y + at.h / 2);
        await page.mouse.click(to.x, to.y);
        await settle(page);
        expect(await typedInto(page)).toBe(`Xbelow ${i}`);
    }
});

test('Down leaves the row behind its last line, Up comes back to it', async ({ page }) => {
    await open(page);
    await press(page, 'Control+Home');
    let last = '';
    for (let i = 0; i < LINES; i += 1) {
        await press(page, 'ArrowDown');
        const now = (await typedInto(page)) ?? '';
        if (now.startsWith('Xbelow')) {
            expect(now).toBe('Xbelow 0');
            break;
        }
        last = now;
    }
    expect(last).toMatch(/^Xcell [1-4]$/);
    await press(page, 'ArrowUp');
    expect(await typedInto(page)).toBe(last);
});

test('the caret stays in sight on text that is not shown', async ({ page }) => {
    await open(page);
    const below = await caretRectAt(page, block(2), 0);
    const first = await caretRectAt(page, inCell(block(1), 0, 0), 0);
    const to = await client(page, first.x + 1, first.y + first.h / 2);
    await page.mouse.click(to.x, to.y);
    /* Through the text of the cell with the arrow, a paragraph at a time. */
    const caretTop = () => page.locator('.caret').evaluate((c) => c.getBoundingClientRect().top);
    const end = (await client(page, below.x, below.y)).y;
    const steps = Array.from({ length: 'cell 0'.length + 1 }, () => ({ key: 'ArrowRight' }));
    for (let i = 1; i < LINES - 1; i += 1) {
        await burst(page, steps);
        await settle(page);
        expect(await caretTop(), `in line ${i}`).toBeLessThan(end - 1);
    }
    /* It is there: a letter goes in, and the caret does not move. */
    expect(await typedInto(page)).toBe(`Xcell ${LINES - 2}`);
});
