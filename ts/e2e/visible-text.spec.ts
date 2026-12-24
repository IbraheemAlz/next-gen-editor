import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { snapshotted } from './helpers/event-log';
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

test('emoji are painted in colour; a family is one arrow press and one Backspace', async ({
    page,
}) => {
    const family = '\u{1F468}\u200D\u{1F469}\u200D\u{1F467}';
    const fonts = watchFonts(page);
    await boot(page);
    await emptyPage(page);
    await page.keyboard.insertText('ok ');
    const from = (await caretBox(page))!.x;
    await page.keyboard.insertText('\u{1F600}');
    await expect.poll(() => fonts.includes('NotoColorEmoji-1.ttf')).toBe(true);
    await fontsSettled(page);
    const smile = await glyphFrom(page, from);
    expect(smile.coloured, 'a yellow face').toBeGreaterThan(100);
    expect(fonts.filter((f) => f.includes('Symbols')), 'no other face for it').toEqual([]);

    await page.keyboard.insertText(`${family}!`);
    await settle(page);
    const end = (await caretBox(page))!.x;
    await page.keyboard.press('ArrowLeft');
    const after = (await caretBox(page))!.x;
    await page.keyboard.press('ArrowLeft');
    const before = (await caretBox(page))!.x;
    await page.keyboard.press('ArrowRight');
    expect((await caretBox(page))!.x, 'one press each way').toBe(after);
    expect(after).toBeLessThan(end);
    /* Noto draws a family as black silhouettes. */
    expect((await glyphFrom(page, before)).ink).toBeGreaterThan(100);

    /* Saved and opened again: the same characters, the same picture. */
    const saved = await page.evaluate(async () => {
        const w = window as any;
        const out = await w.__dispatch({ type: 'SAVE_DOCUMENT', format: 'docx' });
        return w.__dispatch({
            type: 'OPEN_DOCUMENT',
            bytes: out.bytes,
            format: 'docx',
            name: 'emoji.docx',
        });
    });
    expect(saved.type).toBe('DOCUMENT_LOADED');
    await settle(page);
    expect(await documentText(page)).toBe(`ok \u{1F600}${family}!`);
    await page.locator('.editor-canvas').first().click({ position: { x: 300, y: 120 } });
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.press('ArrowLeft');
    expect((await glyphFrom(page, before)).ink).toBeGreaterThan(100);
    await page.keyboard.press('Backspace');
    expect((await glyphFrom(page, from)).coloured).toBeGreaterThan(100);
    expect(await documentText(page)).toBe('ok \u{1F600}!');

    /* A plain check mark beside an emoji is still text. (`documentText`
       leaves everything selected.) */
    await page.keyboard.press('ArrowRight');
    const mark = (await caretBox(page))!.x;
    await page.keyboard.insertText('\u2714');
    await expect.poll(() => fonts.includes('NotoSansSymbols2-Regular.ttf')).toBe(true);
    await fontsSettled(page);
    expect((await glyphFrom(page, mark)).ink).toBeGreaterThan(20);
    await expect(page.locator('[data-kind="missing-font"]')).toHaveCount(0);
    expect(await documentText(page)).toBe('ok \u{1F600}!\u2714');
});

test('a mathematical symbol in ordinary text is drawn, by one more face', async ({ page }) => {
    const fonts = watchFonts(page);
    await boot(page);
    expect(fonts.filter((f) => f.includes('Math')), 'never at boot').toEqual([]);
    await emptyPage(page);
    await page.keyboard.insertText('x ');
    const from = (await caretBox(page))!;
    await page.keyboard.insertText('\u2208');
    await expect.poll(() => fonts.includes('DejaVuMathTeXGyre.ttf')).toBe(true);
    await fontsSettled(page);
    const glyph = await glyphFrom(page, from.x);
    expect(glyph.ink).toBeGreaterThan(20);
    expect(glyph.filled, 'the bar of the sign, not a box').toBe(true);
    expect((await caretBox(page))!.h, 'the line stays as it is').toBe(from.h);

    await page.keyboard.insertText(' \u211d \u21d2 y');
    await settle(page);
    await fontsSettled(page);
    expect(fonts.filter((f) => /Math|Symbols|Emoji/.test(f))).toEqual(['DejaVuMathTeXGyre.ttf']);
    await expect(page.locator('[data-kind="missing-font"]')).toHaveCount(0);
    expect(await documentText(page)).toBe('x \u2208 \u211d \u21d2 y');
});

test('text in a script no font here has is named, and kept', async ({ page }) => {
    await boot(page);
    await emptyPage(page);
    const notice = page.locator('.nge-recovery-banner [data-kind="missing-font"]');
    await page.keyboard.insertText('ok \u0645\u0631\u062d\u0628\u0627 \u2714 ');
    await settle(page);
    await fontsSettled(page);
    await expect(notice).toHaveCount(0);

    await page.keyboard.insertText('\u4e2d');
    await expect(notice).toContainText('This document has Chinese text.');
    await expect(notice).toContainText('the text itself is kept and saved');
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(notice).toHaveCount(0);
    /* More of the same is not news; another script is. */
    await page.keyboard.insertText('\u6587');
    await settle(page);
    await expect(notice).toHaveCount(0);
    await page.keyboard.insertText('\u0e01');
    await expect(notice).toContainText('Chinese and Thai text');
    expect(await documentText(page)).toContain('\u4e2d\u6587\u0e01');

    /* The notice is about the open document. */
    const open = (text: string) =>
        page.evaluate(
            (t) =>
                (window as any).__dispatch({
                    type: 'OPEN_DOCUMENT',
                    bytes: new TextEncoder().encode(t),
                    format: 'plain_text',
                    name: 'other.txt',
                }),
            text,
        );
    await open('\u6f22\u5b57\u304b\u306a');
    await expect(notice).toContainText('This document has Japanese text.');
    await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
    await expect(notice).toHaveCount(0);
    await open('\u304b\u306a');
    await expect(notice, 'another document').toContainText('Japanese text');
    await open('plain');
    await expect(notice).toHaveCount(0);
    await open('\u304b\u306a');
    await expect(notice).toContainText('Japanese text');
    await page.evaluate(() => (window as any).__dispatch({ type: 'CLOSE_DOCUMENT' }));
    await expect(notice, 'File > New').toHaveCount(0);
});

test('the face comes back after a crash, for the restored document', async ({ page }) => {
    const fonts = watchFonts(page);
    await boot(page);
    await emptyPage(page);
    /* The Arabic boot face lacks the trade mark sign, the Latin one has it. */
    await page.keyboard.insertText('x \u0633\u0644\u0627\u0645 \u2122 \u2714');
    await settle(page);
    await fontsSettled(page);
    /* With a snapshot the replayed tail holds no LOAD_FONT, so the face can
       only come from the recovered engine naming the character again. */
    await snapshotted(page);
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
    expect(await documentText(page)).toBe('x \u0633\u0644\u0627\u0645 \u2122 \u2714');
    /* Read before all its boot faces were back: no false alarm about that,
       and no emoji file (2 MB) for a sign the next boot face has. */
    await expect(page.locator('[data-kind="missing-font"]')).toHaveCount(0);
    expect(fonts.filter((f) => f.includes('Emoji'))).toEqual([]);
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowLeft');
    const from = (await caretBox(page))!.x;
    await page.keyboard.press('End');
    expect((await glyphFrom(page, from)).filled).toBe(true);
});
