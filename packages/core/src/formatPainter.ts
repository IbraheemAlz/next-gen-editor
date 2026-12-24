/**
 * Issue #847 — the Format Painter's state: off, armed for ONE paint, or
 * locked on until Escape or another press of its button (Word's double
 * click). ONE instance per engine, so the toolbar button, the key handler
 * (Escape) and the pointer pipeline of any host see the same state.
 *
 * The copied formatting itself lives in the engine (`COPY_FORMATTING` /
 * `PASTE_FORMATTING`, both on the live selection): arming posts the copy,
 * and the pointer pipeline calls {@link FormatPainter.paint} when a text
 * press ends, right behind the selection commands of that press, so the
 * engine paints exactly what was just selected.
 */
import { createSignal, type Accessor } from 'solid-js';
import type { EngineHandle } from './EngineProvider';
import type { Command } from './types';

export type PainterMode = 'off' | 'once' | 'locked';

export interface FormatPainter {
    mode: Accessor<PainterMode>;
    /** The button: copy and arm for one paint; pressed while on, off. */
    press: () => void;
    /** The button's double click: on until {@link cancel}. */
    lock: () => void;
    /** Put the brush down. `false`: it was not up (the key means something
     *  else). */
    cancel: () => boolean;
    /** The pointer finished selecting text: paint it. */
    paint: () => void;
}

/** The state machine over `post` (exported for its unit test). */
export function createFormatPainter(post: (cmd: Command) => void): FormatPainter {
    const [mode, setMode] = createSignal<PainterMode>('off');
    const cancel = (): boolean => {
        if (mode() === 'off') return false;
        setMode('off');
        return true;
    };
    return {
        mode,
        press: () => {
            if (cancel()) return;
            post({ type: 'COPY_FORMATTING' });
            setMode('once');
        },
        /* The first click of the double click armed it: what it copied is
           what locks. (It put a locked brush down: then copy afresh.) */
        lock: () => {
            if (mode() === 'off') post({ type: 'COPY_FORMATTING' });
            setMode('locked');
        },
        cancel,
        paint: () => {
            if (mode() === 'off') return;
            post({ type: 'PASTE_FORMATTING' });
            if (mode() === 'once') setMode('off');
        },
    };
}

const painters = new WeakMap<EngineHandle, FormatPainter>();

/** The engine's one painter. */
export function formatPainterFor(engine: EngineHandle): FormatPainter {
    const existing = painters.get(engine);
    if (existing) return existing;
    const painter = createFormatPainter((cmd) => {
        engine.dispatch(cmd).catch((err: unknown) => {
            console.error(`${cmd.type} failed`, err);
        });
    });
    /* A new document: the engine dropped what was copied. */
    engine.subscribe((evt) => {
        const another =
            evt.type === 'DOCUMENT_LOADED' ||
            evt.type === 'DOCUMENT_CLOSED' ||
            evt.type === 'RECOVERED';
        if (another) painter.cancel();
    });
    painters.set(engine, painter);
    return painter;
}
