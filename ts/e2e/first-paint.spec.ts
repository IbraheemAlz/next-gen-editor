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

test.describe('first paint stays visible (#54)', () => {
    test.skip(
        !process.env.HEADFUL,
        'needs a real compositor — run: HEADFUL=1 pnpm exec playwright test first-paint --headed',
    );

    test(`seed text visible on ${RELOADS}/${RELOADS} fresh loads, no interaction`, async ({
        page,
    }) => {
        test.setTimeout(180_000);
        const said: string[] = [];
        page.on('console', (line) => said.push(`${line.type()}: ${line.text()}`));
        for (let i = 1; i <= RELOADS; i++) {
            said.length = 0;
            await page.goto('/');
            await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
                timeout: 20_000,
            });
            /* The worker answers when it has painted; the browser shows that
               frame when the worker rests, a moment later while it still
               reads fonts. A page that stays blank is the fault. */
            let shown: Shown | undefined;
            await expect
                .poll(async () => (shown = await look(page)).ink, { timeout: 5_000 })
                .toBeGreaterThan(500)
                .catch(async () => {
                    /* It fails where nobody can look (issue #699): say what was
                       there, a page without letters or no page at all. */
                    await page.screenshot({ path: test.info().outputPath('screen.png') });
                    const saw = JSON.stringify({ ...shown, later: await look(page) });
                    throw new Error(`load ${i} of ${RELOADS} shows ${saw}\n${said.join('\n')}`);
                });
        }
    });
});
