/**
 * surfaceStart — issue #1272: which canvas of an `EditorSurface` the engine
 * gets, and by which door.
 *
 * A canvas can be handed over once, so every start has a fresh one, with a
 * number of its own. `init()` begins a session, and with it an empty document:
 * that is for the first start, and for another try at it. Once an engine was up,
 * or died on its way there, the document is in the event log and only
 * `recover()` brings it back.
 *
 * No JSX here: the unit tests compile none.
 */
import { createSignal, type Accessor } from 'solid-js';
import type { EngineClientLike } from './types';

/** More than the three deaths in a row that switch the renderer: an engine that
 *  dies in every start is not started for ever. */
const DEATHS_IN_A_ROW = 5;

export interface SurfaceStartOptions {
    /** The engine has the canvas; `recovered`: and what the one before it, or
     *  the page before this one, left (`EngineClientLike.lastRecovery`). */
    onStarted?: ((recovered: boolean) => void) | undefined;
    /** There is no engine. `retry` begins again on a fresh canvas. */
    onStartFailed?: ((error: unknown, retry: () => void) => void) | undefined;
}

export interface SurfaceStart {
    /** The number of the canvas that belongs on the page: another number is
     *  another element. */
    generation: Accessor<number>;
    /** Hands `canvas`, the one of `generation()`, to the engine. */
    start(canvas: OffscreenCanvas): Promise<void>;
}

type Startable = Pick<
    EngineClientLike,
    'init' | 'recover' | 'restartInPlace' | 'onCrash' | 'lastRecovery'
>;

export function createSurfaceStart(engine: Startable, options: SurfaceStartOptions): SurfaceStart {
    const [generation, setGeneration] = createSignal(0);
    /* The engine has been up in this page, or has died in it. */
    let session = false;
    let deaths = 0;

    const failed = (error: unknown): void => {
        if (!options.onStartFailed) {
            console.error('[@nge/core] the engine did not start:', error);
            return;
        }
        let asked = false;
        const of = generation();
        options.onStartFailed(error, () => {
            /* Pressed twice, or after the engine came back by itself. */
            if (asked || of !== generation()) return;
            asked = true;
            deaths = 0;
            /* It ends the worker that has no engine, then calls `onCrash`. */
            if (session && engine.restartInPlace) void engine.restartInPlace();
            else setGeneration((n) => n + 1);
        });
    };

    engine.onCrash = (cause) => {
        session = true;
        deaths = cause === 'trap' ? deaths + 1 : 0;
        if (deaths > DEATHS_IN_A_ROW) failed(new Error('the engine stops in every start'));
        else setGeneration((n) => n + 1);
    };

    return {
        generation,
        async start(canvas) {
            const mine = generation();
            const recovers = session;
            try {
                await (recovers ? engine.recover(canvas) : engine.init(canvas));
            } catch (error: unknown) {
                /* A crash ended this start, and the next one is under way. */
                if (mine === generation() && deaths <= DEATHS_IN_A_ROW) failed(error);
                return;
            }
            if (mine !== generation()) return;
            session = true;
            deaths = 0;
            /* A first start can be one, too: a reload that takes the document along. */
            options.onStarted?.(recovers || engine.lastRecovery !== undefined);
        },
    };
}
