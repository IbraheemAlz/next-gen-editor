import { test, expect, type Page } from '@playwright/test';
import { boot, documentText, openTab, ribbonTool, settle, type RibbonTab } from './helpers/editor';
import { pickTableSize } from './helpers/tables';

/* Issue #863 - the strip of tabs above the page (`@nge/ui` `Ribbon`): it works
 * with the mouse and with the keys alone, never takes the document's focus or
 * selection for a click, cuts nothing off in a narrow window, mirrors in a
 * right-to-left host, and shows a tab for the table the caret is in without
 * opening it. What the controls do is the business of their own specs. */

const TABS: readonly RibbonTab[] = ['Home', 'Insert', 'Layout', 'References', 'Review', 'View'];

const input = (page: Page) => page.locator('textarea[data-nge-hidden-input]');
const tab = (page: Page, name: RibbonTab) =>
    page.locator('.nge-ribbon').getByRole('tab', { name, exact: true });
const isOpen = (page: Page, name: RibbonTab) =>
    expect(tab(page, name)).toHaveAttribute('aria-selected', 'true');

/** An empty document, the caret in it. */
async function start(page: Page): Promise<void> {
    await boot(page);
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+a');
    await page.keyboard.press('Delete');
    await settle(page);
}

test('the tabs open with a click and with the keys, and typing goes on in the document', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.type('one');

    await isOpen(page, 'Home');
    await tab(page, 'Insert').click();
    await isOpen(page, 'Insert');
    await expect(page.getByRole('tabpanel')).toHaveCount(1);
    await expect(page.getByRole('tabpanel', { name: 'Insert' })).toBeVisible();
    /* The click took nothing from the document. */
    await expect(input(page)).toBeFocused();
    await page.keyboard.type(' two');

    /* With the keys alone: to the open tab, along the strip, and back. */
    await page.keyboard.press('ControlOrMeta+F6');
    await expect(tab(page, 'Insert')).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(tab(page, 'Layout')).toBeFocused();
    await isOpen(page, 'Layout');
    await page.keyboard.press('End');
    await isOpen(page, 'View');
    await page.keyboard.press('ArrowRight');
    await isOpen(page, 'Home');
    await page.keyboard.press('ArrowLeft');
    await isOpen(page, 'View');
    await page.keyboard.press('Home');
    await isOpen(page, 'Home');
    /* One stop for the whole strip: Tab goes into the row of the open tab. */
    await expect(page.locator('.nge-ribbon [role="tab"][tabindex="0"]')).toHaveCount(1);
    await page.keyboard.press('Escape');
    await expect(input(page)).toBeFocused();
    await page.keyboard.type(' three');
    expect(await documentText(page)).toBe('one two three');
});

test('another tab while one types into a box of the ribbon: the next key goes to the document', async ({
    page,
}) => {
    await start(page);
    await openTab(page, 'Layout');
    const left = page.getByRole('spinbutton', { name: 'Indent left (in)' });
    await left.fill('1');
    await tab(page, 'Home').click();
    await isOpen(page, 'Home');
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('typed');
    expect(await documentText(page)).toBe('typed');
    /* What was typed into the box counts, as when one leaves it any way. */
    await openTab(page, 'Layout');
    await expect(left).toHaveValue('1');
});

test('a click on a control keeps the selected text selected', async ({ page }) => {
    await start(page);
    await page.keyboard.type('some words');
    await page.keyboard.press('ControlOrMeta+Shift+ArrowLeft');
    await settle(page);
    await expect(page.locator('.nge-statusbar')).toContainText('1 of 2 words');

    for (const name of TABS) await tab(page, name).click();
    await openTab(page, 'Home');
    await page.getByRole('button', { name: 'More text formatting options' }).click();
    const strike = page.getByRole('button', { name: 'Strikethrough' });
    await strike.click();
    await expect(strike).toHaveAttribute('aria-pressed', 'true');
    /* A switch leaves the box open for the next one, ... */
    await page.getByRole('button', { name: 'Superscript' }).click();
    await expect(strike).toBeVisible();
    /* ... Escape closes it. */
    await page.keyboard.press('Escape');
    await expect(strike).toBeHidden();
    await expect(page.locator('.nge-statusbar')).toContainText('1 of 2 words');
    await expect(input(page)).toBeFocused();
    await page.keyboard.type('X');
    expect(await documentText(page)).toBe('some X');
});

