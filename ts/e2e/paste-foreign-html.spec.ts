import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* Issues #781 / #749 — HTML that other word processors put on the
 * clipboard, pasted through the REAL paste path: a `paste` ClipboardEvent
 * on the hidden textarea whose `clipboardData` (a `DataTransfer`) carries
 * the flavours, exactly what Ctrl+V fires -> `HiddenInput.onPaste` ->
 * `input/clipboard.ts` (`readTransferFlavours`, `planPaste`) -> `PASTE_HTML`.
 * The HTML is built here from the SHAPE each application writes (described
 * in the issues), never copied from a real clipboard.
 *
 * - #781: Word for the web's computed-style dump turned `heavy` into a
 *   black box: `background: rgba(0, 0, 0, 0)` read as opaque black,
 *   `font-size: 29.3333px` read as 29.3 pt, `WordVisi_MSFontService` taken
 *   as the font. Now: no highlight, 22 pt, Aptos.
 * - #749: Word's list paragraphs (`mso-list:l0 level1 lfo1`, the marker
 *   inside `<![if !supportLists]>`, the kinds in the `<style>` sheet) pasted
 *   flat with their marker text. Now: list items at their levels and kinds,
 *   no marker text. Word's `<style>` sheet only survives the event's own
 *   `clipboardData` (the async clipboard API's sanitizer drops it), which is
 *   what the shell now reads.
 *
 * Read-backs go through the worker (`__dispatch` for a selection + the
 * engine's reply) and the toolbar's size box; the paste itself never does. */

/** Replace the document with `text`, caret at its end. */
async function seed(page: Page, text: string): Promise<void> {
    await page.evaluate(async (t) => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        await d({ type: 'INSERT_TEXT', at: undefined, text: t });
    }, text);
}

/** Fire the hidden textarea's `paste` event carrying `flavours`. */
async function pasteEvent(page: Page, flavours: Record<string, string>): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.evaluate((f) => {
        const dt = new DataTransfer();
        for (const [type, value] of Object.entries(f)) dt.setData(type, value);
        document
            .querySelector('textarea[data-nge-hidden-input]')!
            .dispatchEvent(
                new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }),
            );
    }, flavours);
    /* The handler reads the event synchronously, then posts: a round-trip
       behind it observes the paste. */
    await settle(page);
}

/** Select `[start, end)` of top-level paragraph `block` and return the
 *  engine's reply (its `attrs_at_caret`, `list_ilvl`, ...). */
async function selectRange(page: Page, block: number, start: number, end: number): Promise<any> {
    return page.evaluate(
        ({ block, start, end }) => {
            const pos = (offset: number) => ({
                path: { steps: [{ kind: 'BLOCK', idx: block }] },
                offset,
            });
            return (window as any).__dispatch({
                type: 'SET_SELECTION',
                range: { start: pos(start), end: pos(end) },
                caret: pos(end),
            });
        },
        { block, start, end },
    );
}

test.beforeEach(async ({ page }) => {
    await boot(page);
});

test('a bold word copied from Word for the web pastes readable: no black box, 22 pt, Aptos (#781)', async ({
    page,
}) => {
    await seed(page, 'P:');
    const html =
        '<html><body><!--StartFragment--><span class="TextRun SCXW1 BCX0" lang="EN-US" ' +
        'style="-webkit-user-drag: none; -webkit-tap-highlight-color: transparent; margin: 0px; ' +
        'padding: 0px; user-select: text; font-variant-ligatures: none !important; ' +
        'font-size: 29.3333px; line-height: 36px; font-family: WordVisi_MSFontService, Aptos, ' +
        'Aptos_EmbeddedFont, Aptos_MSFontService, sans-serif; font-weight: 700; ' +
        'background: rgba(0, 0, 0, 0); color: rgb(0, 0, 0);" data-contrast="auto">' +
        '<span class="NormalTextRun SCXW1 BCX0" style="-webkit-user-drag: none; margin: 0px; ' +
        'padding: 0px; user-select: text; background-color: inherit;">heavy</span></span>' +
        '<!--EndFragment--></body></html>';
    await pasteEvent(page, { 'text/plain': 'heavy', 'text/html': html });
    expect(await documentText(page)).toBe('P:heavy');

    const sel = await selectRange(page, 0, 2, 7);
    expect(sel.type).toBe('SELECTION_CHANGED');
    const attrs = sel.attrs_at_caret;
    expect(attrs.bold).toBe(true);
    expect(attrs.bg_color ?? null, 'a transparent background is no highlight').toBeNull();
    expect(attrs.font_size).toBe(22);
    expect(attrs.font_family).not.toMatch(/WordVisi|MSFontService/i);
    expect(sel.resolved_font_latin).toBe('Aptos');
    /* The toolbar's size box reads the same 22 (it read 29.3). */
    await expect(page.locator('input[aria-label="Font size (pt)"]')).toHaveValue(/^22(\.0+)?$/);
});

