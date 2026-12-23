import { test, expect, type Page } from '@playwright/test';
import { boot } from './helpers/editor';
import {
    GREEN,
    RED,
    expectPainted,
    insertPng,
    waitForImages,
    type Img,
} from './helpers/images';

/* Issue #579 — a picture crosses the clipboard by its BYTES, through the
 * real UI of two tabs (two pages in one browser context share the system
 * clipboard, like two tabs of one browser):
 *
 *   tab A: a picture inserted through the toolbar's file input is
 *          object-selected; a real Ctrl+C copies it (`HiddenInput` copy
 *          event → `GET_SELECTION_AS_CLIPBOARD` → `navigator.clipboard`);
 *   tab B: ANOTHER document, whose own picture already owns the very media
 *          key A's picture had (`nge_img_1` - every document counts from
 *          one); a real Ctrl+V (`paste` → `PASTE_HTML`) must paste A's
 *          picture, painted with A's pixels, at A's size.
 *
 * The clipboard used to carry the picture as `<img src="" data-rel-id=
 * "nge_img_1">` only: in B that key names B's own GREEN picture, so the
 * pasted picture painted GREEN (or, in a document with no pictures, as the
 * grey placeholder). Evidence is the worker-side pixel read-back
 * (`probePagePixels`; headless Chrome never composites the interactive
 * canvas, CLAUDE.md). */

test.use({ viewport: { width: 1280, height: 1400 } });

/** A one-line document with the caret after `text`, pictures at their
 *  natural size (so both of B's fit on page 0). */
async function prepare(page: Page, text: string): Promise<void> {
    await boot(page);
    await page.evaluate(async (t) => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        await d({ type: 'INSERT_TEXT', at: undefined, text: t });
    }, text);
    await page.locator('select[aria-label="Image fit mode"]').selectOption('Original');
}

/** Every flavour on the system clipboard: text ones as text, others as
 *  their byte length. */
const clipboard = (page: Page): Promise<Record<string, string | number>> =>
    page.evaluate(async () => {
        const out: Record<string, string | number> = {};
        for (const item of await navigator.clipboard.read()) {
            for (const t of item.types) {
                const blob = await item.getType(t);
                out[t] = t.startsWith('text/') ? await blob.text() : blob.size;
            }
        }
        return out;
    });

test('a picture copied in one tab pastes into another document with its own pixels (#579)', async ({
    context,
}) => {
    test.setTimeout(120_000);
    await context.grantPermissions(['clipboard-read', 'clipboard-write']);

    /* Tab A: insert a RED picture (object-selected after the insert) and
       copy it with the real keyboard. */
    const a = await context.newPage();
    await prepare(a, 'source ');
    await insertPng(a, RED);
    const [source] = await waitForImages(a, 1);
    await expectPainted(a, source!.rect, RED);
    await expect(a.locator('.image-handles')).toHaveCount(1);
    await a.keyboard.press('Control+c');
    await expect
        .poll(async () => String((await clipboard(a))['text/html'] ?? ''), { timeout: 10_000 })
        .toContain('src="data:image/png;base64,');
    const clip = await clipboard(a);
    /* A picture has no plain-text form; a lone PNG also travels as an
       image for applications that read no HTML. */
    expect(clip['text/plain'] ?? '').toBe('');
    expect(clip['image/png']).toBeGreaterThan(0);

    /* Tab B: another document, whose own GREEN picture owns the key A's
       picture had. */
    const b = await context.newPage();
    await prepare(b, 'target ');
    await insertPng(b, GREEN);
    const [own] = await waitForImages(b, 1);
    expect(own!.media_key, 'the two documents name their pictures alike').toBe(source!.media_key);
    await expectPainted(b, own!.rect, GREEN);
    /* Leave the object selection (the caret goes in front of the picture)
       and paste with the real keyboard. */
    await b.bringToFront();
    await b.keyboard.press('Escape');
    await expect(b.locator('.image-handles')).toHaveCount(0);
    await b.keyboard.press('Control+v');

    const both = await waitForImages(b, 2);
    const pasted = both.find((im: Img) => im.media_key !== own!.media_key);
    const kept = both.find((im: Img) => im.media_key === own!.media_key);
    expect(pasted, `a NEW media key in B: ${JSON.stringify(both)}`).toBeDefined();
    expect(kept).toBeDefined();
    await expectPainted(b, pasted!.rect, RED);
    await expectPainted(b, kept!.rect, GREEN);
    /* Size preserved (the EMU extents ride along). */
    expect(Math.abs(pasted!.rect.w - source!.rect.w)).toBeLessThanOrEqual(1);
    expect(Math.abs(pasted!.rect.h - source!.rect.h)).toBeLessThanOrEqual(1);

    /* One undo takes the paste back; B's own picture stays. */
    await b.keyboard.press('Control+z');
    const after = await waitForImages(b, 1);
    expect(after[0]!.media_key).toBe(own!.media_key);
});