test('Escape closes a box the mouse opened, the inner one first, and nothing behind it', async ({
    page,
}) => {
    await start(page);
    await (await ribbonTool(page, 'Insert', 'Edit header')).click();
    const inHeader = tab(page, 'Header & Footer');
    await expect(inHeader).toBeVisible();
    await (await ribbonTool(page, 'Home', 'Text colour')).click();
    const colours = page.getByRole('dialog', { name: 'Text colour' });
    await expect(colours).toBeVisible();
    /* The document kept the focus, and there Escape would leave the header. */
    await expect(input(page)).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(colours).toHaveCount(0);
    await settle(page);
    await expect(inHeader).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(inHeader).toHaveCount(0);

    /* In a narrow window the button is in the box its group became. */
    await page.setViewportSize({ width: 390, height: 844 });
    const button = await ribbonTool(page, 'Home', 'Text colour');
    await button.click();
    await expect(colours).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(colours).toHaveCount(0);
    await expect(button).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(button).toBeHidden();
});

test('a control beside an open "…" box closes it, and its colours are not covered', async ({
    page,
}) => {
    await page.setViewportSize({ width: 1280, height: 720 });
    await start(page);
    await page.keyboard.type('word');
    await page.keyboard.press('ControlOrMeta+a');
    const strike = await ribbonTool(page, 'Home', 'Strikethrough');
    await strike.click();
    /* The box stays for a switch. */
    await expect(strike).toBeVisible();
    await (await ribbonTool(page, 'Home', 'Highlight colour')).click();
    await expect(strike).toBeHidden();
    await page.getByRole('gridcell', { name: '#ffff00' }).click({ timeout: 5_000 });
    await expect(page.getByRole('dialog', { name: 'Highlight colour' })).toHaveCount(0);
    await expect(input(page)).toBeFocused();
});

/** What is wrong with the open row: a control outside the window, two on top
 *  of each other, a control nobody can reach. */
async function faults(page: Page): Promise<string[]> {
    return page.evaluate(() => {
        const out: string[] = [];
        const width = document.documentElement.clientWidth;
        const row = document.querySelector('.nge-ribbon__row:not([hidden])')!;
        const name = (el: Element) =>
            el.getAttribute('aria-label') ?? el.textContent?.trim() ?? el.tagName;
        const shown = (el: Element) => el.checkVisibility({ visibilityProperty: true });
        const controls = (root: Element) => [
            ...root.querySelectorAll('button, input:not([type="file"]), select'),
        ];
        if (document.documentElement.scrollWidth > width) out.push('the page scrolls sideways');
        for (const group of row.querySelectorAll('.nge-ribbon__group')) {
            const door = [...group.querySelectorAll('.nge-ribbon__dots, .nge-ribbon__fold')].some(
                shown,
            );
            for (const control of controls(group)) {
                if (control.matches('.nge-ribbon__dots, .nge-ribbon__fold')) continue;
                if (!shown(control) && !door) out.push(`${name(control)} is out of reach`);
            }
        }
        const visible = controls(document.querySelector('.nge-ribbon')!).filter(shown);
        const boxes = visible.map((el) => el.getBoundingClientRect());
        boxes.forEach((a, i) => {
            const el = visible[i]!;
            if (a.left < -0.5 || a.right > width + 0.5) out.push(`${name(el)} is cut off`);
            boxes.slice(i + 1).forEach((b, k) => {
                const other = visible[i + 1 + k]!;
                if (el.contains(other) || other.contains(el)) return;
                const x = Math.min(a.right, b.right) - Math.max(a.left, b.left);
                const y = Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top);
                if (x > 1 && y > 1) out.push(`${name(el)} lies on ${name(other)}`);
            });
        });
        return out;
    });
}

for (const dir of ['ltr', 'rtl'] as const) {
    test(`nothing is cut off from 1440 down to 360 px (${dir})`, async ({ page }) => {
        await start(page);
        if (dir === 'rtl') await page.evaluate(() => (document.documentElement.dir = 'rtl'));
        for (const width of [1440, 1180, 1024, 900, 768, 600, 480, 390, 360]) {
            await page.setViewportSize({ width, height: 800 });
            await settle(page);
            for (const name of TABS) {
                await openTab(page, name);
                await expect
                    .poll(() => faults(page), { message: `${name} at ${width} px` })
                    .toEqual([]);
            }
        }
        /* On a phone a group is one button; what it opens stays inside the
           window, wherever the button is. */
        await openTab(page, 'Home');
        const folds = page.locator('.nge-ribbon__row:not([hidden]) .nge-ribbon__fold:visible');
        expect(await folds.count()).toBeGreaterThan(2);
        for (const fold of await folds.all()) {
            await fold.click();
            const box = page.locator('.nge-ribbon__group[data-open] .nge-ribbon__body');
            await expect(box).toBeVisible();
            const place = (await box.boundingBox())!;
            expect(place.x).toBeGreaterThanOrEqual(0);
            expect(place.x + place.width).toBeLessThanOrEqual(360);
            await page.keyboard.press('Escape');
            await expect(box).toHaveCount(0);
        }
        /* And back: everything returns to the row. */
        await page.setViewportSize({ width: 1440, height: 800 });
        await expect(folds).toHaveCount(0);
        await expect(page.getByRole('button', { name: 'Bold', exact: true })).toBeVisible();
    });
}

