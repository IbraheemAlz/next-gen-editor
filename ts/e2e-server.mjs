/* The editor for the browser tests (`playwright.config.ts`): one bundle with
 * the development switches on (`import.meta.env.DEV`), on this checkout's port
 * or on the next one when another checkout holds it (issue #621).
 *
 * It was a dev server. But every test opens a fresh browser, which asks that
 * for 250 files where the bundle has 14, and it goes on compiling, optimizing
 * and reloading while the tests run. */
import { mkdirSync } from 'node:fs';
import { resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { build, preview } from 'vite';
import { listenOnFirstFree } from '../tools/lib/listen.mjs';
import { devServerPorts } from '../tools/lib/port.mjs';

process.env.NODE_ENV = 'development';
const root = fileURLToPath(new URL('.', import.meta.url));
/* The port is this process's alone, and so is the folder named after it. */
const bundle = (port) => resolve(root, 'node_modules/.vite-e2e', String(port));

const port = await listenOnFirstFree(devServerPorts(resolve(root, '..')), (port) => {
    mkdirSync(bundle(port), { recursive: true });
    return preview({ root, build: { outDir: bundle(port) }, preview: { port, strictPort: true } });
});
await build({
    root,
    logLevel: 'warn',
    build: {
        outDir: bundle(port),
        emptyOutDir: true,
        minify: false,
        sourcemap: false,
        reportCompressedSize: false,
    },
});
/* `playwright.config.ts` waits for this line and reads the port from it. */
console.log(`[e2e-server] on port ${port}`);
