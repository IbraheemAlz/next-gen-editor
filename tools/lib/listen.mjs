/** Node's own error, and what Vite makes of it under `strictPort`. */
const isTaken = (e) => e?.code === 'EADDRINUSE' || /^Port \d+ is already in use/.test(e?.message);

/**
 * Listen on the first of `ports` that nobody holds, and say which it is.
 * `listen(port)` must fail when the port is taken: holding it is the claim, a
 * look at whether it is free would go stale before the server has it. A list of
 * one port is an order: taken means failure.
 *
 * @param {number[]} ports
 * @param {(port: number) => Promise<unknown>} listen
 */
export async function listenOnFirstFree(ports, listen) {
    for (const port of ports) {
        try {
            await listen(port);
            return port;
        } catch (e) {
            if (!isTaken(e) || port === ports.at(-1)) throw e;
        }
    }
    throw new Error('no port to listen on');
}