test('a list copied from Word pastes as list items at their levels and kinds (#749)', async ({
    page,
}) => {
    await seed(page, '');
    const marker = (text: string): string =>
        "<![if !supportLists]><span style='font-family:Symbol'><span style='mso-list:Ignore'>" +
        `${text}<span style='font:7.0pt "Times New Roman"'>&nbsp;&nbsp;&nbsp;&nbsp; </span>` +
        '</span></span><![endif]>';
    const html =
        '<html xmlns:o="urn:schemas-microsoft-com:office:office"><head>' +
        '<meta name=ProgId content=Word.Document><style><!--\n' +
        'p.MsoListParagraph {margin-left:.5in; mso-add-space:auto;}\n' +
        '@list l0 {mso-list-id:1203052880; mso-list-type:hybrid;}\n' +
        '@list l0:level1 {mso-level-number-format:bullet; mso-level-text:\\F0B7; font-family:Symbol;}\n' +
        '@list l0:level2 {mso-level-number-format:bullet; mso-level-text:o; font-family:"Courier New";}\n' +
        '@list l1 {mso-list-id:5551212;}\n' +
        '@list l1:level1 {mso-level-tab-stop:none; text-indent:-.25in;}\n' +
        '--></style></head><body lang=EN-US><!--StartFragment-->' +
        `<p class=MsoListParagraphCxSpFirst style='text-indent:-.25in;mso-list:l0 level1 lfo1'>${marker('\u00b7')}one<o:p></o:p></p>` +
        `<p class=MsoListParagraphCxSpLast style='margin-left:1.0in;text-indent:-.25in;mso-list:l0 level2 lfo1'>${marker('o')}two<o:p></o:p></p>` +
        '<p class=MsoNormal>plain</p>' +
        `<p class=MsoListParagraph style='text-indent:-.25in;mso-list:l1 level1 lfo2'>${marker('1.')}three<o:p></o:p></p>` +
        '<!--EndFragment--></body></html>';
    await pasteEvent(page, {
        'text/plain': '\u00b7 one\no two\nplain\n1. three',
        'text/html': html,
    });

    /* No marker text: the engine draws the markers from the numbering. */
    const text = await documentText(page);
    expect(text.split('\n').filter((l) => l !== '')).toEqual(['one', 'two', 'plain', 'three']);

    /* Levels: the engine's read-back of the paragraph under the caret. */
    const blocks = text.split('\n');
    const level = async (line: string): Promise<number | null> => {
        const block = blocks.indexOf(line);
        expect(block, line).toBeGreaterThanOrEqual(0);
        const sel = await selectRange(page, block, 0, 0);
        return sel.list_ilvl ?? null;
    };
    expect(await level('one')).toBe(0);
    expect(await level('two')).toBe(1);
    expect(await level('plain')).toBeNull();
    expect(await level('three')).toBe(0);

    /* Kinds: the editor's own copy writes a bulleted list as <ul>, a
       numbered one as <ol>. */
    const copied = await page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        return (await d({ type: 'GET_SELECTION_AS_CLIPBOARD' })).html as string;
    });
    const tagOf = (word: string): string | undefined => {
        const at = copied.indexOf(`>${word}<`);
        const before = copied.slice(0, at);
        const ul = before.lastIndexOf('<ul');
        const ol = before.lastIndexOf('<ol');
        return ul < 0 && ol < 0 ? undefined : ul > ol ? 'ul' : 'ol';
    };
    expect(tagOf('one'), copied).toBe('ul');
    expect(tagOf('two'), copied).toBe('ul');
    expect(tagOf('three'), copied).toBe('ol');
});
