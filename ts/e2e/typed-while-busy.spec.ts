import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, ENGINE_START, settle } from './helpers/editor';
import { crash, engineWorker } from './helpers/event-log';
import { aMinuteLater, closeTab } from './helpers/tabs';

/* Issue #1370 - what somebody typed while the editor was still busy is there after
 * the page was loaded anew, or closed. It used to wait in the page alone: the offer
 * then had the "M" of "Minutes of the meeting", and nobody said a word about it. */

const offer = (page: Page) => page.locator('[data-kind="previous-session"]');
const TYPED = 'inutes of the meeting';

/** The engine is busy from now on, as with a very long document, until its page is
 *  gone: it hears nothing and stores nothing. In a task of its own: a worker that
 *  hangs in a command of the debugger, as `evaluate` is, Chrome never stops, and what
 *  it had begun to write keeps the log locked. */
async function engineIsBusy(page: Page): Promise<void> {
    const worker = await engineWorker(page);
    await worker.evaluate(() => {
        setTimeout(() => Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0));
    });
}

/** The document is `first`, and `text` is typed behind it while the engine is busy. */
async function typedWhileBusy(page: Page, first = 'M', text = TYPED): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    if (first) await page.keyboard.type(first);
    await settle(page);
    await engineIsBusy(page);
    await page.keyboard.type(text);
}

async function started(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: ENGINE_START,
    });
}

/** Presses Recover, and waits until the document is back. */
async function recover(page: Page): Promise<void> {
    await page.evaluate(() => ((window as any).__recovered = false));
    await offer(page).getByRole('button', { name: 'Recover' }).click();
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: ENGINE_START,
    });
}

const lost = (page: Page): Promise<number> =>
    page.evaluate(() => (window as any).__engineClient.lastRecovery.lostCommands ?? 0);

test('a page that is loaded anew has every letter, once', async ({ page }) => {
    await boot(page);
    await typedWhileBusy(page);
    await page.reload();
    await started(page);
    await expect(offer(page)).toBeVisible();
    await expect(offer(page)).not.toContainText('may be missing');
    await recover(page);
    expect(await documentText(page)).toBe(`M${TYPED}`);
    expect(await lost(page)).toBe(0);
    await expect(page.locator('[data-kind="change-lost"]')).toHaveCount(0);

    /* It is an ordinary document again: what is typed now is stored behind it. */
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.type('.');
    await settle(page);
    await page.reload();
    await started(page);
    await recover(page);
    expect(await documentText(page)).toBe(`M${TYPED}.`);
});

test('the browser asks before the first letters go, though the engine has read none', async ({
    page,
}) => {
    await boot(page);
    await typedWhileBusy(page, '', 'Dear all');
    const questions: string[] = [];
    page.on('dialog', (question) => {
        questions.push(question.type());
        void question.accept();
    });
    await page.reload();
    expect(questions).toEqual(['beforeunload']);
    await started(page);
    await expect(offer(page)).toBeVisible();
    await recover(page);
    expect(await documentText(page)).toBe('Dear all');
});

test('a tab that is closed leaves it to the one beside it', async ({ context }) => {
    const stays = await context.newPage();
    await stays.clock.install();
    await boot(stays);
    const closed = await context.newPage();
    await boot(closed);
    await typedWhileBusy(closed);
    await closeTab(closed, stays);
    await aMinuteLater(stays);
    await expect(offer(stays)).toBeVisible();
    await recover(stays);
    expect(await documentText(stays)).toBe(`M${TYPED}`);
});

/** While the engine is busy somebody ends the second line, clicks into a word of the
 *  first one and writes there, and goes on at the end. */
async function writesInTwoPlaces(page: Page): Promise<void> {
    const paper = page.locator('.editor-page').first();
    await paper.click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await burst(page, ['One line', 'ENTER', 'Two', { key: 'Home', ctrl: true }]);
    await burst(page, [{ key: 'ArrowRight' }, { key: 'ArrowRight' }]);
    await settle(page);
    const [sheet, bar] = [await paper.boundingBox(), await page.locator('.caret').boundingBox()];
    const position = { x: bar!.x - sheet!.x, y: bar!.y - sheet!.y + bar!.height / 2 };
    await page.keyboard.press('ControlOrMeta+End');
    await settle(page);

    await engineIsBusy(page);
    await page.keyboard.type('.');
    await paper.click({ position });
    await page.keyboard.type('ab');
    await page.keyboard.press('ControlOrMeta+End');
    await page.keyboard.type('!');
}

/* Issue #1386 - where a click goes only an engine that has the pages can say. */
test('what is typed behind a click stands where one clicked', async ({ page }) => {
    await boot(page);
    await writesInTwoPlaces(page);
    await page.reload();
    await started(page);
    await expect(offer(page)).toBeVisible();
    await expect(offer(page)).not.toContainText('may be missing');
    await recover(page);
    /* The keys go on where one stopped. */
    await page.keyboard.type('?');
    await settle(page);
    expect(await documentText(page)).toBe('Onabe line\nTwo.!?');
    expect(await lost(page)).toBe(0);
    await expect(page.locator('[data-kind="change-lost"]')).toHaveCount(0);

    /* It is stored like everything else. */
    await crash(page);
    expect(await documentText(page)).toBe('Onabe line\nTwo.!?');
});

test('without the fonts of the page it is not put anywhere, and that is said', async ({ page }) => {
    await boot(page);
    await writesInTwoPlaces(page);
    await page.route('**/LiberationSans-Regular.ttf', (route) => route.abort());
    await page.reload();
    await started(page);
    await recover(page);
    expect(await documentText(page)).toBe('One line\nTwo.');
    expect(await lost(page)).toBe(3);
    await expect(page.locator('[data-kind="change-lost"]')).toContainText(
        'Your last 3 changes were lost',
    );
});

test('what cannot be brought back is said, before and after', async ({ page }) => {
    await boot(page);
    await typedWhileBusy(page, 'M', 'inutes');
    /* More than a page can leave behind when it goes. */
    await page.evaluate(() => {
        void (window as any).__dispatch({ type: 'INSERT_TEXT', text: 'x'.repeat(300_000) });
    });
    await page.keyboard.type('!');
    await page.reload();
    await started(page);
    await expect(offer(page)).toContainText('The last words you typed may be missing.');
    await recover(page);
    expect(await documentText(page)).toBe('Minutes!');
    const said = page.locator('[data-kind="change-lost"]');
    await expect(said).toContainText('Your last change was lost');
    await expect(said).toContainText('The page was closed or reloaded before the editor');
});

/* Issue #1387 - Chrome lets a worker finish the command it is in, for two seconds,
 * though its page is gone. What it writes then is no change of the next document. (On
 * a slow machine that one begins too late to get it.) */
test('a letter the engine was still busy with is not typed into the next document', async ({
    page,
}) => {
    await boot(page);
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('a letter of old');
    await settle(page);
    const worker = await engineWorker(page);
    await worker.evaluate(() => {
        const context = OffscreenCanvasRenderingContext2D.prototype;
        const { fillRect } = context;
        context.fillRect = function (...box) {
            context.fillRect = fillRect;
            Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, 1800);
            fillRect.apply(this, box);
        };
    });
    await page.keyboard.type('!');
    await page.reload();
    await started(page);
    /* It has written its row by then, or never will. */
    await page.waitForTimeout(2500);

    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('new');
    await settle(page);
    await crash(page);
    expect(await documentText(page)).toBe('new');
});
