import { test, expect } from '@playwright/test';
import { boot, settle } from './helpers/editor';

/* D2.8 exit gate: backpressure. 1 000 commands sent in one burst are all
   answered: none is lost, none is answered twice, and the answers come in the
   order of the questions.
   The < 1 s budget is NOT asserted here (issue #956, same class as #425 and
   #452: a wall-clock assertion fails under machine load with the code
   unchanged); it is `commandBurstMs` in `node tools/perf/run.mjs --strict`. */
test('1000 commands sent at once are all answered, once each and in order', async ({ page }) => {
    /* The raw traffic: the client drops a second answer without a word. */
    await page.addInitScript(() => {
        const traffic = ((window as any).__traffic = { asked: [] as number[], answered: [] as number[] });
        const NativeWorker = window.Worker;
        window.Worker = class extends NativeWorker {
            constructor(url: string | URL, options?: WorkerOptions) {
                super(url, options);
                this.addEventListener('message', (e) => {
                    if (e.data?.evt?.type === 'PONG') traffic.answered.push(e.data.id);
                });
            }
            override postMessage(message: any, transfer?: any): void {
                if (message?.cmd?.type === 'PING') traffic.asked.push(message.id);
                super.postMessage(message, transfer);
            }
        };
    });
    await boot(page);

    const { elapsedMs, pongs } = await page.evaluate(async () => {
        const dispatch = (window as any).__dispatch as (c: unknown) => Promise<{ type: string }>;
        let pongs = 0;
        const t0 = performance.now();
        for (let i = 0; i < 1000; i++) {
            void dispatch({ type: 'PING' }).then((e) => (pongs += e.type === 'PONG' ? 1 : 0));
        }
        /* The engine answers in order: once this one is answered, an answer
           that is still missing is lost. */
        await dispatch({ type: 'PING' });
        return { elapsedMs: performance.now() - t0, pongs };
    });
    console.log(`[throughput] 1000 commands in ${elapsedMs.toFixed(1)} ms`);
    expect(pongs, 'every command resolved with PONG').toBe(1000);

    await settle(page);
    const { asked, answered } = await page.evaluate(
        () => (window as any).__traffic as { asked: number[]; answered: number[] },
    );
    expect(asked).toHaveLength(1001);
    expect(answered, 'one answer per command, in order').toEqual(asked);
});
