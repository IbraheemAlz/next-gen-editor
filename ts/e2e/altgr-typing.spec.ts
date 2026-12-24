import { test, expect, type CDPSession, type Page } from '@playwright/test';
import { boot, burst, documentText, settle } from './helpers/editor';
import { expectNoSelectionTold, toldSelection, watchSelection } from './helpers/selection';

/* Issue #678 - AltGr types a character, it is never a Ctrl shortcut.
 *
 * Windows delivers AltGr as Ctrl+Alt, so `HiddenInput`'s `ctrlKey` test took
 * Polish AltGr+Z (`ż`) for Undo, AltGr+A (`ą`) for Select all - the next
 * character then replaced the whole document - and Czech AltGr+B (`{`) for
 * Bold, and cancelled the keydown, so the character was never typed.
 *
 * Two real key paths, because a browser reports the press in two ways:
 *
 *  - a TRUSTED key through CDP `Input.dispatchKeyEvent`, Ctrl+Alt held and
 *    carrying the text the layout produces (CDP has no AltGraph modifier
 *    bit): the browser itself goes on to `keypress` only when no handler
 *    cancelled the keydown. Chrome on Windows inserts the text next; on
 *    Linux it never inserts text while Ctrl is down, so
 *    `insertLikeWindows` performs that last step from the `keypress`;
 *  - a `KeyboardEvent` with the `AltGraph` modifier state (`burst` fires the
 *    `beforeinput` only when no handler cancelled the keydown).
 *
 * The editor's state is read off the engine: the document's text, its
 * revision (one step per typed character, none for a refused or a selection
 * command) and the attributes at the caret. */

const CTRL_ALT = 2 | 1; /* CDP modifier bits: Alt 1, Ctrl 2, Shift 8 */
const CTRL = 2;

/** Each issue key: what AltGr types there, and the command it used to run. */
const KEYS = [
    { code: 'KeyZ', vk: 0x5a, text: 'ż', was: 'undo' },
    { code: 'KeyA', vk: 0x41, text: 'ą', was: 'select all' },
    { code: 'KeyB', vk: 0x42, text: '{', was: 'bold' },
    { code: 'KeyI', vk: 0x49, text: 'í', was: 'italic' },
    { code: 'KeyU', vk: 0x55, text: '€', was: 'underline' },
    { code: 'KeyY', vk: 0x59, text: '>', was: 'redo' },
    { code: 'KeyV', vk: 0x56, text: '@', was: 'paste' },
] as const;

interface Seen {
    /** Moves once per command that changed the document. */
    revision: number;
    collapsed: boolean;
    bold: boolean;
    italic: boolean;
    underlined: boolean;
}

/** The last `SELECTION_CHANGED` the shell got. */
async function seen(page: Page): Promise<Seen> {
    await settle(page);
    const e = await toldSelection(page);
    return {
        revision: e.document_revision,
        collapsed: JSON.stringify(e.range.start) === JSON.stringify(e.range.end),
        bold: e.attrs_at_caret.bold,
        italic: e.attrs_at_caret.italic,
        underlined: e.attrs_at_caret.underline !== 'None',
    };
}

/** Boot, replace the seed with `base ` and leave the caret after it. */
async function openWithText(page: Page): Promise<Seen> {
    await boot(page);
    await watchSelection(page);
    await insertLikeWindows(page);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+a');
    await page.keyboard.type('base ');
    const s = await seen(page);
    expect(s).toMatchObject({ collapsed: true, bold: false, italic: false, underlined: false });
    expect(s.revision).toBeGreaterThan(0);
    return s;
}

/** Chrome-on-Windows' default action for the `keypress` of a Ctrl+Alt
 *  character, which the Linux build filters out (see the file header). */
async function insertLikeWindows(page: Page): Promise<void> {
    await page.evaluate(() => {
        const ta = document.querySelector<HTMLTextAreaElement>('textarea[data-nge-hidden-input]')!;
        ta.addEventListener('keypress', (e) => {
            if (!e.isTrusted || !e.ctrlKey || !e.altKey) return;
            ta.dispatchEvent(
                new InputEvent('beforeinput', {
                    inputType: 'insertText',
                    data: e.key,
                    bubbles: true,
                    cancelable: true,
                }),
            );
        });
    });
}

