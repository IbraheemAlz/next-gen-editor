import { test, expect, type Page } from '@playwright/test';

/* Issue #54 regression guard — the seed document must be VISIBLE after a
 * fresh load with zero interaction, on whichever renderer the probe
 * picked (Canvas2D in CI-class environments, Vello on WebGPU hardware).
 *
 * This is a PRESENTATION-level assertion, so it needs a real compositor:
 * the headless full-app screenshot is a documented false negative (see
 * CLAUDE.md "Known issue — headless Chrome does not composite the
 * interactive canvas"). Run it explicitly, headed:
 *
 *     HEADFUL=1 pnpm exec playwright test first-paint --headed
 *
 * It self-skips otherwise so the default (headless) e2e sweep stays
 * green and honest — a headless pass here would prove nothing. CI runs it
 * in a window on a virtual screen (`ci.yml`, job `qa-harness`, issue #699).
 */

const RELOADS = 10;

/** What the first page shows, counted in pixels. */
interface Shown {
    /** Opaque and not white: letters. */
    ink: number;
    /** Opaque and white: paper. */
    paper: number;
    size: string;
}

/* Draw the (transferred) page-0 canvas into a scratch canvas and count OPAQUE
   non-white pixels: `drawImage` samples the same composited frame the user sees.
   The opacity guard is load-bearing: a NEVER-presented canvas reads back as
   transparent black, which a plain "non-white" count would happily mistake for
   ink (verified live on the Vello boot path, 2026-07-04). A presented seed frame
   is an opaque white page with ~2000 glyph pixels. */
const look = (page: Page): Promise<Shown> =>
    page.evaluate(() => {
        const el = document.querySelector<HTMLCanvasElement>(
            '.editor-page[data-page-index="0"] canvas',
        );
        if (!el) return { ink: -1, paper: -1, size: 'no canvas' };
        const rect = el.getBoundingClientRect();
        const c = document.createElement('canvas');
        c.width = Math.max(1, Math.round(rect.width * devicePixelRatio));
        c.height = Math.max(1, Math.round(rect.height * devicePixelRatio));
        const ctx = c.getContext('2d')!;
        ctx.drawImage(el, 0, 0, c.width, c.height);
        const d = ctx.getImageData(0, 0, c.width, c.height).data;
        const shown = { ink: 0, paper: 0, size: `${c.width} x ${c.height}` };
        for (let p = 0; p < d.length; p += 4) {
            if (d[p + 3]! <= 200) continue;
            const white = d[p]! >= 250 && d[p + 1]! >= 250 && d[p + 2]! >= 250;
            shown[white ? 'paper' : 'ink']++;
        }
        return shown;
    });

/** A page that stayed blank: what it shows, whether the page and the engine still
 *  answer, and whether another frame, or an edit, brings the letters. */
async function whyBlank(page: Page): Promise<Record<string, unknown>> {
    const before = await look(page);
    const alive = await page.evaluate(async () => {
        const from = performance.now();
        let frames = 0;
        const count = () => requestAnimationFrame(() => (frames++, count()));
        count();
        const answer = (window as any).__dispatch({ type: 'REQUEST_STATS' });
        const late = new Promise((r) => setTimeout(r, 1_000, undefined));
        const engine = await Promise.race([answer.then(() => performance.now() - from), late]);
        await late;
        const { visibilityState } = document;
        return { engine, frames, visibilityState, focus: document.hasFocus() };
    });
    const after = async (cmd: object): Promise<number> => {
        await page.evaluate((c) => void (window as any).__dispatch(c), cmd);
        await page.waitForTimeout(700);
        return (await look(page)).ink;
    };
    const viewport = { x: 0, y: 0, w: 0, h: 0 };
    const paint = await after({ type: 'REQUEST_PAINT', viewport, dirty: undefined });
    const edit = await after({ type: 'INSERT_TEXT', at: undefined, text: 'x' });
    return { ...before, ...alive, inkAfterPaint: paint, inkAfterEdit: edit };
}

test.describe('first paint stays visible (#54)', () => {
    test.skip(
        !process.env.HEADFUL,
        'needs a real compositor — run: HEADFUL=1 pnpm exec playwright test first-paint --headed',
    );

    test(`seed text visible on ${RELOADS}/${RELOADS} fresh loads, no interaction`, async ({
        page,
        browser,
    }) => {
        test.setTimeout(170_000);
        const said: string[] = [];
        page.on('console', (line) => said.push(`${line.type()}: ${line.text()}`));
        page.on('response', (r) => r.status() >= 400 && said.push(`${r.status()}: ${r.url()}`));
        const blank: string[] = [];
        for (let i = 1; i <= RELOADS; i++) {
            said.length = 0;
            await page.goto('/');
            await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
                timeout: 20_000,
            });
            const painted = await page.evaluate(() => Math.round(performance.now()));
            /* The worker answers when it has painted; the browser shows that
               frame when the worker rests, a moment later while it still
               reads fonts. A page that stays blank is the fault. */
            const shows = expect
                .poll(async () => (await look(page)).ink, { timeout: 5_000 })
                .toBeGreaterThan(500);
            if (await shows.then(() => false, () => true)) {
                const saw = JSON.stringify({ painted, ...(await whyBlank(page)) });
                blank.push(`load ${i} of ${RELOADS} ${saw}`, ...said.map((line) => `    ${line}`));
                await page.screenshot({ path: test.info().outputPath(`load-${i}.png`) });
            }
        }
        if (blank.length === 0) return;
        /* It fails where nobody can look (issue #699): which loads, what was
           there, what brings the letters, and what the browser draws with. */
        await page.goto('chrome://gpu').catch(() => undefined);
        await page.waitForTimeout(2_000);
        const gpu = await page
            .evaluate(() => document.querySelector('info-view')?.shadowRoot?.textContent)
            .catch(() => undefined);
        const report = gpu?.slice(gpu.indexOf('Graphics Feature Status')) ?? 'chrome://gpu is silent';
        blank.push(`Chrome ${browser.version()}`, report.replace(/\s+/g, ' ').slice(0, 4_000));
        throw new Error(`the first page stays blank\n${blank.join('\n')}`);
    });
});
