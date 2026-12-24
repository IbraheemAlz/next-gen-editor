import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, ENGINE_START, settle } from './helpers/editor';
import { Walk } from './helpers/interface-walk';
import { recordPrints } from './helpers/print';

/* Issue #1187 - F1 lists every key by group, and the list is true. Which key of
 * a table does what is compared press by press in `ts/src/key-list.test.ts`; here
 * the keys are really pressed, in the page: each one the list shows has to be
 * taken by the editor, and every function key it takes has to be in the list. */

const INPUT = 'textarea[data-nge-hidden-input]';
const list = (page: Page) => page.getByRole('dialog', { name: 'Keyboard shortcuts' });

const NAMES: Record<string, string> = {
    '←': 'ArrowLeft',
    '→': 'ArrowRight',
    '↑': 'ArrowUp',
    '↓': 'ArrowDown',
    'Page Up': 'PageUp',
    'Page Down': 'PageDown',
    Esc: 'Escape',
    Menu: 'ContextMenu',
    '=': 'Equal',
    '-': 'Minus',
    '/': 'Slash',
    '.': 'Period',
    '>': 'Period',
    '<': 'Comma',
    '[': 'BracketLeft',
    ']': 'BracketRight',
    Ctrl: 'Control',
};
/** `Ctrl+Shift+>` as Playwright presses it. */
const pressOf = (label: string): string =>
    label
        .split('+')
        .map((key) => NAMES[key] ?? (/^[A-Z]$/.test(key) ? `Key${key}` : key))
        .map((key) => (/^\d$/.test(key) ? `Digit${key}` : key))
        .join('+');

/** Counts what the editor keeps from the browser: a key, or what the key makes
 *  of itself (a cut, a deletion). */
async function watchKeys(page: Page): Promise<void> {
    await page.addInitScript(() => {
        const taken = { count: 0 };
        Object.assign(window, { __taken: taken });
        for (const type of ['keydown', 'beforeinput', 'cut', 'copy', 'paste']) {
            window.addEventListener(
                type,
                (e) => setTimeout(() => (taken.count += e.defaultPrevented ? 1 : 0)),
                true,
            );
        }
    });
}

const taken = (page: Page): Promise<number> =>
    page.evaluate(
        () =>
            new Promise((resolve) =>
                setTimeout(() => resolve((window as any).__taken.count as number), 5),
            ),
    );

/** Close whatever the key opened, until the page has the keys again. */
async function backToThePage(page: Page): Promise<void> {
    const open = page.locator('[role="dialog"], [role="menu"], .nge-navigation');
    for (let i = 0; i < 4; i += 1) {
        const free =
            (await open.count()) === 0 &&
            (await page.locator(INPUT).evaluate((el) => el === document.activeElement));
        if (free) return;
        await page.keyboard.press('Escape');
        await settle(page);
    }
    throw new Error('the page did not get the keys back');
}

