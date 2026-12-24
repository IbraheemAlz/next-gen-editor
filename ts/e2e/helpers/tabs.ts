import { expect, type Page } from '@playwright/test';

/** Closes `tab` as somebody who does not care about the browser's question, and waits
 *  until `beside`, which goes on, can know it. The browser lets go of the lock of a
 *  closed tab in its own time, later than `close()` says on a busy machine; a look at
 *  the closed tabs that comes before takes it for a running one (#645), and the next
 *  look is a minute away. */
export async function closeTab(tab: Page, beside: Page): Promise<void> {
    const token = await tab.evaluate(
        () => (JSON.parse(sessionStorage.getItem('nge.tab')!) as { token: string }).token,
    );
    await tab.close({ runBeforeUnload: false });
    const runs = (): Promise<boolean> =>
        beside.evaluate(async (lock) => {
            const { held = [], pending = [] } = await navigator.locks.query();
            return [...held, ...pending].some(({ name }) => name === lock);
        }, `nge-tab-live.${token}`);
    await expect.poll(runs).toBe(false);
}

/** The look at the closed tabs that `page` takes once a minute. The clock jumps: one
 *  that runs the minute through runs the time limits of the storage out, too (#1128). */
export const aMinuteLater = (page: Page): Promise<void> => page.clock.fastForward(61_000);
