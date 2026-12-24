/**
 * Issue #938 — the theme colours of the open document, as the engine offers
 * them (`GET_THEME_COLORS`). ONE list per engine, asked for once per document
 * however many palettes show it: by the first palette there is, and by every
 * document that comes after it.
 */
import { createSignal, type Accessor } from 'solid-js';
import { useEngine, type EngineHandle } from './EngineProvider';
import type { ThemeSwatch } from './types';

const lists = new WeakMap<EngineHandle, Accessor<ThemeSwatch[]>>();

/** The engine's one list (exported for its unit test). */
export function themeColorsOf(engine: EngineHandle): Accessor<ThemeSwatch[]> {
    const existing = lists.get(engine);
    if (existing) return existing;
    const [colors, setColors] = createSignal<ThemeSwatch[]>([]);
    const ask = () => {
        engine.dispatch({ type: 'GET_THEME_COLORS' }).catch((err: unknown) => {
            console.error('GET_THEME_COLORS failed', err);
        });
    };
    engine.subscribe((evt) => {
        if (evt.type === 'THEME_COLORS') setColors(evt.swatches);
        const another =
            evt.type === 'DOCUMENT_LOADED' ||
            evt.type === 'DOCUMENT_CLOSED' ||
            evt.type === 'RECOVERED';
        if (another) ask();
    });
    ask();
    lists.set(engine, colors);
    return colors;
}

/** Sixty colours, row by row, ten in a row; none until the engine answered. */
export const createThemeColors = (): Accessor<ThemeSwatch[]> => themeColorsOf(useEngine());
