/** `run`, one at a time: called again while it runs, nothing happens. A
 *  dialog stays open until the engine has answered, and Enter pressed twice
 *  must not insert twice. */
export function oneAtATime(run: () => Promise<void>): () => Promise<void> {
    let running = false;
    return async () => {
        if (running) return;
        running = true;
        try {
            await run();
        } finally {
            running = false;
        }
    };
}
