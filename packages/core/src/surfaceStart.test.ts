/* Issue #1272 - a host with an `EditorSurface` and not our shell: after a crash
 * the document comes back, and a start that fails is told and can be tried
 * again. A scripted client; nothing here has a DOM (the canvases are names). */
import { createEffect, createRoot, For, type JSX } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { createSurfaceStart, type SurfaceStartOptions } from './surfaceStart';
import type { EngineClientLike } from './types';

type Cause = 'trap' | 'engine-reload';
type Script = Partial<Record<'init' | 'recover' | 'restartInPlace', () => Promise<void>>>;

const never = (): Promise<void> => new Promise(() => undefined);
let calls: string[];
let engine: Pick<
    EngineClientLike,
    'init' | 'recover' | 'restartInPlace' | 'onCrash' | 'lastRecovery'
>;
let dispose: () => void;

/** A client that answers as `script` says; what it does not name works. */
function client(script: Script): void {
    const step = (name: 'init' | 'recover') => (canvas: OffscreenCanvas) => {
        calls.push(`${name} ${canvas as unknown as string}`);
        return (script[name] ?? (() => Promise.resolve()))();
    };
    engine = {
        init: step('init'),
        recover: step('recover'),
        ...(script.restartInPlace ? { restartInPlace: script.restartInPlace } : {}),
    };
}

/** The surface: every canvas it puts on the page goes to the engine at once,
 *  through the same `<For>`. */
function surface(options: SurfaceStartOptions = {}): void {
    dispose = createRoot((done) => {
        const start = createSurfaceStart(engine, options);
        const canvases = For({
            get each() {
                return [start.generation()];
            },
            children: (n: number) => {
                void start.start(`canvas ${n}` as unknown as OffscreenCanvas);
                return n as unknown as JSX.Element;
            },
        }) as unknown as () => unknown;
        createEffect(() => canvases());
        return done;
    });
}

const settled = () => new Promise((resolve) => setTimeout(resolve));
const crash = (cause: Cause = 'trap'): void => engine.onCrash?.(cause);

beforeEach(() => {
    calls = [];
});
afterEach(() => dispose());

describe('a crash (#1272)', () => {
    it('gets a fresh canvas, on which the document is recovered', async () => {
        const started = vi.fn();
        client({});
        surface({ onStarted: started });
        await settled();
        crash();
        await settled();
        crash('engine-reload');
        await settled();
        expect(calls).toEqual(['init canvas 0', 'recover canvas 1', 'recover canvas 2']);
        expect(started.mock.calls).toEqual([[false], [true], [true]]);
    });

    it('in the first start does not begin another session over the one in the log', async () => {
        const failed = vi.fn();
        client({ init: never });
        surface({ onStartFailed: failed });
        crash();
        await settled();
        expect(calls).toEqual(['init canvas 0', 'recover canvas 1']);
        expect(failed).not.toHaveBeenCalled();
    });

    it('ends the start it happens in without a word: the next one is under way', async () => {
        const failed = vi.fn();
        let died = false;
        client({
            recover: () => {
                if (died) return Promise.resolve();
                died = true;
                crash();
                return Promise.reject(new Error('engine worker trapped; recovering'));
            },
        });
        surface({ onStartFailed: failed });
        await settled();
        crash();
        await settled();
        expect(calls).toEqual(['init canvas 0', 'recover canvas 1', 'recover canvas 2']);
        expect(failed).not.toHaveBeenCalled();
    });

    it('in every start is told, not repeated for ever', async () => {
        const failed = vi.fn();
        let dies = true;
        client({
            recover: () => {
                if (!dies) return Promise.resolve();
                queueMicrotask(crash);
                return never();
            },
        });
        surface({ onStartFailed: failed });
        await settled();
        crash();
        await settled();
        await settled();
        expect(calls).toHaveLength(6);
        expect(failed).toHaveBeenCalledTimes(1);

        dies = false;
        (failed.mock.calls[0]![1] as () => void)();
        await settled();
        expect(calls.at(-1)).toBe('recover canvas 6');
        expect(failed).toHaveBeenCalledTimes(1);
    });
});

describe('a start that fails (#1272)', () => {
    it('reaches the host, and another try begins on a fresh canvas', async () => {
        const offline = new Error('the engine worker could not be loaded');
        const [started, failed] = [vi.fn(), vi.fn()];
        let there = false;
        client({ init: () => (there ? Promise.resolve() : Promise.reject(offline)) });
        surface({ onStarted: started, onStartFailed: failed });
        await settled();
        expect(failed).toHaveBeenCalledTimes(1);
        expect(failed.mock.calls[0]![0]).toBe(offline);
        expect(started).not.toHaveBeenCalled();

        there = true;
        const retry = failed.mock.calls[0]![1] as () => void;
        retry();
        retry();
        await settled();
        /* There has been no session yet: nothing to recover. */
        expect(calls).toEqual(['init canvas 0', 'init canvas 1']);
        expect(started.mock.calls).toEqual([[false]]);
    });

    it('after a crash is one more recovery, by the client’s own restart', async () => {
        const failed = vi.fn();
        let there = false;
        client({
            recover: () => (there ? Promise.resolve() : Promise.reject(new Error('offline'))),
            restartInPlace: async () => {
                calls.push('restart');
                crash('engine-reload');
            },
        });
        surface({ onStartFailed: failed });
        await settled();
        crash();
        await settled();
        expect(failed).toHaveBeenCalledTimes(1);
        there = true;
        (failed.mock.calls[0]![1] as () => void)();
        await settled();
        expect(calls).toEqual(['init canvas 0', 'recover canvas 1', 'restart', 'recover canvas 2']);
    });

    it('is in the console where the host has no ear for it, and no unhandled rejection', async () => {
        const console_ = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        client({ init: () => Promise.reject(new Error('offline')) });
        surface();
        await settled();
        expect(console_).toHaveBeenCalledTimes(1);
    });
});

it('a page that takes the document of the last one along says so in its first start', async () => {
    const started = vi.fn();
    client({
        init: async () => {
            engine = Object.assign(engine, { lastRecovery: { restored: true } });
        },
    });
    surface({ onStarted: started });
    await settled();
    expect(started.mock.calls).toEqual([[true]]);
});
