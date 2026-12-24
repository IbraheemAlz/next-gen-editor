import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';
import { crash, eventLog } from './helpers/event-log';
import { caretBox, pixels } from './helpers/images';

/* Issue #909 - the browser's storage keeps what was done to a document, never
 * the font files: each `LOAD_FONT` took a row with the bytes of its face, 3 MB
 * for every start and 11 for the first emoji. The page gives an engine its fonts
 * anew after every start and every crash. */

/** The kinds of the commands in the log, and the bytes in their rows. */
async function logged(page: Page): Promise<{ kinds: string[]; bytes: number }> {
    await eventLog(page); // With everything done so far in it.
    return page.evaluate(
        () =>
            new Promise<{ kinds: string[]; bytes: number }>((resolve, reject) => {
                const weigh = (v: any): number =>
                    ArrayBuffer.isView(v)
                        ? v.byteLength
                        : typeof v === 'object' && v !== null
                          ? Object.values(v).reduce<number>((sum, x) => sum + weigh(x), 0)
                          : typeof v === 'string'
                            ? v.length
                            : 0;
                const open = indexedDB.open('engine-log');
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const rows = open.result.transaction('commands').objectStore('commands').getAll();
                    rows.onsuccess = () => {
                        open.result.close();
                        resolve({
                            kinds: [...new Set(rows.result.map((r) => r.cmd.type as string))],
                            bytes: weigh(rows.result),
                        });
                    };
                };
            }),
    );
}

const fontsSettled = (page: Page): Promise<boolean> =>
    page.evaluate(() => (window as any).__fontRegistry.settled());

/** How many of the sampled pixels in front of the caret have a hue. */
async function coloured(page: Page): Promise<number> {
    const caret = (await caretBox(page))!;
    const dpr = await page.evaluate(() => window.devicePixelRatio);
    const N = 24;
    const points = Array.from({ length: N * N }, (_, i) => ({
        x: (caret.x - ((i % N) + 0.5) * (caret.h / N)) * dpr,
        y: (caret.y + (Math.floor(i / N) + 0.5) * (caret.h / N)) * dpr,
    }));
    return (await pixels(page, points)).filter(
        (px) => px && px[3] > 0 && Math.max(px[0], px[1], px[2]) - Math.min(px[0], px[1], px[2]) > 60,
    ).length;
}

test('neither a start nor an emoji puts a font file into the log', async ({ page }) => {
    await boot(page);
    const start = await logged(page);
    expect(start.kinds).toContain('RENDER_PAGE');
    expect(start.kinds).not.toContain('LOAD_FONT');
    expect(start.kinds).not.toContain('SET_FONT_PRIORITY');
    expect(start.bytes).toBeLessThan(10_000);

    const face = page.waitForRequest(/NotoColorEmoji/);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.insertText('\u{1F600}');
    await face;
    await fontsSettled(page);
    await settle(page);
    expect(await coloured(page), 'a yellow face').toBeGreaterThan(100);
    const typed = await logged(page);
    expect(typed.kinds).toContain('INSERT_TEXT');
    expect(typed.kinds).not.toContain('LOAD_FONT');
    expect(typed.bytes).toBeLessThan(10_000);

    /* The engine after a crash asks the page for the faces the text needs. */
    expect(await crash(page)).toMatchObject({ lostCommands: 0, journalGap: 0 });
    await fontsSettled(page);
    await settle(page);
    expect(await documentText(page)).toBe('\u{1F600}');
    await page.keyboard.press('ArrowRight');
    await settle(page);
    expect(await coloured(page), 'still a yellow face').toBeGreaterThan(100);
});
