import { test, expect, type Page } from '@playwright/test';
import { boot, burst, settle } from './helpers/editor';
import { documentXml, storedDocx } from './helpers/docx';
import { press } from './helpers/cells';
import { outline, paragraphProps, savedXml } from './helpers/outline';
import { block, caretRectAt, client, openDocx, p } from './helpers/tables';

/* Issue #1109 - Tab over selected paragraphs moves them one step in and
 * Shift+Tab one step back (Word for the web and Google Docs, measured
 * 2026-12-24). It used to put a tab character in their place. Real keys, the
 * saved document. */

const TEXT = ['one two', 'three four', 'five six'];

async function open(page: Page): Promise<void> {
    await boot(page);
    const body = TEXT.map((text) => p(text)).join('');
    await openDocx(page, 'paragraphs.docx', storedDocx(documentXml(body)));
    await settle(page);
}

/** What the file says: the lines, and how far each is indented (twips). */
async function saved(page: Page): Promise<{ lines: string[]; indents: number[] }> {
    const xml = await savedXml(page);
    const indent = (i: number) =>
        Number(/<w:ind\b[^>]*w:(?:left|start)="(\d+)"/.exec(paragraphProps(xml, i))?.[1] ?? 0);
    const lines = outline(xml);
    return { lines, indents: lines.map((_, i) => indent(i)) };
}

test('Tab over two paragraphs indents both, Shift+Tab takes it back', async ({ page }) => {
    await open(page);
    /* From the middle of the first into the middle of the second. */
    await press(page, 'Control+Home');
    await press(page, 'Control+ArrowRight');
    await press(page, 'Shift+ArrowDown');
    await press(page, 'Tab');
    expect(await saved(page)).toEqual({ lines: TEXT, indents: [720, 720, 0] });
    await press(page, 'Tab');
    expect(await saved(page)).toEqual({ lines: TEXT, indents: [1440, 1440, 0] });
    await press(page, 'Shift+Tab');
    expect(await saved(page)).toEqual({ lines: TEXT, indents: [720, 720, 0] });
    /* One step each. */
    for (const indents of [[1440, 1440, 0], [720, 720, 0], [0, 0, 0]]) {
        await press(page, 'Control+z');
        expect(await saved(page)).toEqual({ lines: TEXT, indents });
    }
});

test('Tab over one whole paragraph indents it, over a word it replaces the word', async ({
    page,
}) => {
    await open(page);
    await press(page, 'Control+Home');
    await press(page, 'ArrowDown');
    await press(page, 'Home');
    await press(page, 'Shift+End');
    await press(page, 'Tab');
    expect(await saved(page)).toEqual({ lines: TEXT, indents: [0, 720, 0] });
    await press(page, 'Control+z');
    /* Three clicks, and the key in the same instant. */
    const caret = await caretRectAt(page, block(1), 2);
    await burst(page, [
        { pointerdown: { x: caret.x, y: caret.y + caret.h / 2, clicks: 3 } },
        { pointerup: true },
        { key: 'Tab' },
    ]);
    await settle(page);
    expect(await saved(page)).toEqual({ lines: TEXT, indents: [0, 720, 0] });
    await press(page, 'Control+z');

    const at = await client(page, caret.x, caret.y + caret.h / 2);
    await page.mouse.dblclick(at.x, at.y);
    await press(page, 'Tab');
    const xml = await savedXml(page);
    expect(xml.match(/<w:tab\/>/g), 'the word gave way to a tab').toHaveLength(1);
    expect(xml).not.toContain('three');
    expect(xml).toContain('four');
});