test('F1 and the settings show the keys by group, and the page gets the focus back', async ({
    page,
}) => {
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('one');
    await page.keyboard.press('F1');
    await expect(list(page)).toBeVisible();
    for (const group of ['Document', 'Edit', 'Move the caret', 'Text', 'Paragraph', 'Fields']) {
        await expect(list(page).getByRole('table', { name: group })).toBeVisible();
    }
    const keysOf = (label: string) =>
        list(page).getByRole('row').filter({ hasText: label }).locator('kbd');
    await expect(keysOf('Bold')).toHaveText(['Ctrl+B']);
    await expect(keysOf('Redo')).toHaveText(['Ctrl+Y', 'Ctrl+Shift+Z']);
    await expect(keysOf('Page break')).toHaveText(['Ctrl+Enter']);

    /* With the keys alone: the list scrolls under the arrows and End. */
    const body = list(page).locator('.nge-dialog__body');
    await page.keyboard.press('End');
    await expect.poll(() => body.evaluate((el) => el.scrollTop)).toBeGreaterThan(0);
    await page.keyboard.press('F1');
    await expect(page.getByRole('dialog')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(list(page)).toHaveCount(0);
    await expect(page.locator(INPUT)).toBeFocused();
    await page.keyboard.type(' two');
    expect(await documentText(page)).toBe('one two');

    await page.getByRole('button', { name: 'Settings' }).click();
    const item = page.getByRole('menuitem', { name: /^Keyboard shortcuts/ });
    await expect(item).toContainText('F1');
    await item.click();
    await expect(list(page)).toBeVisible();
    await page.getByRole('button', { name: 'Close dialog' }).click();
    await expect(page.locator(INPUT)).toBeFocused();

    /* Never over another box: that one would be lost behind it. */
    await page.keyboard.press('ControlOrMeta+d');
    const font = page.getByRole('dialog', { name: 'Font' });
    await expect(font).toBeVisible();
    await page.keyboard.press('F1');
    await expect(list(page)).toHaveCount(0);
    await expect(font).toBeVisible();
});

/** A page of words under watch, and the keys the list shows for it. */
async function shownKeys(page: Page): Promise<string[]> {
    await recordPrints(page);
    await watchKeys(page);
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.type('some words to work with');
    /* What a paste of the list pastes is this. */
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('ControlOrMeta+c');
    await settle(page);
    await page.keyboard.press('F1');
    const shown = [...new Set(await list(page).locator('kbd').allTextContents())];
    expect(shown.length).toBeGreaterThan(70);
    await backToThePage(page);
    return shown;
}

test('every key in the list is one the editor takes', async ({ page }) => {
    test.setTimeout(8 * ENGINE_START);
    const shown = await shownKeys(page);
    const idle: string[] = [];
    for (const label of shown) {
        /* Escape leaves something, Alt+Down opens a control's list: there is
           neither here (`content-controls.spec.ts`, `page-menu.spec.ts`). */
        if (label === 'Esc' || label === 'Alt+↓') continue;
        const before = await taken(page);
        await page.keyboard.press(pressOf(label));
        if ((await taken(page)) === before) idle.push(label);
        await settle(page);
        await backToThePage(page);
    }
    expect(idle, 'listed, and the editor does nothing').toEqual([]);
});

test('no function key that does something is missing in the list', async ({ page }) => {
    test.setTimeout(8 * ENGINE_START);
    const shown = await shownKeys(page);
    /* The keys of the ribbon, the notes and the like stand in no table. With
       Shift the way to the ribbon and back is the same one. */
    const known = [...shown, 'Ctrl+Shift+F6'];
    const unlisted: string[] = [];
    for (let n = 1; n <= 12; n += 1) {
        for (const held of ['', 'Shift+', 'Ctrl+', 'Alt+', 'Ctrl+Shift+']) {
            const label = `${held}F${n}`;
            if (known.includes(label)) continue;
            const before = await taken(page);
            await page.locator(':focus').evaluate(
                (el, [key, held]) =>
                    el.dispatchEvent(
                        new KeyboardEvent('keydown', {
                            key: key!,
                            code: key!,
                            shiftKey: held!.includes('Shift'),
                            ctrlKey: held!.includes('Ctrl'),
                            altKey: held!.includes('Alt'),
                            bubbles: true,
                            cancelable: true,
                        }),
                    ),
                [`F${n}`, held],
            );
            if ((await taken(page)) !== before) {
                unlisted.push(label);
                await backToThePage(page);
            }
        }
    }
    expect(unlisted, 'does something, and has no row in keyList.ts').toEqual([]);
});

test('in the Arabic interface the keys stay as the keyboard has them', async ({ page }) => {
    await page.addInitScript(() => localStorage.setItem('nge.language', 'ar'));
    await page.setViewportSize({ width: 1280, height: 800 });
    await boot(page);
    await page.locator(INPUT).focus();
    await page.keyboard.press('F1');
    const dialog = page.getByRole('dialog', { name: 'اختصارات لوحة المفاتيح' });
    await expect(dialog).toBeVisible();
    const walk = new Walk(page);
    await walk.look('the keys');
    expect(walk.found).toEqual([]);
    const bold = dialog.getByRole('row').filter({ hasText: 'غامق' });
    await expect(bold.locator('kbd')).toHaveText('Ctrl+B');
    await expect(bold.locator('kbd')).toHaveCSS('direction', 'ltr');
    await expect(bold).toHaveCSS('direction', 'rtl');
    /* A phone's width: one column, nothing beside the window. */
    await page.setViewportSize({ width: 390, height: 844 });
    const box = (await dialog.boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(390);
    const list = dialog.locator('.nge-keys');
    expect(await list.evaluate((el) => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(0);
});
