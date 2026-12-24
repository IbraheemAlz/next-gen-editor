import { test, expect } from '@playwright/test';
import { execFile } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { promisify } from 'node:util';
import { preview } from 'vite';

const run = promisify(execFile);
const TS_DIR = resolve(dirname(fileURLToPath(import.meta.url)), '..');

/* Issue #340 - the `window.__*` dev hooks and the `?telemetryEndpoint=` URL
   parameter are build-time gated. This spec builds the app the way a
   release does (`vite build`, NO `VITE_NGE_DEV_HOOKS`), serves it with
   `vite preview` on a free port, and proves a production page exposes no
   engine handle and does not let the URL pick a telemetry sink. A second
   build WITH the flag proves the gate is the flag, not an accident.
   Issue #389 extends the same contract to the remaining debug surfaces: the
   fixed `#stats` box (gone everywhere - the Dev HUD owns the readout),
   `window.__lastStats`, the `?clipboardPrefetch=0` URL parameter and the
   Settings menu's URL-driven renderer switch. */

function envWithout(...names: string[]): NodeJS.ProcessEnv {
    const env = { ...process.env };
    for (const n of names) delete env[n];
    return env;
}

async function buildAndServe(
    outDir: string,
    env: NodeJS.ProcessEnv,
): Promise<{ url: string; stop: () => Promise<void> }> {
    await run(
        'pnpm',
        ['exec', 'vite', 'build', '--outDir', outDir, '--emptyOutDir', '--sourcemap', 'false'],
        { cwd: TS_DIR, env, maxBuffer: 64 * 1024 * 1024 },
    );
    /* It takes the next port when another run holds this one. */
    const server = await preview({
        root: TS_DIR,
        logLevel: 'error',
        build: { outDir },
        preview: { strictPort: false },
    });
    return { url: server.resolvedUrls!.local[0]!, stop: () => server.close() };
}

const HOOKS = [
    '__dispatch',
    '__engineClient',
    '__setTelemetryEnabled',
    '__fontRegistry',
    '__telemetryFlush',
    '__clipboardPrefetch',
    '__forceContextLoss',
    '__lastStats',
] as const;

test('a production build exposes no engine hooks on window (#340)', async ({ page }) => {
    test.setTimeout(240_000);
    const outDir = mkdtempSync(join(tmpdir(), 'nge-prod-build-'));
    const server = await buildAndServe(
        outDir,
        envWithout('VITE_NGE_DEV_HOOKS', 'VITE_NGE_DEMO_PAGE'),
    );
    try {
        const requests: string[] = [];
        page.on('request', (r) => requests.push(r.url()));
        const bootErrors: string[] = [];
        page.on('console', (m) => {
            if (m.type() === 'error' && m.text().startsWith('[boot]')) bootErrors.push(m.text());
        });
        await page.addInitScript(() => {
            const w = window as any;
            w.__initMsgs = [];
            const post = Worker.prototype.postMessage;
            Worker.prototype.postMessage = function (this: Worker, msg: any, ...rest: any[]) {
                if (msg && msg.type === 'INIT') w.__initMsgs.push({ mockBackend: msg.mockBackend });
                return (post as any).call(this, msg, ...rest);
            } as typeof Worker.prototype.postMessage;
        });
        /* The URL tries to choose a telemetry sink: a production page must
           ignore it (and telemetry is opt-in anyway). */
        await page.goto(
            `${server.url}?telemetryEndpoint=http://127.0.0.1:9/evil&clipboardPrefetch=0&mockBackend=vello`,
        );
        await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
            timeout: 60_000,
        });
        const present = await page.evaluate(
            (names: readonly string[]) =>
                names.filter((n) => (window as unknown as Record<string, unknown>)[n] !== undefined),
            HOOKS,
        );
        expect(present, 'dev hooks present on a production page').toEqual([]);
        expect(await page.evaluate(() => (window as any).__dispatch === undefined)).toBe(true);
        expect(requests.filter((u) => u.startsWith('http://127.0.0.1:9'))).toEqual([]);
        /* The app itself works: the shell mounted. */
        await expect(page.locator('.nge-shell')).toBeVisible();
        /* Issue #932 - a user starts on an EMPTY page in Word's look for a new
           document, ready to type on, and no font is called replaced. */
        await expect(page.locator('.nge-toast__message'), 'no warning at the start').toHaveCount(0);
        expect(bootErrors).toEqual([]);
        const mirror = page.locator('.a11y-mirror p');
        await expect(mirror).toHaveCount(1);
        await expect(mirror).toHaveText('');
        await expect(page.locator('.nge-styles__trigger')).toHaveText(/Normal/);
        await expect(page.locator('.nge-font__family option:checked')).toHaveText('Arial');
        await expect(page.locator('.nge-font__size')).toHaveValue('12');
        await expect(page.locator('.nge-font__source')).toHaveCount(0);
        await expect(page.locator('textarea[data-nge-hidden-input]')).toBeFocused();
        await page.keyboard.type('Typed');
        await expect(mirror).toHaveText('Typed');
        /* Issue #389 - no fixed #stats debug box, and the URL parameter
           cannot switch the clipboard prefetch off. */
        await expect(page.locator('#stats')).toHaveCount(0);
        await expect(page.locator('textarea[data-nge-hidden-input]')).toHaveAttribute(
            'data-clipboard-prefetch',
            'on',
        );
        /* Issue #863 - the renderer is a matter for who builds the editor,
           not for who writes in it: the menu of a release has the user's own
           settings alone. */
        await page.getByRole('button', { name: 'Settings' }).click();
        await expect(page.locator('.nge-settings__menu')).toBeVisible();
        await expect(page.locator('.nge-settings__menu').getByRole('menuitem')).toHaveText([
            /^Keyboard shortcuts…/,
            /^Your name…/,
        ]);
        await expect(
            page.getByRole('menuitemcheckbox', { name: /telemetry/ }),
        ).toBeVisible();
        /* Issue #428 - `?mockBackend=` is gated like the other debug URL
           parameters: the production INIT message never carries it. */
        const init = await page.evaluate(() => (window as any).__initMsgs as Array<Record<string, unknown>>);
        expect(init.length).toBeGreaterThan(0);
        expect(init.every((m) => m.mockBackend === undefined)).toBe(true);
    } finally {
        await server.stop();
        rmSync(outDir, { recursive: true, force: true });
    }
});

