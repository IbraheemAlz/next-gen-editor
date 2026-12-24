/**
 * A slow engine on demand, for the browser suite (`ts/e2e`, issue #961).
 *
 * A spec that reads before the answer is there, or that waits for something
 * the page already showed, passes on a quiet machine and fails on a busy one.
 * Waiting for a busy machine to find it is luck, so the dev server can make
 * the page slow on purpose: `PW_SLOW_ENGINE=<ms>` puts {@link slowPage} in
 * front of the editor (`ts/vite.config.ts`, dev server only), and from then on
 * everything the shell waits for - the worker's answers, a picked file's
 * bytes, the clipboard, a font - comes that much later, in the same order.
 * The test runner stays as fast as ever, which is the worst case: the next key
 * is always pressed before the engine has answered the last one.
 *
 * A spec is right when it passes at 0 and at 200.
 */

/**
 * Runs IN THE PAGE before any of its scripts, so it is one self-contained
 * function: `slowPageScript` turns it into source text.
 *
 * @param {number} ms how much later an answer comes; half of it is spent on
 *   the way to the worker, half on the way back
 */
export function slowPage(ms) {
    /* Its own clock: a test may stop the page's (`page.clock.pauseAt`) and
       still wait for the engine. */
    const wait = setTimeout;

    /** Hands every item on `ms` later, first in, first out. */
    const later = (delay, deliver) => {
        const waiting = [];
        return (item) => {
            waiting.push(item);
            wait(() => deliver(waiting.shift()), delay);
        };
    };

    const NativeWorker = window.Worker;
    window.Worker = class Worker extends NativeWorker {
        #answers = new EventTarget();
        #onmessage = null;
        #outbox;
        #terminated = false;

        constructor(url, options) {
            super(url, options);
            /* A message is copied, and what it transfers is taken away, when
               it is posted, not when it arrives: a channel does that now and
               lets the copy wait. */
            const { port1, port2 } = new MessageChannel();
            this.#outbox = port1;
            const send = later(ms / 2, ({ message, transfer }) => {
                if (!this.#terminated) super.postMessage(message, transfer);
            });
            port2.onmessage = (e) => send(e.data);
            super.addEventListener(
                'message',
                later(ms / 2, (e) => {
                    if (this.#terminated) return;
                    this.#answers.dispatchEvent(
                        new MessageEvent('message', { data: e.data, ports: [...e.ports] }),
                    );
                }),
            );
        }

        postMessage(message, options) {
            const transfer = Array.isArray(options) ? options : (options?.transfer ?? []);
            this.#outbox.postMessage({ message, transfer }, transfer);
        }

        /* A class below this one that listens in its own constructor (a spec
           that counts the raw traffic) is not slowed: `#answers` is not there
           yet. */
        addEventListener(type, listener, options) {
            if (type === 'message' && #answers in this) {
                this.#answers.addEventListener(type, listener, options);
            } else super.addEventListener(type, listener, options);
        }

        removeEventListener(type, listener, options) {
            if (type === 'message') this.#answers.removeEventListener(type, listener, options);
            super.removeEventListener(type, listener, options);
        }

        get onmessage() {
            return this.#onmessage;
        }

        set onmessage(listener) {
            if (this.#onmessage) this.#answers.removeEventListener('message', this.#onmessage);
            this.#onmessage = listener;
            if (listener) this.#answers.addEventListener('message', listener);
        }

        terminate() {
            this.#terminated = true;
            super.terminate();
        }
    };

    /** `owner[name]()` answers `ms` later. */
    const slow = (owner, name) => {
        const native = owner?.[name];
        if (typeof native !== 'function') return;
        Object.defineProperty(owner, name, {
            configurable: true,
            writable: true,
            value: async function (...args) {
                await new Promise((resolve) => wait(resolve, ms));
                return native.apply(this, args);
            },
        });
    };
    slow(window.Blob?.prototype, 'arrayBuffer');
    slow(window.Blob?.prototype, 'text');
    slow(window.Clipboard?.prototype, 'read');
    slow(window.Clipboard?.prototype, 'readText');
    slow(window.Clipboard?.prototype, 'write');
    slow(window.Clipboard?.prototype, 'writeText');
    slow(window, 'fetch');
}

/** The milliseconds `PW_SLOW_ENGINE` asks for; 0 when it is not set. */
export function slowEngineMs(env = process.env) {
    const text = env.PW_SLOW_ENGINE;
    if (!text) return 0;
    if (!/^\d+$/.test(text)) {
        throw new Error(`PW_SLOW_ENGINE must be a number of milliseconds, got '${text}'`);
    }
    return Number(text);
}

/** {@link slowPage} as the text of a `<script>`. */
export function slowPageScript(ms) {
    return `(${slowPage})(${Number(ms)});`;
}
