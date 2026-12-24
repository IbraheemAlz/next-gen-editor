import { test, expect, type Page } from '@playwright/test';
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { boot, burst, documentText, settle, viewportScroll } from './helpers/editor';
import {
    GREEN,
    RED,
    caretBox,
    clickRect,
    clientPoint,
    dispatch,
    expectPainted,
    images,
    insertPng,
    pixels,
    textWithPictures,
    waitForImages,
    type Img,
} from './helpers/images';

/* Issues #506 (items 1 and 3) and #554 — a picture inserted through the
 * toolbar's file input, the way a user does it:
 *
 *   1. it PAINTS its pixels (the worker decoded its bytes and registered the
 *      bitmap; before, `INSERT_IMAGE` never triggered the decode and the
 *      renderer drew the flat grey placeholder for the rest of the session);
 *   2. a click selects it (handles, no caret — object selection REPLACES the
 *      caret); Delete / Backspace remove it in one undoable edit, and the
 *      undo brings it back painted;
 *   3. Left / Right collapse the selection to a caret at the picture's own
 *      line (visual left / right edge); Up / Down walk from that line, so Up
 *      lands in the table's LAST row, never its first;
 *   4. typing with the picture selected inserts AFTER it, the picture is
 *      kept (issue #780: Word for the web acts behind the picture; the
 *      full matrix - Insert Picture, a letter, Enter, Delete, Left / Right
 *      + a marker, one synchronous burst - is the last describe block).
 *
 * Evidence is engine truth (`GET_IMAGE_RECTS`, the selection events) plus the
 * worker-side pixel read-back `probePagePixels` — headless Chrome never
 * composites the interactive canvas (CLAUDE.md), so a screenshot would be
 * blank. The click and key presses go through the REAL shell: `pointer.ts`
 * -> `selectImageByPoint` -> `ImageHandlesOverlay`, and the hidden
 * textarea's `onKeyDown`. The flows around the selection (selected after
 * insert, copy / cut, the caret flash, entering a text box) are
 * `image-selection-flows.spec.ts`. */

test.use({ viewport: { width: 1280, height: 1400 } });

/** `above`, a 2 x 3 table, and an empty paragraph with the caret in it. */
async function seed(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
        await d({ type: 'SELECT_ALL' });
        await d({ type: 'INSERT_TEXT', at: undefined, text: 'above' });
        const t = await d({
            type: 'INSERT_TABLE',
            at: { steps: [{ kind: 'BLOCK', idx: 1 }] },
            rows: 2,
            cols: 3,
        });
        if (t.type === 'ERROR') throw new Error(`INSERT_TABLE: ${t.message}`);
        await d({ type: 'MOVE_CARET', direction: 'DocEnd', extend: false });
        /* Every SELECTION_CHANGED, for the caret assertions. */
        const log: any[] = [];
        (window as any).__selLog = log;
        (window as any).__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') log.push(e);
        });
    });
}

/** Park the engine's caret at the very top of the document, far from the
 *  picture. Object selection is shell-side: the engine's caret stays where
 *  it was, and a key that fell through to it (the pre-#554 behaviour) acted
 *  THERE - Delete ate the first letter of `above`, Up / Left stayed in it.
 *  Right after an insert the caret sits just after the picture, which would
 *  make Backspace and the arrows pass by accident. */
async function parkCaretAtTop(page: Page): Promise<void> {
    await dispatch(page, { type: 'MOVE_CARET', direction: 'DocHome', extend: false });
}

/** A real click on the picture's centre (caret parked at the top first). */
async function clickPicture(page: Page, r: Img['rect']): Promise<void> {
    await parkCaretAtTop(page);
    await clickRect(page, r);
    await expect(page.locator('.image-handles')).toHaveCount(1);
}

/** The engine's last reported caret address. */
async function lastCaret(page: Page): Promise<{ block: number; row?: number }> {
    await settle(page);
    return page.evaluate(() => {
        const log = (window as any).__selLog as any[];
        const steps = log[log.length - 1].range.end.path.steps as any[];
        const cell = steps.find((s) => s.kind === 'CELL');
        return { block: steps[0].idx as number, row: cell?.row as number | undefined };
    });
}