test('the arrow keys follow the strip of a right-to-left host', async ({ page }) => {
    await start(page);
    await page.evaluate(() => (document.documentElement.dir = 'rtl'));
    const left = async (name: RibbonTab) => (await tab(page, name).boundingBox())!.x;
    expect(await left('Home')).toBeGreaterThan(await left('Insert'));
    await page.keyboard.press('ControlOrMeta+F6');
    await page.keyboard.press('ArrowLeft');
    await isOpen(page, 'Insert');
    await page.keyboard.press('ArrowRight');
    await isOpen(page, 'Home');
});

test('English words keep their order in a right-to-left host', async ({ page }) => {
    await start(page);
    await page.keyboard.type('three little words');
    await page.evaluate(() => (document.documentElement.dir = 'rtl'));
    const count = page.locator('.nge-shell__statusbar').getByText('3 words', { exact: true });
    await expect(count).toBeVisible();
    /* Where the letters stand, not what the text says. */
    const digitFirst = await count.evaluate((el) => {
        const left = (from: number) => {
            const letter = document.createRange();
            letter.setStart(el.firstChild!, from);
            letter.setEnd(el.firstChild!, from + 1);
            return letter.getBoundingClientRect().left;
        };
        return left(0) < left(2);
    });
    expect(digitFirst, '"3 words", not "words 3"').toBe(true);
});

test('a menu of the ribbon opens over a notice, not under it', async ({ page }) => {
    await start(page);
    /* No face draws a private-use character: the notice about it comes. */
    await page.keyboard.insertText('\uE000');
    await settle(page);
    const notice = page.locator('.nge-recovery-banner');
    await expect(notice).toBeVisible();
    await page.locator('.nge-fm__trigger').click();
    const menu = page.locator('.nge-fm__menu').first();
    const [list, bar] = [(await menu.boundingBox())!, (await notice.boundingBox())!];
    expect(list.y + list.height, 'the menu reaches over the notice').toBeGreaterThan(bar.y);
    /* What a click on each entry would hit is the entry. */
    for (const item of await menu.getByRole('menuitem').all()) {
        if (await item.isEnabled()) await item.click({ trial: true });
    }
});

test('the Table tab comes with the table and leaves with it, and never opens itself', async ({
    page,
}) => {
    await start(page);
    await page.keyboard.type('before');
    await expect(tab(page, 'Table')).toHaveCount(0);
    await openTab(page, 'Insert');
    await pickTableSize(page, 2, 2);
    /* The caret is in the first cell. */
    await expect(tab(page, 'Table')).toBeVisible();
    await isOpen(page, 'Insert');

    await tab(page, 'Table').click();
    await expect(page.getByRole('tabpanel', { name: 'Table' })).toBeVisible();
    await page.getByRole('button', { name: 'Insert row below' }).click();
    await settle(page);
    /* Still in the table, still its tab. */
    await isOpen(page, 'Table');

    /* Out of the table: Home. Back in: the tab is there, Home stays open. */
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Home');
    await settle(page);
    await expect(tab(page, 'Table')).toHaveCount(0);
    await isOpen(page, 'Home');
    await page.keyboard.press('ArrowDown');
    await settle(page);
    await expect(tab(page, 'Table')).toBeVisible();
    await isOpen(page, 'Home');
});

test('keys work whichever tab their button stands on', async ({ page }) => {
    await start(page);
    await page.keyboard.type('word');
    await openTab(page, 'View');
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+Shift+ArrowLeft');
    await page.keyboard.press('ControlOrMeta+b');
    await settle(page);
    const bold = await ribbonTool(page, 'Home', 'Bold');
    await expect(bold).toHaveAttribute('aria-pressed', 'true');
    await openTab(page, 'Review');
    await input(page).focus();
    await page.keyboard.press('ControlOrMeta+k');
    await expect(page.getByRole('dialog', { name: /link/i })).toBeVisible();
});
