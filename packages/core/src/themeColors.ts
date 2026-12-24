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
    /* Who shows them may be there before the engine is: the tools of a shape
       stand in their closed tab from the start (issue #947). An ask it could
       not answer is made again as soon as it says anything, or the first
       document had no theme colours in any palette. */
    let refused = false;
    const ask = () => {
        refused = false;
        engine.dispatch({ type: 'GET_THEME_COLORS' }).catch(() => {
            refused = true;
        });
    };
    engine.subscribe((evt) => {
        if (evt.type === 'THEME_COLORS') setColors(evt.swatches);
        const another =
            evt.type === 'DOCUMENT_LOADED' ||
            evt.type === 'DOCUMENT_CLOSED' ||
            evt.type === 'RECOVERED';
        if (another || refused) ask();
    });
    ask();
    lists.set(engine, colors);
    return colors;
}

/** Sixty colours, row by row, ten in a row; none until the engine answered. */
export const createThemeColors = (): Accessor<ThemeSwatch[]> => themeColorsOf(useEngine());
