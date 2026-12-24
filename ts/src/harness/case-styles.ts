/* Issue #474 - the bold and italic files a painted `?test=` case asks for,
   loaded from the manifest as the shell's font registry loads them: a page
   image shows what a user sees. */

import { planStyles, styleFaces, type FontStyles } from '@nge/core/style-faces';
import type { Command, Event } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

interface CaseEngine {
    /** `Engine.drain_missing_glyphs`. */
    missing: () => Event | undefined;
    dispatch: (cmd: Command) => Promise<Event>;
    fetchBytes: (url: string) => Promise<Uint8Array>;
}

/** Loads what the case still misses and paints it again, until nothing new
 *  can be had. `base` is where `fonts.json` and the files it names lie. */
export async function loadCaseStyles(engine: CaseEngine, base: string): Promise<void> {
    let missing = engine.missing();
    if (!missing) return;
    const manifest = JSON.parse(
        new TextDecoder().decode(await engine.fetchBytes(`${base}fonts.json`)),
    ) as { fonts: { id: string; styles?: FontStyles }[] };
    const faces = styleFaces(manifest.fonts);
    const asked = new Set<string>();
    while (missing?.type === 'MISSING_GLYPHS') {
        const load = planStyles(missing.styles ?? [], faces).filter((id) => !asked.has(id));
        if (load.length === 0) return;
        for (const { id, url } of faces.filter((f) => load.includes(f.id))) {
            asked.add(id);
            const bytes = await engine.fetchBytes(`${base}${url}`);
            const evt = await engine.dispatch({ type: 'LOAD_FONT', id, bytes });
            if (evt.type === 'ERROR') throw new Error(`${id}: ${evt.message}`);
        }
        await engine.dispatch({
            type: 'REQUEST_PAINT',
            viewport: { x: 0, y: 0, w: 0, h: 0 },
            dirty: undefined,
        });
        missing = engine.missing();
    }
}
