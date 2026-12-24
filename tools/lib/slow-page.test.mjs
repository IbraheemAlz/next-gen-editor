import { describe, expect, it, vi } from 'vitest';
import { slowEngineMs, slowPageScript } from './slow-page.mjs';

/** A page with a worker that echoes, slowed down by the script's own text (as
 *  the dev server serves it). */
function slowedPage(ms) {
    class EchoWorker extends EventTarget {
        received = [];
        terminated = false;
        rawTraffic = [];
        constructor() {
            super();
            this.addEventListener('message', (e) => this.rawTraffic.push(e.data));
        }
        postMessage(message, transfer) {
            this.received.push(message);
            structuredClone(message, { transfer });
            queueMicrotask(() => this.dispatchEvent(new MessageEvent('message', { data: message })));
        }
        terminate() {
            this.terminated = true;
        }
    }
    const window = {
        Worker: EchoWorker,
        Blob: class {},
        fetch: async (url) => `answer of ${url}`,
    };
    new Function('window', slowPageScript(ms))(window);
    return window;
}

describe('slowPage', () => {
    it('answers later, in order, to a listener and to onmessage alike', async () => {
        const page = slowedPage(40);
        const worker = new page.Worker('w.js');
        const heard = [];
        worker.addEventListener('message', (e) => heard.push(['listener', e.data]));
        worker.onmessage = (e) => heard.push(['onmessage', e.data]);
        const start = performance.now();
        worker.postMessage(1, []);
        worker.postMessage(2, []);
        await new Promise((resolve) => setTimeout(resolve, 10));
        expect(heard, 'nothing answers at once').toEqual([]);
        await vi.waitFor(() => expect(heard).toHaveLength(4));
        expect(performance.now() - start).toBeGreaterThanOrEqual(38);
        expect(heard).toEqual([
            ['listener', 1],
            ['onmessage', 1],
            ['listener', 2],
            ['onmessage', 2],
        ]);
    });

    it('takes a transferred buffer when it is posted, as the browser does', async () => {
        const page = slowedPage(20);
        const worker = new page.Worker('w.js');
        const buffer = new Uint8Array([1, 2, 3]).buffer;
        worker.postMessage({ buffer }, [buffer]);
        expect(buffer.byteLength, 'gone from the sender at once').toBe(0);
        await vi.waitFor(() => expect(worker.received).toHaveLength(1));
    });

    it('sends nothing to a worker that was terminated meanwhile, and hears nothing of it', async () => {
        const page = slowedPage(20);
        const worker = new page.Worker('w.js');
        const heard = vi.fn();
        worker.addEventListener('message', heard);
        worker.postMessage('late', []);
        worker.terminate();
        await new Promise((resolve) => setTimeout(resolve, 60));
        expect(worker.terminated).toBe(true);
        expect(worker.received).toEqual([]);
        expect(heard).not.toHaveBeenCalled();
    });

    it('leaves alone a class below it that listens to the raw traffic', async () => {
        const page = slowedPage(40);
        const worker = new page.Worker('w.js');
        const heardAlready = vi.fn(() => worker.rawTraffic.slice());
        worker.addEventListener('message', heardAlready);
        worker.postMessage('hello', []);
        await vi.waitFor(() => expect(heardAlready).toHaveBeenCalledOnce());
        expect(heardAlready, 'the class below hears it first').toHaveReturnedWith(['hello']);
    });

    it('answers while the clock of the page stands still', async () => {
        const page = slowedPage(20);
        const worker = new page.Worker('w.js');
        const heard = vi.fn();
        worker.addEventListener('message', heard);
        const realWait = setTimeout;
        vi.useFakeTimers({ toFake: ['setTimeout'] });
        try {
            worker.postMessage('hello', []);
            const until = performance.now() + 10_000;
            while (heard.mock.calls.length === 0 && performance.now() < until) {
                await new Promise((resolve) => realWait(resolve, 5));
            }
        } finally {
            vi.useRealTimers();
        }
        expect(heard).toHaveBeenCalledOnce();
    });

    it('slows what else the shell waits for', async () => {
        const page = slowedPage(30);
        const start = performance.now();
        expect(await page.fetch('font.ttf')).toBe('answer of font.ttf');
        expect(performance.now() - start).toBeGreaterThanOrEqual(28);
    });
});

describe('slowEngineMs', () => {
    it('is off unless PW_SLOW_ENGINE names a number of milliseconds', () => {
        expect(slowEngineMs({})).toBe(0);
        expect(slowEngineMs({ PW_SLOW_ENGINE: '' })).toBe(0);
        expect(slowEngineMs({ PW_SLOW_ENGINE: '200' })).toBe(200);
        expect(() => slowEngineMs({ PW_SLOW_ENGINE: 'yes' })).toThrow(/number of milliseconds/);
    });
});