test.describe('an inserted picture (#506, #554)', () => {
    test.beforeEach(async ({ page }) => {
        await boot(page);
        await seed(page);
    });

    test('paints its pixels, selects without a caret, deletes with Delete and undoes back painted', async ({
        page,
    }) => {
        await insertPng(page, RED);
        const [img] = await waitForImages(page, 1);
        /* Bytes reached the worker's image cache: the picture is its own
           colour, not the placeholder's flat grey (221, 221, 221). */
        await expectPainted(page, img!.rect, RED);
        const grey = await pixels(page, [{ x: img!.rect.x + 5, y: img!.rect.y + 5 }]);
        expect(grey[0]?.slice(0, 3)).not.toEqual([221, 221, 221]);

        await clickPicture(page, img!.rect);
        /* Object selection replaces the caret. */
        expect(await caretBox(page)).toBeNull();

        await page.keyboard.press('Delete');
        await expect(page.locator('.image-handles')).toHaveCount(0);
        expect(await waitForImages(page, 0)).toEqual([]);
        /* The key did not also eat a letter at the parked caret. */
        expect(await documentText(page)).toContain('above');
        /* The caret is back, at the picture's old anchor. */
        const back = await caretBox(page);
        expect(back).not.toBeNull();

        /* ONE undo brings the picture back, and painted (the bitmap was
           registered once and survives the delete). */
        await page.keyboard.press('Control+z');
        const [again] = await waitForImages(page, 1);
        await expectPainted(page, again!.rect, RED);
    });

    test('Backspace deletes the selected picture too', async ({ page }) => {
        await insertPng(page, RED);
        const [img] = await waitForImages(page, 1);
        await clickPicture(page, img!.rect);
        await page.keyboard.press('Backspace');
        await waitForImages(page, 0);
        expect(await documentText(page)).toContain('above');
    });

    test('a click then Delete in one synchronous burst resolves against the shell-side selection', async ({
        page,
    }) => {
        await insertPng(page, RED);
        const [img] = await waitForImages(page, 1);
        await parkCaretAtTop(page);
        await burst(page, [
            { pointerdown: { x: img!.rect.x + img!.rect.w / 2, y: img!.rect.y + img!.rect.h / 2 } },
            { pointerup: true },
            { key: 'Delete' },
        ]);
        await settle(page);
        await waitForImages(page, 0);
    });

    test('Left / Right collapse to a caret at the picture\'s edges, in its own line', async ({
        page,
    }) => {
        await insertPng(page, RED);
        const [img] = await waitForImages(page, 1);
        const r = img!.rect;
        for (const [key, edgeX] of [
            ['ArrowLeft', r.x],
            ['ArrowRight', r.x + r.w],
        ] as const) {
            await clickPicture(page, r);
            await page.keyboard.press(key);
            await expect(page.locator('.image-handles')).toHaveCount(0);
            const c = await caretBox(page);
            expect(c, `${key}: caret drawn`).not.toBeNull();
            /* In the picture's line - never up in the table above it. */
            expect(c!.y + c!.h, `${key}: caret reaches the picture's line`).toBeGreaterThan(r.y);
            expect(c!.y, `${key}: caret starts inside the picture's line`).toBeLessThan(r.y + r.h);
            /* At the visual edge in the direction of travel, whatever the
               paragraph's direction. */
            expect(Math.abs(c!.x - edgeX), `${key}: caret x ${c!.x} vs edge ${edgeX}`).toBeLessThan(4);
            expect((await lastCaret(page)).block, `${key}: caret in the picture's paragraph`).toBe(2);
        }
    });

    test('Up from the selected picture lands in the table\'s last row, Down stays in its line', async ({
        page,
    }) => {
        await insertPng(page, RED);
        const [img] = await waitForImages(page, 1);
        const r = img!.rect;

        await clickPicture(page, r);
        await page.keyboard.press('ArrowDown');
        /* Nothing below the picture's paragraph: the caret stays in it. */
        expect((await lastCaret(page)).block).toBe(2);
        const down = await caretBox(page);
        expect(down!.y + down!.h).toBeGreaterThan(r.y);

        await clickPicture(page, r);
        await page.keyboard.press('ArrowUp');
        const up = await lastCaret(page);
        expect(up.block, 'the table').toBe(1);
        expect(up.row, 'the table\'s LAST row (2 rows), not its first').toBe(1);
        const c = await caretBox(page);
        expect(c!.y + c!.h, 'above the picture').toBeLessThanOrEqual(r.y + 1);
    });

    test('typing with the picture selected inserts after it and keeps the picture (#780)', async ({
        page,
    }) => {
        await insertPng(page, RED);
        const [img] = await waitForImages(page, 1);
        expect(img!.at).toBe(0);
        await clickPicture(page, img!.rect);
        await page.keyboard.type('x');
        await settle(page);
        const [after] = await waitForImages(page, 1);
        /* 'x' went in BEHIND the picture's sentinel: the picture is still
           at byte 0, nothing replaced it. */
        expect(after!.at).toBe(0);
        /* This document has a table, so the helper's line = block mapping
           does not apply (and the text leaves pictures out, #579): the
           picture's paragraph is the LAST block and holds just the `x`. */
        expect((await documentText(page)).split('\n').at(-1)).toBe('x');
        await expectPainted(page, after!.rect, RED);
    });

    test('after an undone insert, a DIFFERENT picture under the re-minted key paints its own pixels', async ({
        page,
    }) => {
        await insertPng(page, RED);
        const [first] = await waitForImages(page, 1);
        await expectPainted(page, first!.rect, RED);
        await page.keyboard.press('Control+z');
        await waitForImages(page, 0);
        await insertPng(page, GREEN);
        const [second] = await waitForImages(page, 1);
        /* The engine mints `nge_img_1` again; the cache still holds the red
           bitmap under that key. */
        expect(second!.media_key).toBe(first!.media_key);
        await expectPainted(page, second!.rect, GREEN);
    });
    /* The recovered engine is a fresh one: its image cache starts empty and
       its document comes back from the event log (the logged INSERT_IMAGE in
       the replayed tail, or the snapshot that holds the picture's bytes). */
    for (const withSnapshot of [false, true]) {
        test(`a picture inserted before a worker trap paints after recovery (${
            withSnapshot ? 'snapshot + tail' : 'tail only'
        })`, async ({ page }) => {
            test.setTimeout(60_000);
            await insertPng(page, RED);
            const [img] = await waitForImages(page, 1);
            await expectPainted(page, img!.rect, RED);
            /* The worker's idle snapshot fires 1.5 s after the last logged
               command. */
            if (withSnapshot) await page.waitForTimeout(2_500);
            await page.evaluate(async () => {
                const w = window as any;
                w.__recovered = false;
                await w.__engineClient.armTrap(1);
                await w.__dispatch({ type: 'PING' }).catch(() => undefined);
                for (let i = 0; i < 600 && w.__recovered !== true; i++) {
                    await new Promise((r) => setTimeout(r, 50));
                }
            });
            expect(await page.evaluate(() => (window as any).__recovered)).toBe(true);
            const info = await page.evaluate(() => (window as any).__engineClient.lastRecovery);
            expect(info.restored, 'base snapshot restored').toBe(withSnapshot);
            const [again] = await waitForImages(page, 1);
            await expectPainted(page, again!.rect, RED);
        });
    }
});

