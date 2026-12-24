import { defineConfig } from '@playwright/test';
import { mkdirSync, renameSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { fileURLToPath } from 'node:url';
import { join, dirname, resolve } from 'node:path';
import { devServerPort, telemetrySinkPort, telemetrySinkPorts } from '../tools/lib/port.mjs';

/* Phase 2 exit-gate e2e suite (PHASE_2_BRIDGE_MEMORY.md §11).
 *
 * Runs against a bundle of the editor (`e2e-server.mjs`), served with the
 * COOP/COEP headers that SharedArrayBuffer + cross-origin isolation require.
 * How to write a test here: `e2e/README.md`. Uses the system Chrome
 * (`channel: 'chrome'`) so no Playwright browser download is needed —
 * consistent with tools/visual-diff. */

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = resolve(HERE, '..');

/* Issue #205 — parallel-worktree port trap. A fixed port 5173 +
 * `reuseExistingServer: true` meant a *different* worktree's (or the main
 * checkout's) already-running Vite server silently satisfied this config's
 * health check, so specs ran against the wrong tree's code and passed/failed
 * for the wrong reason — a false-green hazard for the parallel-agent
 * workflow (CLAUDE.md "Parallel agents in git worktrees").
 *
 * Fix: derive the port from a stable hash of the absolute repo root (+ a
 * salt, so different services never collide with each other even though
 * they hash the same root), so the main checkout and every worktree land on
 * their own port. Two of them can hash to the same one (issue #621), so each
 * server starts there and takes the next free port when it is taken; it says
 * which, and Playwright sets `PW_PORT` / `PW_TELEMETRY_PORT` from that line for
 * the test workers. Set by hand, either one is an order (issue #792). A server
 * that already runs is never trusted; `PW_REUSE_SERVER=1` opts back into that
 * for fast local iteration (the telemetry sink too).
 *
 * Issue #470 — the derivation (and `PW_PORT`) now lives in ONE shared module,
 * `tools/lib/port.mjs`, so the `tools/*` harnesses (perf, memory-profile,
 * pdf-validate, visual-diff) resolve the very same port instead of assuming
 * 5173. 5200-5999 (800-wide) for the dev server, 4200-4999 for the sink. */
const PORT = devServerPort(REPO_ROOT);
const REUSE_SERVER = process.env.PW_REUSE_SERVER === '1';
const BASE_URL = `http://localhost:${PORT}`;

/* Issue #86 — D5.7 real telemetry: the tiny Node receiver `telemetry.spec.ts`
 * points `?telemetryEndpoint=` at. Issue #205 extends the same per-checkout
 * derivation here: a distinct salt (`::telemetry-sink`) on the same
 * REPO_ROOT seed, in a disjoint range (4200-4999) so it can never collide
 * with the dev-server port above even for a checkout path that hashes to
 * the same offset in both ranges. The specs ask `helpers/telemetry.ts`, which
 * gives each test a box of its own in the sink. */
const TELEMETRY_SINK_ENTRY = join(HERE, '..', 'tools', 'telemetry-sink', 'run.mjs');
const TELEMETRY_SINK_OUT = join(HERE, '..', 'tools', 'telemetry-sink', '.e2e-received.jsonl');

/* Chrome writes a download into the desktop's Downloads folder first and syncs
 * it to the disk, then moves it to Playwright's own folder, on the disk again,
 * which removes it with the page. Under a busy disk one File > Save took 20 to
 * 60 s that way (2026-12-24: saves timed out in three specs with the code
 * unchanged) and closing the page of a test that had saved up to 17 s; killed
 * runs left their parts in the developer's Downloads. Both are one folder in the
 * temporary directory for this run's browsers (the first through
 * `xdg-user-dirs`, on Linux only). */
const DESKTOP = join(tmpdir(), `nge-e2e-desktop-${process.getuid?.() ?? 0}`);
const DOWNLOADS = join(DESKTOP, 'downloads');
mkdirSync(DOWNLOADS, { recursive: true });
/* Every process of every run writes this while others read it: in one step. */
const USER_DIRS = join(DESKTOP, 'user-dirs.dirs');
writeFileSync(`${USER_DIRS}.${process.pid}`, `XDG_DOWNLOAD_DIR="${DOWNLOADS}"\n`);
renameSync(`${USER_DIRS}.${process.pid}`, USER_DIRS);

/** When a server is up: it says on which port, or something answers at `url`
 *  that this run was told to reuse. */
const upWhen = (says: RegExp, url: string) =>
    REUSE_SERVER ? { url, reuseExistingServer: true } : { wait: { stdout: says } };

export default defineConfig({
    testDir: './e2e',
    /* A book of 300 pages has the time of an hour's typing: its ten tests take
     * about 20 minutes, as long as all others together. `PW_BOOK=1 pnpm exec
     * playwright test book-` runs them. */
    testIgnore: process.env.PW_BOOK ? [] : /\/book-[a-z]+\.spec\.ts$/,
    timeout: 30_000,
    /* A machine many checkouts share answers late, not wrongly: a run on one
     * may wait longer for what a test expects (`E2E_EXPECT_TIMEOUT`, in ms). */
    expect: { timeout: Number(process.env.E2E_EXPECT_TIMEOUT) || 5_000 },
    /* Files can run side by side: every test has its own page, storage and box
     * in the telemetry sink, and none measures time (that is `tools/perf`).
     * Three do on CI's 4 CPUs, where one took 19 of the job's 20 minutes; one
     * locally, where many checkouts share a machine (`--workers=4` otherwise). */
    workers: process.env.CI ? 3 : 1,
    /* Issue #230 — CI is now a blocking gate on this suite. The one retry was
     * for a rare flake of the dev server (its dependency optimizer reloaded the
     * page in mid-test), which the bundle cannot have; a genuine regression
     * fails the retry too. Local runs stay retry-free so a flaky spec is loud,
     * not silently green on attempt 2. */
    retries: process.env.CI ? 1 : 0,
    /* Issue #688 - a committed `test.only` / `describe.only` makes Playwright
     * run just the focused tests and still exit 0, so the blocking `e2e` job
     * would read green on one test instead of the whole suite. Under CI the
     * run fails outright when any focus marker is present. */
    forbidOnly: !!process.env.CI,
    reporter: 'list',
    use: {
        baseURL: BASE_URL,
        channel: 'chrome',
        headless: true,
        launchOptions: {
            env: {
                ...process.env,
                XDG_CONFIG_HOME: DESKTOP,
                FONTCONFIG_FILE: join(HERE, 'e2e', 'fonts.conf'),
            } as Record<string, string>,
            /* Issue #895 - File > Open and Save show Chrome's own boxes, which
             * nothing can drive: without the API they are a file input and a
             * download, as in every other browser. A spec about the user's own
             * files brings its own boxes (`e2e/helpers/disk.ts`). Issue #907 -
             * nor can the question for the fonts of this computer be answered:
             * `computer-fonts.spec.ts` brings its own fonts. */
            args: ['--disable-blink-features=FileSystemAccessLocal,FontAccess'],
            downloadsPath: DOWNLOADS,
        },
    },
    webServer: [
        {
            command: 'node e2e-server.mjs',
            /* Issue #340 - the dev hooks (window.__dispatch, ...) are build-time
             * gated; this bundle has them already, the flag keeps the contract
             * explicit. The specs stand on the demo line, not on the empty page
             * a user gets (`demoStartPage`, ts/src/dev-hooks.ts). */
            env: { VITE_NGE_DEV_HOOKS: '1', VITE_NGE_DEMO_PAGE: '1' },
            ...upWhen(/\[e2e-server\] on port (?<PW_PORT>\d+)\n/, BASE_URL),
            timeout: 60_000,
        },
        /* Issue #86 — D5.7 real telemetry: `telemetry.spec.ts` points the
           collector at this sink via `?telemetryEndpoint=` and asserts
           against its `/received` list. */
        {
            command: `node ${TELEMETRY_SINK_ENTRY} --port ${telemetrySinkPorts(REPO_ROOT)} --out ${TELEMETRY_SINK_OUT}`,
            ...upWhen(
                /\[telemetry-sink\] listening on http:\/\/localhost:(?<PW_TELEMETRY_PORT>\d+)\//,
                `http://localhost:${telemetrySinkPort(REPO_ROOT)}/health`,
            ),
            timeout: 30_000,
        },
    ],
});
