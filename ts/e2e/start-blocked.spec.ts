/* Issue #1135 - the editor always starts, or says why not and how to go on.
 *
 * One font file that did not come held the loading screen up for ever, and so
 * did every other request of the start and of the restart after a crash, but
 * for the engine file of the first start (#1098, `unsaved-session.spec.ts`).
 * Each request is refused here, or never answered; the clock of the page is
 * moved on where the page waits for a while. */
import { expect as playwrightExpect, test, type Page } from '@playwright/test';
import { boot, documentText, settle } from './helpers/editor';

/* A start asks for one file after the other: a busy machine needs its time. */
const expect = playwrightExpect.configure({ timeout: 30_000 });
test.describe.configure({ timeout: 90_000 });

const FILES = {
    worker: '**/*engine.worker*',
    engine: '**/*.wasm*',
    'list of fonts': '**/fonts.json',
    'fonts of the start': '**/fonts/*.ttf',
};
const LATIN = '**/LiberationSans-Regular.ttf';
const ARABIC = '**/Amiri-Regular.ttf';

const screen = (page: Page) => page.locator('.boot-overlay');
const failed = (page: Page) => page.locator('.boot-overlay--failed');
const again = (page: Page) => screen(page).getByRole('button', { name: 'Try again' });
const notice = (page: Page) =>
    page.locator('.nge-recovery-banner__notice[data-kind="awaited-font"]');

/** Refuses every request for `url`, and counts them. */
async function refuse(page: Page, url: string): Promise<{ asked: number }> {
    const seen = { asked: 0 };
    await page.route(url, (route) => {
        seen.asked += 1;
        return route.abort();
    });
    return seen;
}

/** Such a request is never answered. */
const leaveOpen = (page: Page, url: string) => page.route(url, () => new Promise(() => undefined));

async function started(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: 30_000,
    });
    await expect(screen(page)).toHaveCount(0);
}

/** The engine is gone; its next one is on its way. */
const crash = (page: Page) =>
    page.evaluate(() => {
        (window as any).__paintIdle = false;
        (window as any).__engineClient.forceTrap();
    });

/** What is typed goes into the document, and the page has ink. */
async function writes(page: Page, text: string): Promise<void> {
    /* Reading the text (`documentText`) selects it. */
    await page.keyboard.press('Control+End');
    await page.keyboard.type(text);
    await settle(page);
    expect(await documentText(page)).toContain(text);
    const ink = await page.evaluate(
        async () => (await (window as any).__engineClient.probePageInk())[0] as number,
    );
    expect(ink, 'the page shows it').toBeGreaterThan(50);
}

/** Where the caret stands at the end of its line: another one in another font. */
async function lineEnd(page: Page): Promise<number> {
    await page.keyboard.press('End');
    await settle(page);
    return page.locator('.caret').evaluate((el) => (el as HTMLElement).offsetLeft);
}

test.describe('refused', () => {
    for (const [what, url] of Object.entries(FILES)) {
        test(`the ${what}: the first start says so, and goes on when it is there`, async ({
            page,
        }) => {
            const { asked } = await test.step('refused', async () => {
                const seen = await refuse(page, url);
                await page.goto('/', { waitUntil: 'commit' });
                await expect(failed(page)).toContainText('could not be loaded');
                await expect(page.getByText('Loading editor…')).toHaveCount(0);
                /* Nothing goes round in circles behind it. */
                await page.waitForTimeout(500);
                return seen;
            });
            expect(asked, 'requests').toBeLessThanOrEqual(12);
            await page.unroute(url);
            await expect(again(page)).toBeFocused();
            await page.keyboard.press('Enter');
            await started(page);
            await writes(page, 'here we go');
        });

        test(`the ${what}: a start after a crash says so, and keeps the text`, async ({ page }) => {
            await boot(page);
            await page.keyboard.type('before the crash');
            await settle(page);
            const seen = await refuse(page, url);
            await crash(page);
            if (what === 'list of fonts') {
                /* It is still known. */
                await started(page);
            } else {
                await expect(failed(page)).toContainText('could not be loaded');
                await expect(failed(page)).toContainText('Your document is kept.');
                /* One screen speaks, not two. */
                await expect(page.locator('.nge-trap')).toHaveCount(0);
                await page.waitForTimeout(500);
                expect(seen.asked, 'requests').toBeLessThanOrEqual(12);
                await page.unroute(url);
                await expect(again(page)).toBeFocused();
                await page.keyboard.press('Enter');
                await started(page);
            }
            await writes(page, ', and after');
            expect(await documentText(page)).toContain('before the crash');
        });
    }

    test('one font: the editor starts without it, says which, and changes to it later', async ({
        page,
    }) => {
        await boot(page);
        await writes(page, 'Which font is this?');
        const right = await lineEnd(page);

        await page.clock.install();
        await refuse(page, LATIN);
        await page.goto('/');
        await started(page);
        await expect(notice(page)).toContainText('The font “Liberation Sans” could not be loaded');
        await writes(page, 'Which font is this?');
        expect(await lineEnd(page), 'another font').not.toBe(right);

        await page.unroute(LATIN);
        await page.clock.fastForward(5_000);
        await expect(notice(page)).toHaveCount(0);
        await expect.poll(() => lineEnd(page)).toBe(right);
        expect(await documentText(page)).toContain('Which font is this?');
    });

    test('one font after a crash: the text is back in another one', async ({ page }) => {
        await boot(page);
        await writes(page, 'Which font is this?');
        const right = await lineEnd(page);
        await page.clock.install();
        await refuse(page, LATIN);
        await crash(page);
        await started(page);
        await expect(notice(page)).toContainText('Liberation Sans');
        expect(await documentText(page)).toContain('Which font is this?');
        await writes(page, ' No.');

        await page.unroute(LATIN);
        await page.clock.fastForward(5_000);
        await expect(notice(page)).toHaveCount(0);
        await page.keyboard.press('End');
        for (let i = 0; i < 4; i++) await page.keyboard.press('Backspace');
        await expect.poll(() => lineEnd(page)).toBe(right);
    });

    test('the Arabic font: Arabic is written in the other one', async ({ page }) => {
        await refuse(page, ARABIC);
        await page.goto('/');
        await started(page);
        await expect(notice(page)).toContainText('Amiri');
        await writes(page, 'مرحبا بالعالم');
        /* Dismissed, it stays so while the editor asks again. */
        await page.getByRole('button', { name: 'Dismiss recovery notice' }).click();
        await expect(notice(page)).toHaveCount(0);
        await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
    });
});