/* Issue #780 — Word for the web acts AFTER a selected picture (oracle epic
 * #733, K1 / K2 / K3, verified live): paragraph `xx`, Insert Picture at the
 * caret, type `yy` -> `xx` · picture · `yy`; then with the picture selected
 * a letter `Z` goes behind it (`xx` · picture · `Zyy`, the picture is kept),
 * Enter breaks the paragraph behind it (the picture stays with `xx`, `yy`
 * moves down), Delete removes it, Left / Right put the caret at its edges.
 * The old rule (#554) put the caret BEFORE the picture for typing / Enter.
 *
 * Every step is a REAL input: the picture enters through the toolbar's file
 * input, a mouse click selects it, keys go through the hidden textarea's
 * `onKeyDown` -> `beforeinput`. The engine's caret is parked at the very top
 * before each click: a key that fell through to it would type in front of
 * `xx`, which is what tells "the plan placed the caret behind the picture"
 * from "the caret happened to be there". `__dispatch` only seeds and reads. */
test.describe('with a picture selected, typing and Enter act AFTER it (#780)', () => {
    const PIC = '\u{FFFC}';

    test.beforeEach(async ({ page }) => {
        await boot(page);
        await page.evaluate(async () => {
            const d = (c: unknown): Promise<any> => (window as any).__dispatch(c);
            await d({ type: 'SELECT_ALL' });
            await d({ type: 'INSERT_TEXT', at: undefined, text: 'xx' });
        });
    });

    /** `xx` · picture · `yy`, typed exactly as the issue's steps: Insert
     *  Picture at the caret (end of `xx`), then `yy` with NO click in
     *  between - the inserted picture is object-selected (#506). */
    async function xxPictureYy(page: Page): Promise<Img> {
        await insertPng(page, RED);
        await waitForImages(page, 1);
        await expect(page.locator('.image-handles')).toHaveCount(1);
        await page.keyboard.type('yy');
        await settle(page);
        const [img] = await waitForImages(page, 1);
        await expect(page.locator('.image-handles')).toHaveCount(0);
        return img!;
    }

    test('Insert Picture leaves the caret AFTER the new picture: `yy` lands behind it', async ({
        page,
    }) => {
        const img = await xxPictureYy(page);
        expect(await textWithPictures(page)).toBe(`xx${PIC}yy`);
        expect(img.at, 'the picture kept its place after `xx`').toBe(2);
        await expectPainted(page, img.rect, RED);
        expect(await caretBox(page)).not.toBeNull();
    });

    test('a letter goes behind the selected picture and the picture is kept', async ({ page }) => {
        const img = await xxPictureYy(page);
        await clickPicture(page, img.rect);
        await page.keyboard.type('Z');
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xx${PIC}Zyy`);
        const [kept] = await waitForImages(page, 1);
        expect(kept!.at, 'not replaced, not moved').toBe(2);
        await expectPainted(page, kept!.rect, RED);
        await expect(page.locator('.image-handles')).toHaveCount(0);
        /* The caret is drawn behind the `Z`, i.e. right of the picture. */
        const c = await caretBox(page);
        expect(c, 'caret drawn').not.toBeNull();
        expect(c!.x, 'right of the picture').toBeGreaterThan(kept!.rect.x + kept!.rect.w);
    });

    test('Enter breaks the paragraph behind the picture: it stays with `xx`, `yy` moves down', async ({
        page,
    }) => {
        const img = await xxPictureYy(page);
        await clickPicture(page, img.rect);
        await page.keyboard.press('Enter');
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xx${PIC}\nyy`);
        const [kept] = await waitForImages(page, 1);
        expect(kept!.at, 'still in the paragraph with `xx`').toBe(2);
        await expectPainted(page, kept!.rect, RED);
        /* ONE undo takes the break back. */
        await page.keyboard.press('Control+z');
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xx${PIC}yy`);
        await waitForImages(page, 1);
    });

    test('Delete removes the picture (unchanged)', async ({ page }) => {
        const img = await xxPictureYy(page);
        await clickPicture(page, img.rect);
        await page.keyboard.press('Delete');
        await waitForImages(page, 0);
        expect(await documentText(page)).toBe('xxyy');
    });

    test('Left / Right put the caret at the picture\'s edges: a marker letter lands before / after it (unchanged)', async ({
        page,
    }) => {
        const img = await xxPictureYy(page);
        await clickPicture(page, img.rect);
        await page.keyboard.press('ArrowLeft');
        await page.keyboard.type('L');
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xxL${PIC}yy`);

        const [moved] = await waitForImages(page, 1);
        await clickPicture(page, moved!.rect);
        await page.keyboard.press('ArrowRight');
        await page.keyboard.type('R');
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xxL${PIC}Ryy`);
    });

    /* The click's shell-side selection and the key that follows it are
       resolved synchronously, ahead of the `beforeinput` the same key
       causes: with the planner's commands deferred by even a task, the `Z`
       would be inserted at the parked caret (in front of `xx`). */
    test('a click, a letter and Enter in ONE synchronous burst still act behind the picture', async ({
        page,
    }) => {
        const img = await xxPictureYy(page);
        const r = img.rect;
        const centre = { x: r.x + r.w / 2, y: r.y + r.h / 2 };
        await parkCaretAtTop(page);
        await burst(page, [
            { pointerdown: centre },
            { pointerup: true },
            { key: 'Z' },
            'Z',
        ]);
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xx${PIC}Zyy`);

        const [again] = await waitForImages(page, 1);
        const c2 = { x: again!.rect.x + again!.rect.w / 2, y: again!.rect.y + again!.rect.h / 2 };
        await parkCaretAtTop(page);
        await burst(page, [
            { pointerdown: c2 },
            { pointerup: true },
            { key: 'Enter' },
            'ENTER',
        ]);
        await settle(page);
        expect(await textWithPictures(page)).toBe(`xx${PIC}\nZyy`);
        const [kept] = await waitForImages(page, 1);
        expect(kept!.at).toBe(2);
    });
});

