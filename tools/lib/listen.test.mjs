import { createServer } from 'node:http';
import { afterEach, describe, expect, it } from 'vitest';
import { listenOnFirstFree } from './listen.mjs';

const servers = [];
async function closeAll() {
    while (servers.length) await new Promise((r) => servers.pop().close(r));
}
afterEach(closeAll);

/** What a server of this repository does: hold the port, or fail. */
const listen = (port) =>
    new Promise((done, failed) => {
        const server = createServer();
        server.once('error', failed);
        server.listen(port, 'localhost', () => {
            servers.push(server);
            done(server.address().port);
        });
    });

/** Three ports nobody holds, asked of the system (issue #1096): any number
 *  written here can be held by another checkout that runs this very test. */
async function freePorts() {
    const ports = [await listen(0), await listen(0), await listen(0)];
    await closeAll();
    return ports;
}

describe('listenOnFirstFree (issue #621)', () => {
    it('two checkouts with the same list get a port each', async () => {
        const ports = await freePorts();
        expect(await listenOnFirstFree(ports, listen)).toBe(ports[0]);
        expect(await listenOnFirstFree(ports, listen)).toBe(ports[1]);
    });

    it('two that start at the same moment do too', async () => {
        const ports = await freePorts();
        const got = await Promise.all([listenOnFirstFree(ports, listen), listenOnFirstFree(ports, listen)]);
        expect(new Set(got)).toEqual(new Set(ports.slice(0, 2)));
    });

    it('one port is an order: taken means failure', async () => {
        const port = await listen(0);
        await expect(listenOnFirstFree([port], listen)).rejects.toThrow('EADDRINUSE');
    });

    it("reads Vite's word for a taken port, and passes any other failure on", async () => {
        const vite = (port) => {
            if (port === 1) throw new Error('Port 1 is already in use');
            if (port === 2) throw new Error('no vite.config.ts');
        };
        await expect(listenOnFirstFree([1, 2, 3], async (p) => vite(p))).rejects.toThrow('no vite.config.ts');
        expect(await listenOnFirstFree([1, 3], async (p) => vite(p))).toBe(3);
    });
});
