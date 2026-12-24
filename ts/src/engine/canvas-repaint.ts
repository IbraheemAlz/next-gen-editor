/* Issues #51 / #1179 - the pages are painted once for a burst of new page
 * canvases, and whoever waits for what the pages show waits for that paint too.
 * Kept out of `engine.worker.ts` (which imports the wasm engine and cannot be
 * loaded by vitest), so that the waiting is unit-tested: a wait that goes round
 * on promises alone never lets a timer or a message run, and a worker that does
 * so is lost for good. */

export class CanvasRepaint {
    /** Asked for and not begun. */
    private queued = false;
    /** The newest one, over when it has painted. */
    private newest: Promise<void> = Promise.resolve();

    /** @param turn run a step in its turn among the commands
     *  @param paint bring the pages up to date; in a turn, and never throws */
    constructor(
        private readonly turn: (step: () => Promise<void>) => Promise<void>,
        private readonly paint: () => Promise<void>,
    ) {}

    /** The hop through the event loop lets every registration that already waits
     *  there come first. Whoever asks once the paint has begun gets another one
     *  and never misses its canvas. */
    ask(): void {
        if (this.queued) return;
        this.queued = true;
        this.newest = new Promise<void>((go) => setTimeout(go, 0)).then(() =>
            this.turn(() => {
                this.queued = false;
                return this.paint();
            }),
        );
    }

    /** Once every command sent so far has run, the pages are painted, and what
     *  that started is over (`rest`). Never wait for it inside a turn. */
    async settled(rest: () => Promise<void>): Promise<void> {
        let seen: Promise<void>;
        do {
            seen = this.newest;
            await seen;
            await this.turn(async () => undefined);
            await rest();
        } while (seen !== this.newest);
    }
}
