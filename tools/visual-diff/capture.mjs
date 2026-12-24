/**
 * The picture of one `?test=<case>` page.
 *
 * Issue #958: the engine paints in its worker, and the browser shows the
 * picture some frames later. `__paintIdle` waits for the frame to leave the
 * worker; only the first frame of a canvas can still be on its way to the
 * screen then, so a picture that is blank is taken again.
 */
import { PNG } from 'pngjs';

const SHOWN_TIMEOUT_MS = 10_000;

/** Every pixel has the colour of the first one. */
export function isBlank(picture) {
    const { data } = PNG.sync.read(picture);
    return data.every((v, i) => v === data[i % 4]);
}

/** Open `url` in `page` (whose viewport is `size`) and take its picture.
 *  Throws on a page error, and when nothing ever shows. */
export async function capture(page, url, size) {
    const errors = [];
    page.on('pageerror', (e) => errors.push(`pageerror: ${e.message}`));
    page.on('console', (m) => {
        /* Browser auto-fetches (favicon.ico) are not part of the contract. */
        if (m.type() === 'error' && !m.text().startsWith('Failed to load resource')) {
            errors.push(`console.error: ${m.text()}`);
        }
    });
    await page.goto(url, { waitUntil: 'load' });
    await page.waitForFunction(() => window.__paintIdle === true, undefined, { timeout: 15000 });
    if (errors.length) throw new Error(`page errors:\n  ${errors.join('\n  ')}`);

    const deadline = Date.now() + SHOWN_TIMEOUT_MS;
    for (;;) {
        const picture = await page.screenshot({ clip: { x: 0, y: 0, ...size } });
        if (!isBlank(picture)) return picture;
        if (Date.now() > deadline) {
            throw new Error(`the page is still blank ${SHOWN_TIMEOUT_MS / 1000} s after the engine painted`);
        }
    }
}
