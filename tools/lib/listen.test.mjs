import { createServer } from 'node:http';
import { afterEach, describe, expect, it } from 'vitest';
import { listenOnFirstFree } from './listen.mjs';

const servers = [];
afterEach(async () => {
    while (servers.length) await new Promise((r) => servers.pop().close(r));
});

/** What a server of this repository does: hold the port, or fail. */
const listen = (port) =>
    new Promise((done, failed) => {
        const server = createServer();
        server.once('error', failed);
        server.listen(port, 'localhost', () => {
            servers.push(server);
            done();
        });
    });
const PORTS = [47311, 47312, 47313];

describe('listenOnFirstFree (issue #621)', () => {
    it('two checkouts with the same list get a port each', async () => {
        expect(await listenOnFirstFree(PORTS, listen)).toBe(47311);
        expect(await listenOnFirstFree(PORTS, listen)).toBe(47312);
    });

    it('two that start at the same moment do too', async () => {
        const got = await Promise.all([listenOnFirstFree(PORTS, listen), listenOnFirstFree(PORTS, listen)]);
        expect(got.sort()).toEqual([47311, 47312]);
    });

    it('one port is an order: taken means failure', async () => {
        await listen(47311);
        await expect(listenOnFirstFree([47311], listen)).rejects.toThrow('EADDRINUSE');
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
