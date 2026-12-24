/** Issue #674 — `job` once at a time: a call while it runs waits for ONE more
 *  run behind it, with every other call of that time. A burst of calls costs
 *  two runs, and each caller gets one that began after it asked. */
export function oneBehind(job: () => Promise<void>): () => Promise<void> {
    let running: Promise<void> | undefined;
    let next: Promise<void> | undefined;
    const run = (): Promise<void> => {
        next = undefined;
        running = job().finally(() => (running = undefined));
        return running;
    };
    return () => {
        if (running) next ??= running.then(run, run);
        return next ?? run();
    };
}