test('"Try again" works as often as it is pressed', async ({ page }) => {
    await boot(page);
    await writes(page, 'before the crash');
    const seen = await refuse(page, FILES.engine);
    await crash(page);
    for (let presses = 0; presses < 8; presses++) {
        await expect(again(page)).toBeFocused();
        const { asked } = seen;
        await page.keyboard.press('Enter');
        await expect.poll(() => seen.asked).toBeGreaterThan(asked);
    }
    await page.unroute(FILES.engine);
    await again(page).click();
    await started(page);
    expect(await documentText(page)).toContain('before the crash');
});

test('an engine that dies in every start is not started for ever', async ({ page }) => {
    await boot(page);
    await writes(page, 'before the crash');
    let workers = 0;
    await page.route(FILES.worker, async (route) => {
        workers += 1;
        const response = await route.fetch();
        /* Its files have come: this is a crash, no failed request. */
        const dies = `const post = self.postMessage.bind(self);
        self.postMessage = (message, ...rest) => {
            post(message, ...rest);
            if (message.up) setTimeout(() => { throw new Error('dies in its start'); });
        };`;
        await route.fulfill({ response, body: dies + (await response.text()) });
    });
    await crash(page);
    const reload = page.getByRole('button', { name: 'Reload engine' });
    await expect(reload).toBeFocused();
    await expect.poll(() => workers, { timeout: 30_000 }).toBe(5);
    await page.waitForTimeout(2_000);
    expect(workers).toBe(5);
    await page.unroute(FILES.worker);
    await reload.click();
    await started(page);
    expect(await documentText(page)).toContain('before the crash');
});

test.describe('never answered', () => {
    for (const [what, url] of Object.entries(FILES)) {
        test(`the ${what}: the loading screen has a way on`, async ({ page }) => {
            await page.clock.install();
            await leaveOpen(page, url);
            await page.goto('/', { waitUntil: 'commit' });
            await expect(screen(page)).toContainText('Loading editor…');
            await expect(again(page)).toHaveCount(0);
            await page.clock.fastForward(21_000);
            await expect(screen(page)).toContainText('taking longer than usual');
            await page.unroute(url);
            await again(page).click();
            await started(page);
            await writes(page, 'here we go');
        });
    }

    test('one font: the start goes on with the others', async ({ page }) => {
        await page.clock.install();
        await leaveOpen(page, LATIN);
        await page.goto('/', { waitUntil: 'commit' });
        await page.waitForFunction(() => (window as any).__engineReady === true);
        await expect(screen(page)).toContainText('Loading editor…');
        await page.waitForTimeout(1_000);
        await page.clock.fastForward(8_000);
        await started(page);
        await expect(notice(page)).toContainText('Liberation Sans');
        await writes(page, 'here we go');
    });

    test('the engine after a crash: "Reload engine" begins again', async ({ page }) => {
        await boot(page);
        await page.keyboard.type('before the crash');
        await settle(page);
        await page.clock.install();
        await leaveOpen(page, FILES.engine);
        await crash(page);
        /* The dialog lets a recovery take its time (#98). */
        await page.clock.fastForward(10_000);
        const reload = page.getByRole('button', { name: 'Reload engine' });
        await expect(reload).toBeFocused();
        await page.unroute(FILES.engine);
        await page.keyboard.press('Enter');
        await page.clock.fastForward(5_000);
        await started(page);
        expect(await documentText(page)).toContain('before the crash');
    });
});
