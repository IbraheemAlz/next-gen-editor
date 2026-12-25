import { expect, test, type Page } from '@playwright/test';
import { boot, documentText } from './helpers/editor';
import { crash, engineWorker, eventLog } from './helpers/event-log';
import { dispatch, images } from './helpers/images';
import { heavyPng, insertPicture, MIB } from './helpers/large-pictures';

/* Issue #1150 — the pictures of a document in the log a crash is recovered from.
 * Each of the undo steps in a snapshot had all of them: from thirteen megabytes on
 * the browser took no snapshot any more, and after 90 seconds the shell said that
 * the document is not saved for a crash. Each picture is there once now, beside
 * the snapshots. */

test.setTimeout(300_000);

const COLOURS = [
    [200, 40, 40],
    [40, 150, 40],
    [40, 40, 200],
    [190, 150, 30],
] as const;

/** What the log holds, by weight. */
async function weights(page: Page): Promise<{ snapshots: number[]; parts: number[] }> {
    const worker = await engineWorker(page);
    const db = await page.evaluate(
        () => (JSON.parse(sessionStorage.getItem('nge.tab') ?? '{}') as { db?: string }).db,
    );
    return worker.evaluate(
        (name) =>
            new Promise((resolve, reject) => {
                const open = indexedDB.open(name);
                open.onerror = () => reject(open.error);
                open.onsuccess = () => {
                    const tx = open.result.transaction(['snapshots', 'packages']);
                    const all = (store: string) => tx.objectStore(store).getAll();
                    const [snapshots, parts] = [all('snapshots'), all('packages')];
                    const weigh = (rows: { bytes: Uint8Array }[]) =>
                        rows.map((row) => row.bytes.length);
                    tx.oncomplete = () => {
                        open.result.close();
                        resolve({
                            snapshots: weigh(snapshots.result),
                            parts: weigh(parts.result),
                        });
                    };
                };
            }),
        db ?? 'engine-log',
    );
}

/** The middle of each picture, as it is painted. */
async function painted(page: Page): Promise<number[][]> {
    await page.evaluate(() => (window as any).__engineClient.picturesPainted());
    const viewport = { x: 0, y: 0, w: 0, h: 0 };
    const tops: number[] = (await dispatch(page, { type: 'REQUEST_PAINT', viewport })).page_tops;
    const seen: number[][] = [];
    for (const { rect } of await images(page)) {
        const y = rect.y + rect.h / 2;
        const index = tops.findLastIndex((top) => top <= y);
        const [pixel] = await page.evaluate(
            ([i, points]) => (window as any).__engineClient.probePagePixels(i, points),
            [index, [{ x: rect.x + rect.w / 2, y: y - tops[index]! }]] as const,
        );
        seen.push(pixel.slice(0, 3));
    }
    return seen;
}

test('forty megabytes of pictures and ten more edits are stored, and a crash brings all of it back', async ({
    page,
}) => {
    await boot(page);
    for (const [i, colour] of COLOURS.entries()) {
        await insertPicture(page, heavyPng(160, 80, [...colour], 10 * MIB));
        await expect.poll(async () => (await images(page)).length).toBe(i + 1);
        /* Behind it: the next one would take its place. */
        await page.keyboard.press('ArrowRight');
    }
    /* Each a step of its own. */
    for (let i = 0; i < 10; i++) {
        await page.keyboard.press('Enter');
        await page.keyboard.type(`${i}`);
    }
    await expect
        .poll(
            async () => {
                const { commands, snapshots } = await eventLog(page);
                return Math.max(0, ...snapshots) - Math.max(...commands);
            },
            { message: 'a snapshot holds the newest command', timeout: 120_000 },
        )
        .toBe(0);
    await expect(page.locator('[data-kinds*="checkpoint-failing"]')).toHaveCount(0);
    const { snapshots, parts } = await weights(page);
    expect(parts.map((bytes) => Math.floor(bytes / MIB))).toEqual([10, 10, 10, 10]);
    for (const bytes of snapshots) expect(bytes).toBeLessThan(MIB);

    expect(await crash(page)).toMatchObject({
        restored: true,
        tailDropped: false,
        packageLost: false,
        snapshotFallbacks: 0,
        journalGap: 0,
    });
    expect(await painted(page)).toEqual(COLOURS.map((colour) => [...colour]));

    /* The undo steps have their pictures too, and what is stored is not stored
       again. */
    for (let i = 0; i < 6; i++) await page.keyboard.press('ControlOrMeta+z');
    expect(await painted(page)).toHaveLength(4);
    await page.keyboard.type('Z');
    expect((await eventLog(page)).packages).toHaveLength(4);
    expect((await documentText(page)).replace(/\s/g, '')).toMatch(/^0123456Z/);
});
