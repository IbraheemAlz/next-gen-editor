import type { Page } from '@playwright/test';
import { settle, viewAtRest } from './editor';

/* Issue #1137 - a finger on the screen: real touches (the page needs
 * `test.use({ hasTouch: true })`), out of which the browser makes its own
 * scrolling, taps and clicks. All places are client CSS px. */

interface Place {
    x: number;
    y: number;
}

/** As long as a finger has to rest on the page to be held, and a little. */
const HOLD_MS = 700;

export async function fingerOf(page: Page) {
    const cdp = await page.context().newCDPSession(page);
    const touch = (
        type: 'touchStart' | 'touchMove' | 'touchEnd',
        at?: Place,
        time: { timestamp?: number } = {},
    ): Promise<unknown> =>
        cdp.send('Input.dispatchTouchEvent', { type, touchPoints: at ? [at] : [], ...time });
    return {
        /** `times` taps in quick succession: by the time they say, a tenth of a
         *  second apart. The browser counts them by it, and on a machine with
         *  much to do a third tap came as the second. */
        async tap(at: Place, times = 1): Promise<void> {
            const first = Date.now() / 1000;
            for (let i = 0; i < times; i++) {
                const timestamp = first + i / 10;
                await touch('touchStart', at, { timestamp });
                await touch('touchEnd', undefined, { timestamp: timestamp + 0.05 });
            }
            await settle(page);
        },
        /** Down, along the way to `to`, a rest there, and up. Without the rest
         *  the page runs on, as far as the machine was quick. */
        async drag(from: Place, to: Place, steps = 6): Promise<void> {
            await touch('touchStart', from);
            for (let i = 1; i <= steps; i++) {
                await touch('touchMove', {
                    x: from.x + ((to.x - from.x) * i) / steps,
                    y: from.y + ((to.y - from.y) * i) / steps,
                });
            }
            await page.waitForTimeout(200);
            await touch('touchEnd');
            await viewAtRest(page);
        },
        /** Down until it is held; `lift` takes it away. */
        async hold(at: Place): Promise<{ lift: () => Promise<void> }> {
            await touch('touchStart', at);
            await page.waitForTimeout(HOLD_MS);
            return {
                lift: async () => {
                    await touch('touchEnd');
                    await settle(page);
                },
            };
        },
    };
}
