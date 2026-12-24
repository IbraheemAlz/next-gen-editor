/* The editor's dev server on this checkout's port, or on the next one when
 * another checkout holds it (issue #621). `playwright.config.ts` reads the port
 * from the last line. */
import { fileURLToPath } from 'node:url';
import { resolve } from 'node:path';
import { createServer } from 'vite';
import { listenOnFirstFree } from '../tools/lib/listen.mjs';
import { devServerPorts } from '../tools/lib/port.mjs';

const root = fileURLToPath(new URL('.', import.meta.url));
const port = await listenOnFirstFree(devServerPorts(resolve(root, '..')), async (port) => {
    const server = await createServer({ root, server: { port, strictPort: true } });
    try {
        await server.listen();
    } catch (e) {
        await server.close();
        throw e;
    }
});
console.log(`[dev-server] on port ${port}`);