test('a build made with VITE_NGE_DEV_HOOKS=1 installs the hooks (#340)', async ({ page }) => {
    test.setTimeout(240_000);
    const outDir = mkdtempSync(join(tmpdir(), 'nge-prod-build-hooks-'));
    const server = await buildAndServe(outDir, { ...process.env, VITE_NGE_DEV_HOOKS: '1' });
    try {
        await page.addInitScript(() => {
            const w = window as any;
            w.__initMsgs = [];
            const post = Worker.prototype.postMessage;
            Worker.prototype.postMessage = function (this: Worker, msg: any, ...rest: any[]) {
                if (msg && msg.type === 'INIT') w.__initMsgs.push({ mockBackend: msg.mockBackend });
                return (post as any).call(this, msg, ...rest);
            } as typeof Worker.prototype.postMessage;
        });
        await page.goto(`${server.url}?clipboardPrefetch=0&mockBackend=vello`);
        await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
            timeout: 60_000,
        });
        const evt = await page.evaluate(
            () => (window as any).__dispatch({ type: 'PING' }) as Promise<{ type: string }>,
        );
        expect(evt.type).toBe('PONG');
        expect(await page.evaluate(() => typeof (window as any).__engineClient)).toBe('object');
        expect(await page.evaluate(() => typeof (window as any).__setTelemetryEnabled)).toBe(
            'function',
        );
        /* Issue #389 - under the flag the URL parameter and the renderer
           switch are honoured, `__lastStats` fills, and still no #stats box. */
        await expect(page.locator('textarea[data-nge-hidden-input]')).toHaveAttribute(
            'data-clipboard-prefetch',
            'off',
        );
        await expect(page.locator('#stats')).toHaveCount(0);
        await page.waitForFunction(() => (window as any).__lastStats !== undefined, undefined, {
            timeout: 15_000,
        });
        await page.getByRole('button', { name: 'Settings' }).click();
        await expect(page.getByRole('menuitem', { name: /Switch to Vello/ })).toBeVisible();
        /* Issue #428 - under the flag the INIT message does carry it. */
        const init = await page.evaluate(() => (window as any).__initMsgs as Array<Record<string, unknown>>);
        expect(init.some((m) => m.mockBackend === 'vello')).toBe(true);
    } finally {
        await server.stop();
        rmSync(outDir, { recursive: true, force: true });
    }
});
