import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { RED, expectPainted, images, waitForImages } from './helpers/images';
import { replyTo } from './helpers/replies';

/* Issues #613 / #614 / #616 — pictures on the clipboard, pasted through
 * the REAL paste path: a `paste` ClipboardEvent on the hidden textarea
 * whose `clipboardData` (a `DataTransfer`) carries the flavours — exactly
 * what Ctrl+V fires -> `HiddenInput.onPaste` -> `input/clipboard.ts`.
 *
 * - #613: an image-only clipboard (a screenshot) inserted NOTHING: the
 *   paste read only `text/html` / `text/plain`. Now the picture goes in at
 *   the caret through `INSERT_IMAGE` (natural size, shrunk to the column),
 *   replacing a selection, and paints its own pixels.
 * - #614 / #616: a rich paste dropped every picture it could not resolve
 *   (a web address — the editor does not download pictures —, Word's
 *   `file:///` temp file, …) without a word, and an image-only clipboard
 *   the editor cannot take did nothing. Now the banner says how many
 *   pictures were left behind, and why.
 *
 * Evidence: engine truth (`GET_IMAGE_RECTS`, the document text) plus the
 * worker-side pixel read-back (headless Chrome never composites the
 * interactive canvas, CLAUDE.md), and the banner's DOM. */

test.use({ viewport: { width: 1280, height: 1400 } });

/** Replace the document with `text`, caret at its end. */
async function seed(page: Page, text: string): Promise<void> {
    await page.evaluate(async (t) => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        await d({ type: 'INSERT_TEXT', at: undefined, text: t });
    }, text);
}

interface PictureSpec {
    /** Fill colour of a real PNG (canvas-drawn), or raw bytes of `size`. */
    fill?: string;
    width?: number;
    height?: number;
    size?: number;
    type: string;
}

/** Fire the hidden textarea's `paste` event carrying `flavours` and the
 *  `pictures` as files (what a screenshot puts on the clipboard). */
async function pasteEvent(
    page: Page,
    flavours: Record<string, string>,
    pictures: PictureSpec[] = [],
): Promise<void> {
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.evaluate(
        async ({ flavours, pictures }) => {
            const dt = new DataTransfer();
            for (const [type, value] of Object.entries(flavours)) dt.setData(type, value);
            for (const p of pictures) {
                let blob: Blob;
                if (p.fill) {
                    const canvas = document.createElement('canvas');
                    canvas.width = p.width ?? 160;
                    canvas.height = p.height ?? 100;
                    const g = canvas.getContext('2d')!;
                    g.fillStyle = p.fill;
                    g.fillRect(0, 0, canvas.width, canvas.height);
                    blob = await new Promise((resolve, reject) =>
                        canvas.toBlob((b) => (b ? resolve(b) : reject(new Error('toBlob'))), p.type),
                    );
                } else {
                    blob = new Blob([new Uint8Array(p.size ?? 16)], { type: p.type });
                }
                dt.items.add(new File([blob], 'image', { type: p.type }));
            }
            document
                .querySelector('textarea[data-nge-hidden-input]')!
                .dispatchEvent(
                    new ClipboardEvent('paste', { clipboardData: dt, bubbles: true, cancelable: true }),
                );
        },
        { flavours, pictures },
    );
}

const banner = (page: Page) => page.locator('.nge-recovery-banner[data-kinds~="paste-notes"]');

test.beforeEach(async ({ page }) => {
    await boot(page);
});

