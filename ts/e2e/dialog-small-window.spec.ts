import { test, expect, type Page } from '@playwright/test';
import { boot, settle } from './helpers/editor';
import { Walk } from './helpers/interface-walk';

/* Issue #1184 - on a small screen, or at 150 % zoom, the last entries of a long
 * list lay under the window's edge, out of reach of the mouse. Whatever a
 * button of the ribbon opens stands in the window now, or scrolls in it. */

/** The controls of what is open that neither stand in the window nor in
 *  something there that scrolls. */
const outOfReach = (page: Page): Promise<string[]> =>
    page.evaluate(() => {
        const edge = 0.5;
        const inWindow = ({ top, left, bottom, right }: DOMRect): boolean =>
            top >= -edge &&
            left >= -edge &&
            bottom <= innerHeight + edge &&
            right <= innerWidth + edge;
        /* What scrolls shows them one after the other. */
        const seenThrough = (control: Element): Element => {
            for (let up = control.parentElement; up; up = up.parentElement) {
                const scrolls = /auto|scroll/.test(getComputedStyle(up).overflowY);
                if (scrolls && up.scrollHeight > up.clientHeight + 1) return up;
            }
            return control;
        };
        return [
            ...document.querySelectorAll(
                ':is([role="menu"], [role="dialog"]) :is(button, input, select, textarea, a[href])',
            ),
        ]
            .filter((el) => el.checkVisibility({ visibilityProperty: true }))
            .filter((el) => !inWindow(seenThrough(el).getBoundingClientRect()))
            .map((el) => (el.getAttribute('aria-label') ?? el.textContent ?? '').trim());
    });

class Reach extends Walk {
    constructor(private readonly window: Page) {
        super(window);
    }
    override async look(where: string): Promise<void> {
        const lost = await outOfReach(this.window);
        if (lost.length > 0) this.found.push(`${where}: ${lost.join(', ')}`);
    }
}

for (const [width, height] of [
    [910, 430],
    [1280, 300],
] as const) {
    test(`everything the ribbon opens is in reach at ${width} x ${height} (#1184)`, async ({
        page,
    }) => {
        test.setTimeout(600_000);
        await page.setViewportSize({ width, height });
        await boot(page);
        await settle(page);
        const walk = new Reach(page);
        const ribbon = page.locator('.nge-ribbon');
        for (const tab of await ribbon.getByRole('tab').filter({ visible: true }).all()) {
            const name = await tab.innerText();
            await tab.click();
            await walk.doors(ribbon, name);
        }
        await walk.doors(page.locator('.nge-shell__statusbar'), 'status bar');
        expect(walk.found).toEqual([]);
        expect(walk.opened).toBeGreaterThan(40);
    });
}

test('the lists of a list that scrolls open under their line and are used with the mouse (#1184)', async ({
    page,
}) => {
    test.setTimeout(60_000);
    await page.setViewportSize({ width: 1280, height: 260 });
    await boot(page);
    await page.getByRole('button', { name: 'File', exact: true }).click();
    const list = page.locator('.nge-fm > .nge-fm__menu');
    await expect(list).toHaveAttribute('data-scrolls', '');
    await page.getByRole('menuitem', { name: /^Export/ }).click();
    /* Playwright scrolls to it as a wheel would and presses where it is seen. */
    const entry = page.getByRole('menuitem', { name: /HTML/ });
    const download = page.waitForEvent('download');
    await entry.click();
    expect((await download).suggestedFilename()).toMatch(/\.html$/);
});