/* Issue #789 — the keys Word for the web was measured for on 2026-12-24,
 * three lines `aa` · picture · `bb`, each picture selected with a click:
 * Tab / Shift+Tab select the next / previous picture and insert nothing,
 * PageUp / PageDown keep it selected (the view scrolls), Ctrl+V replaces it
 * and one Ctrl+Z brings it back selected. Real keys; the engine's caret is
 * parked at the top before each click, so a key that fell through to it
 * would show in front of the first `aa`. */
test.describe('with a picture selected, Tab, PageDown and Ctrl+V act on the picture (#789)', () => {
    const PIC = '\u{FFFC}';
    const PIC_BYTES = 3;
    const LINES = [`a1${PIC}b1`, `a2${PIC}b2`, `a3${PIC}b3`];

    test.beforeEach(async ({ page, context }) => {
        test.setTimeout(90_000);
        await context.grantPermissions(['clipboard-read', 'clipboard-write']);
        await boot(page);
        await page.locator('textarea[data-nge-hidden-input]').focus();
        for (const n of [1, 2, 3]) {
            if (n > 1) await page.keyboard.press('Enter');
            else await dispatch(page, { type: 'SELECT_ALL' });
            await page.keyboard.type(`a${n}`);
            await settle(page);
            await insertPng(page, n === 2 ? GREEN : RED, { width: 120, height: 60 });
            await waitForImages(page, n);
            await expect(page.locator('.image-handles')).toHaveCount(1);
            await page.keyboard.type(`b${n}`);
            await settle(page);
        }
        expect(await textWithPictures(page)).toBe(LINES.join('\n'));
    });

    /** Which picture (index in document order) wears the handles, by place. */
    async function selected(page: Page): Promise<number> {
        await settle(page);
        const box = await page.locator('.image-handles').boundingBox();
        if (!box) return -1;
        const list = await images(page);
        for (const [i, im] of list.entries()) {
            const p = await clientPoint(page, im.rect.x, im.rect.y);
            if (Math.abs(p.x - box.x) < 3 && Math.abs(p.y - box.y) < 3) return i;
        }
        return -1;
    }

    test('Tab / Shift+Tab select the next / previous picture, insert nothing, and stop at the ends', async ({
        page,
    }) => {
        await clickPicture(page, (await images(page))[0]!.rect);
        expect(await selected(page)).toBe(0);
        const depth = async (): Promise<number> =>
            (await dispatch(page, { type: 'REQUEST_STATS' })).undo_stack_depth as number;
        const steps = await depth();
        for (const [key, want] of [
            ['Tab', 1],
            ['Tab', 2],
            ['Tab', 2],
            ['Shift+Tab', 1],
            ['Shift+Tab', 0],
            ['Shift+Tab', 0],
            ['Tab', 1],
        ] as const) {
            await page.keyboard.press(key);
            expect(await selected(page), key).toBe(want);
            expect(await caretBox(page), 'no caret').toBeNull();
        }
        expect(await depth(), 'no edit').toBe(steps);
        /* The next key acts on the picture that is selected NOW. */
        await page.keyboard.type('Z');
        await settle(page);
        expect(await textWithPictures(page)).toBe([LINES[0], `a2${PIC}Zb2`, LINES[2]].join('\n'));
    });

    test('Tab reaches a picture on a page that is not laid out yet, and brings it into view', async ({
        page,
    }) => {
        /* 300 lines with a picture in the first and in the last one, saved and
           opened again: only the first pages are laid out. */
        await dispatch(page, { type: 'SELECT_ALL' });
        await dispatch(page, {
            type: 'PASTE_PLAIN',
            text: Array.from({ length: 300 }, (_, i) => `line ${i}`).join('\n'),
        });
        for (const [i, direction] of (['DocHome', 'DocEnd'] as const).entries()) {
            await page.keyboard.press('Escape');
            await dispatch(page, { type: 'MOVE_CARET', direction, extend: false });
            await settle(page);
            await insertPng(page, RED, { width: 120, height: 60 });
            await waitForImages(page, i + 1);
        }
        await page.evaluate(async () => {
            const d = (window as any).__dispatch;
            const saved = await d({ type: 'SAVE_DOCX' });
            const evt = await d({ type: 'LOAD_DOCX', bytes: saved.bytes });
            if (evt.type === 'ERROR') throw new Error(evt.message);
        });
        const [first] = await waitForImages(page, 1);
        await clickRect(page, first!.rect);
        await expect(page.locator('.image-handles')).toHaveCount(1);

        await page.keyboard.press('Tab');
        const last = page.locator('.editor-page:not([data-page-index="0"]) .image-handles');
        await expect(last).toHaveCount(1, { timeout: 30_000 });
        const seen = async (): Promise<boolean> =>
            page.evaluate(() => {
                const v = document.querySelector('.editor-viewport')!.getBoundingClientRect();
                const h = document.querySelector('.image-handles')!.getBoundingClientRect();
                return h.top >= v.top && h.bottom <= v.bottom;
            });
        await expect.poll(seen, { message: 'the picture is in view' }).toBe(true);
        expect((await viewportScroll(page)).scrollTop).toBeGreaterThan(1_000);
        await page.keyboard.press('Shift+Tab');
        await expect(
            page.locator('.editor-page[data-page-index="0"] .image-handles'),
        ).toHaveCount(1);
        await expect.poll(seen, { message: 'and back' }).toBe(true);
    });

    test('PageDown / PageUp scroll the view, the picture stays selected', async ({ page }) => {
        await page.setViewportSize({ width: 1280, height: 640 });
        await clickPicture(page, (await images(page))[1]!.rect);
        const top = (): Promise<number> => viewportScroll(page).then((v) => v.scrollTop);
        const start = await top();
        await page.keyboard.press('PageDown');
        const { scrollTop: down, clientHeight } = await viewportScroll(page);
        expect(down - start, 'about a page').toBeGreaterThan(clientHeight / 2);
        expect(await selected(page)).toBe(1);
        await page.keyboard.press('PageUp');
        expect(await top()).toBeLessThan(down);
        expect(await selected(page)).toBe(1);
        expect(await caretBox(page)).toBeNull();
        await page.keyboard.type('Z');
        await settle(page);
        expect(await textWithPictures(page)).toBe([LINES[0], `a2${PIC}Zb2`, LINES[2]].join('\n'));
    });

    test('Ctrl+V and Ctrl+Shift+V replace the picture; one Ctrl+Z brings it back selected', async ({
        page,
    }) => {
        for (const [chord, html] of [
            ['Control+v', false],
            ['Control+v', true],
            ['Control+Shift+v', true],
        ] as const) {
            const name = `${chord}${html ? ' (HTML)' : ''}`;
            await page.evaluate(async (rich) => {
                const flavour = (type: string, text: string): Record<string, Blob> => ({
                    [type]: new Blob([text], { type }),
                });
                await navigator.clipboard.write([
                    new ClipboardItem({
                        ...flavour('text/plain', 'new'),
                        ...(rich ? flavour('text/html', '<b>new</b>') : {}),
                    }),
                ]);
            }, html);
            const second = (await images(page))[1]!;
            await clickPicture(page, second.rect);
            await page.keyboard.press(chord);
            await waitForImages(page, 2);
            await expect(page.locator('.image-handles'), name).toHaveCount(0);
            await expect.poll(() => caretBox(page), `${name}: a caret`).not.toBeNull();
            /* Typing goes on behind the pasted text. */
            await page.keyboard.type('Z');
            await settle(page);
            await page.keyboard.press('Backspace');
            expect(await textWithPictures(page), name).toBe([LINES[0], 'a2newb2', LINES[2]].join('\n'));

            /* The `Z`, its Backspace, then the paste: one step. */
            for (let i = 0; i < 3; i++) await page.keyboard.press('Control+z');
            const back = await waitForImages(page, 3);
            await expectPainted(page, back[1]!.rect, GREEN);
            await expect(page.locator('.image-handles'), `${name}: selected again`).toHaveCount(1);
            expect(await selected(page), name).toBe(1);
            expect(await textWithPictures(page), name).toBe(LINES.join('\n'));
        }
    });

    /** A screenshot-like clipboard: a square picture and no text. */
    async function copyScreenshot(page: Page, color: string, side: number): Promise<void> {
        await page.evaluate(
            async ({ color, side }) => {
                const canvas = document.createElement('canvas');
                canvas.width = side;
                canvas.height = side;
                const g = canvas.getContext('2d')!;
                g.fillStyle = color;
                g.fillRect(0, 0, side, side);
                const blob = await new Promise<Blob>((r) => canvas.toBlob((b) => r(b!), 'image/png'));
                await navigator.clipboard.write([new ClipboardItem({ 'image/png': blob })]);
            },
            { color, side },
        );
    }

    /* Two screenshots in a row: the first one wears the handles because it was
       just put in (#506), and the second paste must not take its place. Word's
       caret is behind a new picture (K1). Between the pastes nothing reads the
       text: `textWithPictures` selects the whole document, which a paste still
       on its way would replace. */
    test('a picture that was only just put in is kept: the next paste goes behind it', async ({
        page,
    }) => {
        const handles = page.locator('.image-handles');
        const lastLine = page.locator('.a11y-mirror p').last();
        await page.keyboard.press('Control+End');
        await copyScreenshot(page, RED, 80);
        await page.keyboard.press('Control+v');
        await waitForImages(page, 4);
        await expect(handles).toHaveCount(1);
        await copyScreenshot(page, GREEN, 40);
        await page.keyboard.press('Control+v');
        const pasted = (await waitForImages(page, 5)).slice(3).sort((a, b) => a.at - b.at);
        expect(pasted.map((im) => Math.round((im.width_emu * 96) / 914_400))).toEqual([80, 40]);
        await expectPainted(page, pasted[0]!.rect, RED);
        await expectPainted(page, pasted[1]!.rect, GREEN);

        /* Text goes behind it as well. */
        await page.evaluate(() => navigator.clipboard.writeText('T'));
        await page.keyboard.press('Control+v');
        await expect(lastLine).toContainText('T');
        await expect(handles).toHaveCount(0);
        expect(await caretBox(page), 'the caret is back').not.toBeNull();

        /* And behind a picture from the toolbar, pasted unformatted. */
        await insertPng(page, RED, { width: 120, height: 60 });
        await waitForImages(page, 6);
        await expect(handles).toHaveCount(1);
        await page.evaluate(() => navigator.clipboard.writeText('U'));
        await page.keyboard.press('Control+Shift+v');
        await expect(lastLine).toContainText('U');
        const all = [LINES[0], LINES[1], `a3${PIC}b3${PIC}${PIC}T${PIC}U`].join('\n');
        expect(await textWithPictures(page)).toBe(all);

        /* Clicked, that same picture is replaced. */
        const toolbar = (await images(page)).find((im) => im.at === 'a3b3T'.length + 3 * PIC_BYTES);
        await clickPicture(page, toolbar!.rect);
        await page.keyboard.press('Control+v');
        await waitForImages(page, 5);
        expect(await textWithPictures(page)).toBe(all.replace(`T${PIC}U`, 'TUU'));
    });

    test('a pasted picture takes the selected one\'s place; an empty clipboard changes nothing', async ({
        page,
    }) => {
        await page.evaluate(() => navigator.clipboard.writeText(''));
        await clickPicture(page, (await images(page))[1]!.rect);
        await page.keyboard.press('Control+v');
        expect(await selected(page), 'nothing to paste: still selected').toBe(1);
        expect(await textWithPictures(page)).toBe(LINES.join('\n'));

        await copyScreenshot(page, RED, 80);
        await page.keyboard.press('Control+v');
        await expect
            .poll(async () => (await images(page))[1]?.width_emu)
            .toBe(Math.round((80 / 96) * 914_400));
        const list = await waitForImages(page, 3);
        await expectPainted(page, list[1]!.rect, RED);
        expect(await textWithPictures(page), 'in its place').toBe(LINES.join('\n'));
        await page.keyboard.press('Control+z');
        await expect
            .poll(async () => (await images(page))[1]?.width_emu)
            .toBe(Math.round((120 / 96) * 914_400));
    });

    /* The selection of the sentinel, the paste and the letter behind it are
       posted in one task: with the first deferred, the text would go in at
       the parked caret and the picture would stay. */
    test('a click, a paste and a letter in ONE synchronous burst replace the picture', async ({
        page,
    }) => {
        const r = (await images(page))[1]!.rect;
        await parkCaretAtTop(page);
        await burst(page, [
            { pointerdown: { x: r.x + r.w / 2, y: r.y + r.h / 2 } },
            { pointerup: true },
            { key: 'v', code: 'KeyV', ctrl: true },
            { paste: 'new' },
            { key: 'Z', types: 'Z' },
        ]);
        await settle(page);
        expect(await textWithPictures(page)).toBe([LINES[0], 'a2newZb2', LINES[2]].join('\n'));
    });
});

