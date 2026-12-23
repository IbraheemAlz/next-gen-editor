import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { caretBox, pixels } from './helpers/images';

/* Issues #861 / #763 - every character a user types is visible. The symbols
 * faces are not loaded at boot: a character no loaded face draws paints a box,
 * the engine names it (`MISSING_GLYPHS`), the font registry fetches the face
 * that has it and the page repaints.
 *
 * The text is typed with real input events (`page.keyboard.insertText`, the
 * hidden textarea's `beforeinput`). The evidence is the page surface read back
 * worker-side (`probePagePixels`: headless Chrome never composites the
 * interactive canvas, CLAUDE.md), between the caret's position before and
 * after the character. */

test.use({ viewport: { width: 1280, height: 900 } });

/** The font files fetched so far. */
function watchFonts(page: Page): string[] {
    const urls: string[] = [];
    page.on('request', (r) => {
        const name = /fonts\/([^/?]+\.ttf)/.exec(r.url())?.[1];
        if (name) urls.push(name);
    });
    return urls;
}

/** Caret at the start of an emptied document. */
async function emptyPage(page: Page): Promise<void> {
    await page.locator('.editor-canvas').first().click({ position: { x: 300, y: 120 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await settle(page);
}

interface Glyph {
    /** Sampled pixels that are not paper. */
    ink: number;
    /** Those of them with a hue. */
    coloured: number;
    /** Whether the middle ninth of the cell holds ink (a box's does not). */
    filled: boolean;
}

/** What is painted between caret x `from` and the caret now, over the
 *  caret's height. */
async function glyphFrom(page: Page, from: number): Promise<Glyph> {
    const caret = (await caretBox(page))!;
    const dpr = await page.evaluate(() => window.devicePixelRatio);
    const N = 24;
    const points = Array.from({ length: N * N }, (_, i) => ({
        x: (from + ((i % N) + 0.5) * ((caret.x - from) / N)) * dpr,
        y: (caret.y + (Math.floor(i / N) + 0.5) * (caret.h / N)) * dpr,
    }));
    const out: Glyph = { ink: 0, coloured: 0, filled: false };
    (await pixels(page, points)).forEach((px, i) => {
        if (!px) return;
        const [r, g, b, a] = px;
        if (a === 0 || Math.min(r, g, b) > 200) return;
        out.ink += 1;
        if (Math.max(r, g, b) - Math.min(r, g, b) > 60) out.coloured += 1;
        const [cx, cy] = [i % N, Math.floor(i / N)];
        if (cx >= 9 && cx < 15 && cy >= 10 && cy < 16) out.filled = true;
    });
    return out;
}

const fontsSettled = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__fontRegistry.settled());

test('a typed check mark brings the symbols face and paints', async ({ page }) => {
    const fonts = watchFonts(page);
    await boot(page);
    expect(fonts.filter((f) => /Symbols|Emoji/.test(f)), 'never at boot').toEqual([]);

    await emptyPage(page);
    await page.keyboard.insertText('ok ');
    const from = (await caretBox(page))!.x;
    await page.keyboard.insertText('\u2714');
    await expect.poll(() => fonts.includes('NotoSansSymbols2-Regular.ttf')).toBe(true);
    await fontsSettled(page);
    /* The caret follows the glyph's own advance without another key. */
    const glyph = await glyphFrom(page, from);
    expect(glyph.ink).toBeGreaterThan(20);
    expect(glyph.filled, 'a check mark, not a box').toBe(true);

    await page.keyboard.insertText(' and \u2717 \u27a2');
    await settle(page);
    await fontsSettled(page);
    expect(fonts.filter((f) => f.includes('Symbols'))).toEqual(['NotoSansSymbols2-Regular.ttf']);
    expect(await documentText(page)).toBe('ok \u2714 and \u2717 \u27a2');
});

test('the face comes back after a crash, for the restored document', async ({ page }) => {
    await boot(page);
    await emptyPage(page);
    await page.keyboard.insertText('x \u2714');
    await settle(page);
    await fontsSettled(page);
    /* Past the idle snapshot (1.5 s): the replayed tail then holds no
       LOAD_FONT, so the face can only come from the recovered engine naming
       the character again. */
    await page.waitForTimeout(2_500);
    await page.evaluate(async () => {
        const w = window as any;
        await w.__engineClient.armTrap(1);
        await w.__dispatch({ type: 'PING' }).catch(() => undefined);
    });
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: 30_000,
    });
    await settle(page);
    await fontsSettled(page);
    expect(await page.evaluate(() => (window as any).__fontRegistry.isLoaded('noto-symbols2'))).toBe(
        true,
    );
    expect(await documentText(page)).toBe('x \u2714');
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowLeft');
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    expect((await glyphFrom(page, from)).filled).toBe(true);
});