test('an image-only clipboard (a screenshot) pastes its picture at the caret (#613)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await seed(page, 'shot: ');
    await pasteEvent(page, {}, [{ fill: RED, type: 'image/png', width: 160, height: 100 }]);
    const [pic] = await waitForImages(page, 1);
    /* Natural size: 160 x 100 px at 96 dpi (the column is wider). */
    expect(pic!.width_emu).toBe(160 * 9525);
    expect(pic!.height_emu).toBe(100 * 9525);
    await expectPainted(page, pic!.rect, RED);
    /* (The plain-text read-back leaves pictures out, #579.) */
    expect(await documentText(page)).toBe('shot: ');
    expect(pic!.at).toBe('shot: '.length);
    await expect(banner(page)).toHaveCount(0);

    /* A selection is replaced by the pasted picture, in one undo step. */
    await page.evaluate(async () => {
        const pos = (offset: number) => ({ path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset });
        await (window as any).__dispatch({
            type: 'SET_SELECTION',
            range: { start: pos(0), end: pos(4) },
            caret: pos(4),
        });
    });
    await settle(page);
    await pasteEvent(page, {}, [{ fill: RED, type: 'image/png', width: 40, height: 40 }]);
    const two = await waitForImages(page, 2);
    expect(await documentText(page)).toBe(': ');
    expect(two.map((im) => im.at)).toEqual([0, 3 + ': '.length]);
    await page.locator('textarea[data-nge-hidden-input]').focus();
    await page.keyboard.press('Control+z');
    await waitForImages(page, 1);
    expect(await documentText(page)).toBe('shot: ');
});

test("a browser's Copy image (an https <img> plus the picture) pastes the picture (#613 / #614)", async ({
    page,
}) => {
    test.setTimeout(60_000);
    await seed(page, '');
    await pasteEvent(
        page,
        { 'text/html': '<meta charset="utf-8"><img src="https://example.com/cat.png" alt="cat">' },
        [{ fill: RED, type: 'image/png', width: 64, height: 48 }],
    );
    const [pic] = await waitForImages(page, 1);
    await expectPainted(page, pic!.rect, RED);
    await expect(banner(page)).toHaveCount(0);
});

test('a rich paste that leaves pictures behind says how many and why (#616 / #614)', async ({
    page,
}) => {
    await seed(page, 'from the web: ');
    await pasteEvent(page, {
        'text/plain': 'caption text',
        'text/html':
            '<p>caption <img src="https://example.com/photo.jpg" width="300" height="200">text' +
            '<img src="file:///C:/Users/x/AppData/Local/Temp/msohtmlclip1/01/clip_image001.png">' +
            '<img src="//cdn.example.com/b.png"></p>',
    });
    expect(await documentText(page)).toBe('from the web: caption text');
    expect(await images(page)).toHaveLength(0);
    const notice = banner(page);
    await expect(notice).toBeVisible();
    const section = notice.locator('[data-kind="paste-notes"]');
    await expect(section).toContainText('3 pictures were not pasted');
    await expect(section).toContainText(
        '2 pictures were only linked to a web address; the editor does not download pictures from the web.',
    );
    await expect(section).toContainText('1 picture was only linked to a file the editor cannot open');

    /* Dismissed, it stays away until the next paste that leaves one. */
    await notice.locator('.nge-recovery-banner__dismiss').click();
    await expect(banner(page)).toHaveCount(0);
    await replyTo(page, ['PASTE_HTML'], () =>
        pasteEvent(page, { 'text/plain': 'ok', 'text/html': '<p>ok</p>' }),
    );
    await expect(banner(page)).toHaveCount(0);
    await pasteEvent(page, { 'text/html': '<p><img src="cid:image001.png@01DA"></p>' });
    await expect(banner(page).locator('[data-kind="paste-notes"]')).toContainText(
        '1 picture was not pasted',
    );
});

test('an image-only clipboard the editor cannot take is refused out loud (#613 / #616)', async ({
    page,
}) => {
    await seed(page, 'x');
    /* Not a format the paste inserts. */
    await pasteEvent(page, {}, [{ type: 'image/bmp', size: 64 }]);
    await expect(banner(page).locator('[data-kind="paste-notes"]')).toContainText(
        '1 picture is in a format the editor cannot paste',
    );
    await banner(page).locator('.nge-recovery-banner__dismiss').click();
    /* Over the clipboard's 16 MiB budget: refused before it is read. */
    await pasteEvent(page, {}, [{ type: 'image/png', size: 16 * 1024 * 1024 + 1 }]);
    await expect(banner(page).locator('[data-kind="paste-notes"]')).toContainText(
        '1 picture is larger than 16 MiB',
    );
    await settle(page);
    expect(await images(page)).toHaveLength(0);
    expect(await documentText(page)).toBe('x');
});