/* A picture inside a text box (#206) is addressed by a story-rooted path, and
 * `DeleteRange` is body-only, so Delete on it goes through the story: select
 * the sentinel there, then delete the selection - only while the engine is
 * EDITING that box (#554). Issue #506: a click on the picture from OUTSIDE its
 * box enters the box and selects the picture in one go, so Delete works from
 * there too (the race and nested cases are in `image-selection-flows.spec.ts`). */
test.describe('a picture inside a text box (#554, #506)', () => {
    const FIXTURE = fileURLToPath(
        new URL('../../crates/format-docx/tests/fixtures/text_box_pictures.docx', import.meta.url),
    );

    test('Delete removes it, whether its box was being edited or entered by the click itself', async ({
        page,
    }) => {
        test.setTimeout(90_000);
        await boot(page);
        const bytes = Array.from(readFileSync(FIXTURE));
        const scale = await page.evaluate(async (arr: number[]) => {
            const d = (cmd: unknown): Promise<any> => (window as any).__dispatch(cmd);
            const top = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
            const loaded = await d({ type: 'LOAD_DOCX', bytes: new Uint8Array(arr) });
            if (loaded.type === 'ERROR') throw new Error(loaded.message);
            const sel = await d({ type: 'SET_SELECTION', range: { start: top, end: top }, caret: top });
            /* The editing story of every SELECTION_CHANGED (no SELECT_ALL
               probe, which would move the selection). */
            const w = window as any;
            w.__editing = null;
            w.__engineClient.subscribe((e: any) => {
                if (e.type === 'SELECTION_CHANGED') w.__editing = e.editing_story?.rid ?? null;
            });
            return (sel.caret.x as number) / 72;
        }, bytes);
        const inch = 72 * scale;
        const list = async (): Promise<Record<string, Img>> => {
            const out: Record<string, Img> = {};
            for (const im of await images(page)) out[im.story_rid ?? ''] = im;
            return out;
        };
        const rids = async (): Promise<string[]> => Object.keys(await list()).sort();
        expect(await rids()).toEqual(['1@0', '1@0/1@0']);

        const canvas = page.locator('.editor-page[data-page-index="0"] canvas').first();
        await canvas.scrollIntoViewIfNeeded();
        const handles = page.locator('.image-handles');
        const select = async (rid: string): Promise<void> => {
            await expect(async () => {
                const im = (await list())[rid]!;
                await clickRect(page, im.rect);
                await expect(handles).toBeVisible({ timeout: 1_000 });
            }).toPass({ timeout: 15_000 });
        };
        const editing = (): Promise<string | null> =>
            settle(page).then(() => page.evaluate(() => (window as any).__editing as string | null));

        /* From the body: ONE click on the outer picture enters its box and
           selects it; Delete removes it, and no body character at the old
           caret. */
        const before = await documentText(page);
        await dispatch(page, { type: 'MOVE_CARET', direction: 'DocHome', extend: false });
        expect(await editing()).toBeNull();
        await select('1@0');
        expect(await editing(), 'the click entered the picture\'s box').toBe('1@0');
        await page.keyboard.press('Delete');
        await expect.poll(rids).toEqual(['1@0/1@0']);
        await page.keyboard.press('Control+z');
        await expect.poll(rids).toEqual(['1@0', '1@0/1@0']);
        /* The undo shows the picture selected again (#789), so the first
           Escape leaves the picture and the second its box. Back in the body,
           its text is what it was. */
        await expect(handles).toHaveCount(1);
        await page.keyboard.press('Escape');
        await expect(handles).toHaveCount(0);
        expect(await editing(), 'still in the box').toBe('1@0');
        await page.keyboard.press('Escape');
        await expect.poll(editing).toBeNull();
        expect(await documentText(page)).toBe(before);

        /* Inside the outer box's story (a click on its text): Delete removes
           the outer picture, nothing else. */
        const inBox = await clientPoint(page, 1.3 * inch, 4.85 * inch);
        await page.mouse.click(inBox.x, inBox.y);
        await expect.poll(editing).toBe('1@0');
        await select('1@0');
        await page.keyboard.press('Delete');
        await expect.poll(rids).toEqual(['1@0/1@0']);
        /* One undo brings it back. */
        await page.keyboard.press('Control+z');
        await expect.poll(rids).toEqual(['1@0', '1@0/1@0']);
    });
});
