import { defineConfig, type Plugin } from 'vite';
import path from 'node:path';
import { execFileSync } from 'node:child_process';
import solid from 'vite-plugin-solid';
import { slowEngineMs, slowPageScript } from '../tools/lib/slow-page.mjs';

/**
 * Cross-origin isolation headers — required for SharedArrayBuffer + WASM
 * threading in later phases. Applied to dev + preview.
 */
const isolationHeaders = {
    'Cross-Origin-Opener-Policy': 'same-origin',
    'Cross-Origin-Embedder-Policy': 'require-corp',
    'Cross-Origin-Resource-Policy': 'same-origin',
};

const REPO_ROOT = path.resolve(__dirname, '..');

/**
 * Issue #205 — parallel-worktree port trap. Several worktrees of this repo
 * (plus the main checkout) can each run `pnpm dev`; when a Playwright run
 * (or a developer) hits `localhost:<port>`, it has no way to tell *which*
 * checkout answered short of this line. Printing the served absolute path
 * + short commit SHA on every boot makes a mismatch visible at a glance
 * instead of specs silently exercising the wrong tree. The `X-NGE-Root` header
 * (below) says the same to `tools/lib/dev-server.mjs`.
 */
function printCheckoutBanner(): Plugin {
    return {
        name: 'print-checkout-banner',
        configureServer(server) {
            server.httpServer?.once('listening', () => {
                let commit = 'unknown';
                try {
                    commit = execFileSync('git', ['rev-parse', '--short', 'HEAD'], {
                        cwd: REPO_ROOT,
                        stdio: ['ignore', 'pipe', 'ignore'],
                    })
                        .toString()
                        .trim();
                } catch {
                    /* not a git checkout, or git unavailable — non-fatal, just label it unknown */
                }
                console.log(`  ➔  serving ${REPO_ROOT} @ ${commit}`);
            });
        },
    };
}

/** `PW_SLOW_ENGINE=<ms>`: the editor waits that much longer for every answer,
 *  to find the specs that depend on the machine's speed. Never in a release
 *  build, only on the dev server and in the bundle of the browser tests. */
function slowEngineOnDemand(): Plugin {
    const ms = slowEngineMs();
    return {
        name: 'slow-engine-on-demand',
        apply: (_config, { command }) =>
            command === 'serve' || process.env.NODE_ENV === 'development',
        transformIndexHtml: () =>
            ms > 0
                ? [{ tag: 'script', injectTo: 'head-prepend', children: slowPageScript(ms) }]
                : [],
    };
}

export default defineConfig({
    root: '.',
    /* Relative base so the built site works both at the domain root (local
       `pnpm preview`) and under a GitHub Pages subpath
       (https://<user>.github.io/next-gen-editor/). */
    base: './',
    plugins: [solid(), printCheckoutBanner(), slowEngineOnDemand()],
    server: {
        headers: { ...isolationHeaders, 'X-NGE-Root': encodeURIComponent(REPO_ROOT) },
        port: 5173,
        strictPort: true,
        /**
         * Allow Vite to serve files from the workspace root so the worker
         * can import the wasm-pack output at `../crates/engine-wasm/pkg/`.
         */
        fs: {
            allow: [REPO_ROOT],
        },
    },
    preview: {
        headers: isolationHeaders,
        port: 4173,
        strictPort: true,
    },
    worker: {
        format: 'es',
    },
    build: {
        target: 'es2024',
        sourcemap: true,
    },
});