async function pressCdp(
    cdp: CDPSession,
    k: { code: string; vk: number },
    modifiers: number,
    key: string,
    text?: string,
): Promise<void> {
    const common = { modifiers, key, code: k.code, windowsVirtualKeyCode: k.vk };
    await cdp.send('Input.dispatchKeyEvent', {
        type: text === undefined ? 'rawKeyDown' : 'keyDown',
        ...common,
        ...(text === undefined ? {} : { text, unmodifiedText: text }),
    });
    await cdp.send('Input.dispatchKeyEvent', { type: 'keyUp', ...common });
}

for (const k of KEYS) {
    test(`AltGr+${k.code.slice(3)} types ${k.text} (it was ${k.was})`, async ({ page, context }) => {
        await context.grantPermissions(['clipboard-read', 'clipboard-write']);
        const before = await openWithText(page);
        await page.evaluate(() => navigator.clipboard.writeText('CLIPBOARD'));
        const cdp = await context.newCDPSession(page);

        /* The trusted Ctrl+Alt press, with and without Shift (`Ż`, …). */
        await pressCdp(cdp, k, CTRL_ALT, k.text, k.text);
        expect(await seen(page)).toEqual({ ...before, revision: before.revision + 1 });
        await pressCdp(cdp, k, CTRL_ALT | 8, k.text, k.text);
        expect(await seen(page)).toEqual({ ...before, revision: before.revision + 2 });

        /* The same press as a browser with the AltGraph state reports it:
           alone, or beside the Ctrl+Alt it came from. */
        await burst(page, [
            { key: k.text, code: k.code, altGraph: true, types: k.text },
            { key: k.text, code: k.code, altGraph: true, ctrl: true, alt: true, types: k.text },
        ]);
        const after = await seen(page);
        expect(after).toEqual({ ...before, revision: before.revision + 4 });
        expect(await documentText(page)).toBe(`base ${k.text.repeat(4)}`);
    });
}

test('AltGr characters replace a selection, and the Ctrl shortcuts still work', async ({
    page,
    context,
}) => {
    await openWithText(page);
    const cdp = await context.newCDPSession(page);
    const [z, a, b] = KEYS;

    /* Ctrl alone is a shortcut: bold on, type, bold off. */
    await pressCdp(cdp, b, CTRL, 'b');
    expect((await seen(page)).bold).toBe(true);
    await pressCdp(cdp, b, CTRL, 'b');
    expect((await seen(page)).bold).toBe(false);

    /* Select all through Ctrl+A, then an AltGr character types over it. */
    await pressCdp(cdp, a, CTRL, 'a');
    expect((await seen(page)).collapsed).toBe(false);
    await pressCdp(cdp, z, CTRL_ALT, 'ż', 'ż');
    expect(await documentText(page)).toBe('ż');
    /* Ctrl+Z takes exactly that back. */
    await pressCdp(cdp, z, CTRL, 'z');
    expect(await documentText(page)).toBe('base ');
});

test('Ctrl+Alt with a letter that has no AltGr character is no Ctrl shortcut', async ({
    page,
    context,
}) => {
    const before = await openWithText(page);
    const cdp = await context.newCDPSession(page);
    for (const k of KEYS) {
        await pressCdp(cdp, k, CTRL_ALT, k.code.slice(3).toLowerCase());
        /* Two have a meaning of their own: Ctrl+Alt+V pastes the formatting
           that was copied, and none was (issue #848); Ctrl+Alt+Z reads out
           what the caret comes to (issue #1322). */
        if (k.code === 'KeyV' || k.code === 'KeyZ') expect(await seen(page), k.code).toEqual(before);
        else await expectNoSelectionTold(page, k.code);
    }
    expect(await documentText(page)).toBe('base ');
});

test('an AltGr character on a shortcut key is typed (AltGr+Space on BÉPO)', async ({ page }) => {
    /* French BÉPO: AltGr+Space is `_`. Ctrl+Space clears the character
       formatting, Ctrl+Alt+C copies it (issues #847 / #848): not here. Nor do
       a Czech `[` and `Đ` make a footnote and an endnote (issue #1380). */
    await openWithText(page);
    await burst(page, [
        { key: 'b', code: 'KeyB', ctrl: true },
        { key: '_', code: 'Space', altGraph: true, ctrl: true, alt: true, types: '_' },
        { key: 'ć', code: 'KeyC', ctrl: true, alt: true, types: 'ć' },
        { key: '[', code: 'KeyF', ctrl: true, alt: true, types: '[' },
        { key: 'Đ', code: 'KeyD', ctrl: true, alt: true, types: 'Đ' },
    ]);
    expect((await seen(page)).bold).toBe(true);
    expect(await documentText(page)).toBe('base _ć[Đ');
});
