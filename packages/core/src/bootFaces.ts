/* Issue #1135 - the editor starts with the fonts that are there. One font file
 * that did not come used to hold the start for ever: the rest is waited for as
 * long as a reader waits gladly, then asked for again behind his back. */

/** How long the start waits for the other faces once there is one to write
 *  with. A slow line brings the rest while the page is already open. */
export const PATIENCE_MS = 8_000;

/** When a face that did not come is asked for again; the last one repeats. */
export const ASK_AGAIN_MS = [5_000, 20_000, 60_000, 300_000] as const;

/** Resolves when all of `loads` have ended, however they did, or after
 *  `patience` ms as soon as one of them brought its face. Never rejects. */
export function enoughFaces(loads: Promise<unknown>[], patience = PATIENCE_MS): Promise<void> {
    return new Promise((resolve) => {
        let open = loads.length;
        let [one, late] = [false, false];
        const look = (): void => {
            if (open > 0 && !(late && one)) return;
            clearTimeout(limit);
            resolve();
        };
        const limit = setTimeout(() => {
            late = true;
            look();
        }, patience);
        for (const load of loads) {
            void load
                .then(
                    () => (one = true),
                    () => undefined,
                )
                .then(() => {
                    open -= 1;
                    look();
                });
        }
        look();
    });
}

/** Asks for what is `missing` until nothing is: after `ASK_AGAIN_MS`, and at
 *  once when the browser says that the connection is back. `ask` never
 *  rejects. Returns the end of it. */
export function keepAsking(
    missing: () => string[],
    ask: (ids: string[]) => Promise<unknown>,
): () => void {
    let [round, asking, over] = [0, false, false];
    let timer: ReturnType<typeof setTimeout> | undefined;
    const stop = (): void => {
        over = true;
        clearTimeout(timer);
        globalThis.removeEventListener?.('online', turn);
    };
    const wait = (): void => {
        const at = Math.min(round, ASK_AGAIN_MS.length - 1);
        timer = setTimeout(turn, ASK_AGAIN_MS[at]);
    };
    const turn = async (): Promise<void> => {
        if (asking || over) return;
        clearTimeout(timer);
        const ids = missing();
        if (ids.length > 0) {
            asking = true;
            await ask(ids);
            asking = false;
            round += 1;
        }
        if (over) return;
        if (missing().length === 0) stop();
        else wait();
    };
    globalThis.addEventListener?.('online', turn);
    wait();
    return stop;
}
