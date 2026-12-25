import { test, expect, type Page } from '@playwright/test';
import { boot, burst, documentText, ENGINE_START, settle } from './helpers/editor';
import { engineIsBusy, holdNextEngine, snapshotted } from './helpers/event-log';

/* Issue #1464 - "Restoring your document… You can go on typing." is a promise: every
 * key pressed while there is no engine is typed once there is one. Behind Recover the
 * page used to refuse them for as long as the old engine took to stop, five seconds
 * when it hung, and the first ones went to the document that was put away. Where the
 * engine died in a click they stand where the cursor was before it, and nobody said. */

const LETTERS = 'abcdefghijklmnopqrstuvwxyz';

/* Two or three engines start in each. */
test.beforeEach(() => test.setTimeout(3 * ENGINE_START));

const offers = (page: Page) => page.locator('[data-kind="previous-session"]');
const elsewhere = (page: Page) => page.locator('[data-kind="typed-elsewhere"]');
const restoring = (page: Page) => page.locator('.boot-overlay');

/** The page's only text is `text`, the caret behind it. */
async function write(page: Page, ...lines: string[]): Promise<void> {
    await page.locator('.editor-page').first().click({ position: { x: 300, y: 400 } });
    await page.keyboard.press('ControlOrMeta+a');
    await burst(page, lines.flatMap((line, i) => (i === 0 ? [line] : ['ENTER', line])));
    await settle(page);
}

/** The page is loaded anew, and `text` is what it offers to recover. */
async function offered(page: Page, text: string): Promise<void> {
    await boot(page);
    await write(page, text);
    await page.reload();
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: ENGINE_START,
    });
    await expect(offers(page)).toBeVisible();
    await page.evaluate(() => ((window as any).__recovered = false));
}

async function recovered(page: Page): Promise<void> {
    await page.waitForFunction(() => (window as any).__recovered === true, undefined, {
        timeout: ENGINE_START,
    });
    await settle(page);
}

test.describe('behind Recover', () => {
    test('every key is typed there, though the old engine hangs', async ({ page }) => {
        await offered(page, 'Dear all ');
        await engineIsBusy(page);
        await offers(page).getByRole('button', { name: 'Recover' }).click();
        /* It takes the old engine 5.5 seconds to go: the letters come all the while. */
        await page.keyboard.type(LETTERS, { delay: 250 });
        await recovered(page);
        expect(await documentText(page)).toBe(`Dear all ${LETTERS}`);
        /* None of them went to the empty page that was put away for it. */
        await expect(offers(page)).toHaveCount(0);
    });

    test('and by keyboard alone, an engine that is well', async ({ page }) => {
        await offered(page, 'Dear all ');
        await offers(page).getByRole('button', { name: 'Recover' }).focus();
        await page.keyboard.press('Enter');
        await page.keyboard.type(LETTERS);
        await recovered(page);
        expect(await documentText(page)).toBe(`Dear all ${LETTERS}`);
        await expect(offers(page)).toHaveCount(0);
    });
});

test.describe('behind a click the engine died in', () => {
    /** The caret is at the end of the second line, somebody clicks into the first one,
     *  and the engine dies of it. The next one comes when the answer is called. */
    async function diesInAClick(page: Page): Promise<() => Promise<void>> {
        const paper = page.locator('.editor-page').first();
        await snapshotted(page);
        const next = await holdNextEngine(page);
        await page.evaluate(() => (window as any).__engineClient.armTrap(1, { inside: true }));
        await paper.click({ position: { x: 200, y: 110 } });
        await expect(restoring(page)).toContainText('You can go on typing');
        return next;
    }

    test('what is typed stands where the cursor was, and the bar says so', async ({ page }) => {
        await boot(page);
        await write(page, 'One line', 'Two');
        const next = await diesInAClick(page);
        await page.keyboard.type(' and more');
        await next();
        await settle(page);
        expect(await documentText(page)).toBe('One line\nTwo and more');
        await expect(elsewhere(page)).toContainText('where the cursor was before that click');
        /* Nothing is lost, so nothing says that something is. */
        await expect(page.locator('.nge-recovery-banner')).toHaveAttribute(
            'data-kinds',
            'typed-elsewhere',
        );
    });

    test('it does not take the place of what was selected before', async ({ page }) => {
        await boot(page);
        await write(page, 'One line', 'Two');
        await page.keyboard.press('ControlOrMeta+a');
        await settle(page);
        const next = await diesInAClick(page);
        await page.keyboard.type('!');
        await next();
        await settle(page);
        expect(await documentText(page)).toBe('One line\nTwo!');
        await expect(elsewhere(page)).toBeVisible();
    });

    test('nobody typed, or went to another place first: nothing to say', async ({ page }) => {
        await boot(page);
        await write(page, 'One line', 'Two');
        const next = await diesInAClick(page);
        await page.keyboard.press('ControlOrMeta+Home');
        await page.keyboard.type('>');
        await next();
        await settle(page);
        expect(await documentText(page)).toBe('>One line\nTwo');
        await expect(page.locator('.nge-recovery-banner')).toHaveCount(0);
    });

    test('in Arabic, in a document from the right', async ({ page }) => {
        await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
        await boot(page);
        await write(page, 'السطر الأول', 'الثاني');
        const paper = page.locator('.editor-page').first();
        await snapshotted(page);
        const next = await holdNextEngine(page);
        await page.evaluate(() => (window as any).__engineClient.armTrap(1, { inside: true }));
        await paper.click({ position: { x: 600, y: 110 } });
        await expect(restoring(page)).toBeVisible();
        await page.keyboard.type(' وأكثر');
        await next();
        await settle(page);
        expect(await documentText(page)).toBe('السطر الأول\nالثاني وأكثر');
        await expect(elsewhere(page)).toContainText('حيث كان المؤشر قبل تلك النقرة');
    });
});
