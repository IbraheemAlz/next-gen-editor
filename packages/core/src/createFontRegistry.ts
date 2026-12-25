/**
 * createFontRegistry — headless, data-driven font manager (Solid primitive).
 *
 * Single source of truth is a JSON manifest (`public/fonts.json`) mapping a
 * font id to its display label and `.ttf` URL. Nothing about the font set is
 * hard-coded in TS — adding a face is "drop the `.ttf` + append a manifest
 * row", no rebuild of this module.
 *
 * Lifecycle:
 *   - `loadDefaults()` (boot) pushes only the manifest's minimal `defaults`
 *     set into the engine so the editor is interactive immediately (and its
 *     `substitutes`, below); every other font is loaded just-in-time. A face
 *     that does not come does not hold the start (issue #1135,
 *     `bootFaces.ts`): it is asked for again later, and painted with then.
 *   - `ensureFont(id)` (JIT) fetches the `.ttf` bytes over the network and
 *     pushes them to the engine via the `LOAD_FONT` bridge command, exactly
 *     once per session. Concurrent calls for the same id share one in-flight
 *     Promise; a font already resident short-circuits.
 *   - `loadDefaults()` also (issue #329) pushes the manifest's
 *     `substitutes` — the faces the engine's font-substitution table maps
 *     document families to (Carlito for Calibri, Noto Naskh Arabic for
 *     Simplified Arabic, …) — so an opened document lays out in
 *     metric-compatible faces from its first paint. A substitute that fails
 *     to load only loses its substitution (warned, never thrown).
 *   - `applyScriptDefaults()` (boot, issue #472) sends the manifest's
 *     `defaults_by_script` to the engine as `SET_FONT_PRIORITY`: per script,
 *     the loaded face(s) that shape text naming no font family, in
 *     preference order. Without it the engine falls back by sorted face id,
 *     and the dual-script Amiri (`amiri` < `liberation`) wins Latin text.
 *     Call it after `loadDefaults()` and again after every recovery
 *     (`Command::Recover` wipes the engine's font setup). A face that comes
 *     later takes its place in the list by itself.
 *   - on demand (issues #861 / #763): the engine names the characters of the
 *     document no loaded face draws (`MISSING_GLYPHS`, painted as boxes
 *     meanwhile). The registry fetches the manifest's `on_demand` faces that
 *     have them (`onDemandFonts.ts`) and repaints with each; never at boot.
 *     `settled()` waits for those loads (a PDF export must not run ahead of
 *     them). Characters no face has collect in `unavailable()`.
 *   - styles (issue #474): the same report names the bold and italic text whose
 *     family has no such file loaded. The registry fetches the ones the
 *     family's row declares (`styles`, `styleFaces.ts`), all of a report
 *     together, and repaints once; never at boot either.
 *   - named fonts (issue #1196): so does a font of `fonts` that a document, a
 *     paste or a watermark names and nobody has loaded (`namedFaces.ts`).
 *   - the document's own fonts (issue #1306) are in the engine with it: the
 *     registry only lists them (`documentFonts()`, from `DOCUMENT_FONTS`).
 *   - the user's own (issue #1307, `ownFonts.ts`) come out of the browser's
 *     store: at the start, the largest when a text names them or has letters no
 *     other font draws (#907). Both stand under the editor's fonts in a list
 *     (`groups()`), and a command calls them by name (`nameOf()`).
 *   - those of the computer (issue #907, `localFonts.ts`) are listed once the
 *     user has allowed it, and read when a text names one, has letters no other
 *     font here has, or somebody picks one.
 *   - `loadMathFont()` (JIT, issue #858) loads the manifest's `math` face, the
 *     one formulas are set in, and repaints. The registry calls it itself when
 *     the engine has a formula and no such face (`MATH_FONT_WANTED`), and
 *     `settled()` waits for it too. It is no text face, so it is not in
 *     `fonts` and no picker offers it.
 *   - `reset()` clears the resident set — call it on crash recovery, since
 *     `Command::Recover` wipes the engine's font map and the boot `loadDefaults`
 *     must re-push.
 *
 * Reactivity: the resident-state map is a `createStore` so `stateOf(id)` /
 * `isLoaded(id)` are fine-grained reactive (a dropdown row re-renders only
 * when *its* font flips state). The manifest is fetched once and memoized.
 *
 * URLs in the manifest are resolved against `document.baseURI`, so a deploy
 * under a subpath (`/editor/`) works without absolute-path breakage — the
 * same discipline the worker's `?url` font imports follow.
 *
 * Engine apply-layer (issue #23, closed): the engine's `FontFamily` is now
 * string-backed (`Custom { id, display }`), so applying ANY loaded id resolves
 * the loaded face and paints it on every backend (Canvas2D, Vello, PDF) — no
 * hard-coded allowlist. `LOAD_FONT` (string-keyed) + this registry + a widened
 * `FontFamily` are now a complete data-driven pipeline end to end: drop a
 * `.ttf`, append a manifest row, and the new face renders when picked.
 */
import {
    createMemo,
    createRoot,
    createSignal,
    getOwner,
    onCleanup,
    type Accessor,
} from 'solid-js';
import { createStore } from 'solid-js/store';
import { enoughFaces, keepAsking } from './bootFaces';
import { fetchFace } from './fetchFace';
import { familyId, fontGroups, type FontGroup } from './fontChoices';
import { createLocalFonts, type LocalFonts } from './localFonts';
import {
    planOnDemand,
    type MissingGlyphs,
    type OnDemandFont,
    type OnDemandPlan,
} from './onDemandFonts';
import { namedFaces } from './namedFaces';
import { createOwnFonts, type OwnFonts } from './ownFonts';
import { planStyles, styleFaces, type FontStyles, type StyleFace } from './styleFaces';
import type { Command, Event, FontPriority, RefusedFont } from './types';

/** One declared font in the manifest. */
export interface FontDescriptor {
    /** Stable id; the value passed to `cmd.setFontFamily` + `LOAD_FONT`. */
    id: string;
    /** Human-readable name shown in the toolbar dropdown. */
    label: string;
    /** `.ttf` URL, resolved relative to `document.baseURI`. */
    url: string;
    /** Optional script-coverage hint (purely informational for the UI). */
    scripts?: string[];
    /** Issue #474 — the family's bold and italic files, fetched for a document
     *  that has such text. What is not declared is thickened or slanted. */
    styles?: FontStyles;
    /** Issue #474 — the font of Word this face has the widths of: the lists
     *  offer that name too, and text given it says so in the document. */
    stands_for?: string;
    /** Issue #1479 — the weights a variable font has names for: a document
     *  names each with the family ("Cairo SemiBold"), and it is this file. */
    weights?: string[];
}

/** A font a document names and a face of the same widths draws: offered by its
 *  own name. That of new documents (issue #932) is never called replaced. */
export interface DocumentFont {
    /** The engine's id of the font (`arial`). */
    id: string;
    label: string;
    /** The id of the face in {@link FontManifest.fonts}. */
    drawn_with: string;
}

/** The parsed `fonts.json`. */
export interface FontManifest {
    /** Font ids loaded at boot (kept minimal — one Latin, one Arabic, and the
     *  Arabic of a new document). */
    defaults: string[];
    /** Issue #329 — substitute faces loaded at boot next to `defaults`
     *  (optional: a manifest without the key loads none). */
    substitutes?: string[];
    /** Issue #472 — the default face(s) per script for text that names no
     *  font family, in preference order: keys are lower-case script names
     *  (`latin`, `arabic`, `common`; see {@link SCRIPT_KEYS}), values an ordered id
     *  list (a bare id string is accepted). Optional: a manifest without
     *  the key leaves the engine's id-sorted fallback in force. */
    defaults_by_script?: Record<string, string | string[]>;
    /** Issue #858 — the face formulas are set in (it has an OpenType `MATH`
     *  table), loaded when a document holds one. Optional: without it they
     *  are set in the text faces. */
    math?: FontDescriptor;
    /** Issue #932 — the font a new document names (the engine's
     *  `NEW_DOCUMENT_FONT`). Optional: without it that font is shown like any
     *  other the editor does not ship. */
    document_font?: DocumentFont;
    /** Every declared font. */
    fonts: FontDescriptor[];
    /** Issue #763 — faces fetched only for a document that needs them; not
     *  offered in the font picker. */
    on_demand?: OnDemandFont[];
}

/** Issue #472 — the `defaults_by_script` keys the engine's font stack
 *  distinguishes, mapped to the bridge `Script` it takes. */
export const SCRIPT_KEYS = {
    latin: 'Latin',
    arabic: 'Arabic',
    common: 'Common',
} as const satisfies Record<string, FontPriority['script']>;

/** Per-id residency state in the engine. */
export type FontLoadState = 'idle' | 'loading' | 'loaded' | 'error';

/** The minimal engine surface the registry needs: dispatch a `LOAD_FONT`. */
export interface FontEngine {
    dispatch(cmd: Command, transfer?: Transferable[]): Promise<Event>;
    /** Engine events; without it no face is loaded on demand. */
    subscribe?(fn: (e: Event) => void): () => void;
}

export interface FontRegistryConfig {
    /** Manifest URL. Default: `fonts.json` resolved against `document.baseURI`. */
    manifestUrl?: string;
}

export interface FontRegistry {
    /** Reactive list of the fonts to offer, by name (empty until the manifest
     *  resolves): every declared one, and the fonts of Word they stand for. */
    fonts: Accessor<FontDescriptor[]>;
    /** Issue #932 — reactive `document_font` of the manifest. */
    documentFont: Accessor<DocumentFont | undefined>;
    /** Issues #1306 / #1307 — reactive: the lists that stand under
     *  {@link FontRegistry.fonts}. */
    groups: Accessor<FontGroup[]>;
    /** Whether a list has a row `id`. */
    offers: (id: string) => boolean;
    /** What a command calls the font of the row `id`. */
    nameOf: (id: string) => string;
    /** Issue #1306 — reactive: the fonts inside the open document. */
    documentFonts: Accessor<DocumentFonts>;
    /** Issue #1307 — the font files the user has added. */
    own: Pick<OwnFonts, 'faces' | 'add' | 'remove'>;
    /** Issue #907 — the fonts of this computer: whether a click can bring them,
     *  and that click. */
    computer: Pick<LocalFonts, 'askable' | 'use'>;
    /** Issue #907 — reactive: the fonts the document was opened with that are
     *  not here and are drawn with others of other widths. */
    replaced: Accessor<string[]>;
    /** Reactive boot-default ids. */
    defaults: Accessor<string[]>;
    /** Issue #329 — reactive substitute-face ids (`substitutes`). */
    substitutes: Accessor<string[]>;
    /** True once `fonts.json` has been fetched + parsed. */
    manifestReady: Accessor<boolean>;
    /** Reactive residency state of one font. */
    stateOf: (id: string) => FontLoadState;
    /** True when the font's bytes are resident in the engine this session. */
    isLoaded: (id: string) => boolean;
    /** Fetch + parse the manifest (memoized; safe to call repeatedly). */
    loadManifest: () => Promise<FontManifest>;
    /** JIT load: fetch + push `id` to the engine if not already resident. */
    ensureFont: (id: string) => Promise<void>;
    /** Issue #472 — reactive `defaults_by_script`, normalised to ordered id
     *  lists under lower-case script keys (empty until the manifest
     *  resolves, or when it declares none). */
    scriptDefaults: Accessor<Record<string, string[]>>;
    /** Boot, and again after a crash: load the manifest's `defaults` and
     *  (issue #329) `substitutes` into the engine. Issue #1135 — resolves
     *  when they are there, or after a while with the ones that are: a face
     *  that did not come only loses its text to another one, and is asked
     *  for again. Rejects when the manifest itself cannot be had. */
    loadDefaults: () => Promise<void>;
    /** Issue #1135 — reactive: the loaded face to lay pages out with, the
     *  Latin default when it is there; none without any boot face. */
    seedFace: () => string | undefined;
    /** Issue #1155 — text has just been given the font `id`: load its face,
     *  if it is not there, and paint with it. One that does not come is asked
     *  for again like those of the start. Never rejects. */
    bringFont: (id: string) => Promise<void>;
    /** Issue #1135 — reactive: the names of the `defaults` the editor has
     *  started without and is still asking for, and of the fonts chosen since
     *  that did not come. */
    awaited: () => string[];
    /** Issue #472 — declare the manifest's `defaults_by_script` to the
     *  engine (`SET_FONT_PRIORITY`; replaces the whole table, so it is safe
     *  to repeat). Resolves with the EFFECTIVE lists the engine reports
     *  (loaded ids only) - empty when the manifest declares nothing, in
     *  which case nothing is sent. Never rejects: a refused or failed call
     *  is warned about and the engine keeps its id-sorted fallback. */
    applyScriptDefaults: () => Promise<FontPriority[]>;
    /** Issue #763 — resolves when no face the document asked for is on its
     *  way: `true` when one that was brought a new face (and repainted). */
    settled: () => Promise<boolean>;
    /** Such a face is on its way: whether there is anything
     *  {@link FontRegistry.settled} would wait for. */
    loading: () => boolean;
    /** Issue #861 — the open document's characters no font here has. */
    unavailable: Accessor<string>;
    /** Issue #858 — load the manifest's `math` face, once, and repaint: a
     *  face that fails is warned about and not asked for again before
     *  `reset()` (formulas stay in the text faces). Never rejects. */
    loadMathFont: () => Promise<void>;
    /** Forget every resident font — call on crash recovery (engine wiped them). */
    reset: () => void;
}

/** Issue #1306 — the fonts a document brings along: the families that are
 *  used, and what is not. */
export interface DocumentFonts {
    families: string[];
    refused: RefusedFont[];
}

const NO_DOCUMENT_FONTS: DocumentFonts = { families: [], refused: [] };

/** Issue #472 — `defaults_by_script` as ordered id lists under lower-case
 *  script keys; a bare id string becomes a one-element list, empty and
 *  non-string entries are dropped. */
export function normalizeScriptDefaults(
    raw: FontManifest['defaults_by_script'],
): Record<string, string[]> {
    const out: Record<string, string[]> = {};
    for (const [key, value] of Object.entries(raw ?? {})) {
        const ids = (Array.isArray(value) ? value : [value]).filter(
            (id): id is string => typeof id === 'string' && id !== '',
        );
        if (ids.length > 0) out[key.toLowerCase()] = ids;
    }
    return out;
}

/** Issue #1135 — a list of a few kilobytes; a server that has not sent it by
 *  then does not answer. */
const MANIFEST_LIMIT_MS = 15_000;

/** Resolve a manifest-relative URL against the document base. */
function resolveUrl(url: string): string {
    const base =
        typeof document !== 'undefined' && document.baseURI ? document.baseURI : '/';
    return new URL(url, base).href;
}

export function createFontRegistry(
    engine: FontEngine,
    config: FontRegistryConfig = {},
): FontRegistry {
    const manifestUrl = config.manifestUrl ?? resolveUrl('fonts.json');

    const [fonts, setFonts] = createSignal<FontDescriptor[]>([]);
    const [documentFont, setDocumentFont] = createSignal<DocumentFont | undefined>(undefined);
    const [wordFonts, setWordFonts] = createSignal<DocumentFont[]>([]);
    const [defaults, setDefaults] = createSignal<string[]>([]);
    const [substitutes, setSubstitutes] = createSignal<string[]>([]);
    const [scriptDefaults, setScriptDefaults] = createSignal<Record<string, string[]>>({});
    const [manifestReady, setManifestReady] = createSignal(false);

    /* Per-id residency, fine-grained reactive so a dropdown row re-renders
     * only when its own font flips state. */
    const [states, setStates] = createStore<Record<string, FontLoadState>>({});

    /* Dedup: one in-flight Promise per id (plain Map — not reactive).
     * `epoch` moves on `reset()`: what was begun for a crashed engine neither
     * loads into the next one a second time nor repaints it. */
    const inflight = new Map<string, Promise<void>>();
    let epoch = 0;

    /* Memoized manifest fetch — kicked off eagerly so the dropdown can
     * populate before the user opens it. */
    let manifestPromise: Promise<FontManifest> | null = null;
    let onDemand: OnDemandFont[] = [];
    let styled: StyleFace[] = [];
    let mathFace: string | undefined;
    const loadManifest = (): Promise<FontManifest> => {
        if (!manifestPromise) {
            const asked = fetch(manifestUrl, { signal: AbortSignal.timeout(MANIFEST_LIMIT_MS) })
                .then((r) => {
                    if (!r.ok) {
                        throw new Error(
                            `[@nge/core] font manifest ${manifestUrl}: HTTP ${r.status}`,
                        );
                    }
                    return r.json() as Promise<FontManifest>;
                })
                .then((m) => {
                    const faces = m.fonts ?? [];
                    const standsFor = faces.flatMap(({ id, stands_for: label }) =>
                        label ? [{ id: familyId(label), label, drawn_with: id }] : [],
                    );
                    const face = (font: DocumentFont) =>
                        faces.find((f) => f.id === font.drawn_with);
                    const named = [m.document_font ?? [], standsFor].flat().filter(face);
                    setWordFonts(named);
                    setDocumentFont(named.find((font) => font === m.document_font));
                    setFonts(
                        [...named.map((font) => ({ ...face(font)!, ...font })), ...faces].sort(
                            (a, b) => a.label.localeCompare(b.label, 'en'),
                        ),
                    );
                    setDefaults(m.defaults ?? []);
                    setSubstitutes(m.substitutes ?? []);
                    setScriptDefaults(normalizeScriptDefaults(m.defaults_by_script));
                    onDemand = m.on_demand ?? [];
                    styled = styleFaces(m.fonts ?? []);
                    mathFace = m.math?.id;
                    setManifestReady(true);
                    return m;
                });
            manifestPromise = asked;
            /* Issue #1135 — a failure is not kept: the next call asks anew. */
            asked.catch(() => {
                if (manifestPromise === asked) manifestPromise = null;
            });
        }
        return manifestPromise;
    };
    /* Eager kick-off; ignore rejection here — callers that await surface it. */
    void loadManifest().catch(() => undefined);

    /* The face that draws the font `id`: another one for a font of Word. */
    const wordFont = (id: string) => wordFonts().find((font) => font.id === id);
    const faceOf = (id: string): string => wordFont(id)?.drawn_with ?? id;

    const [documentFonts, setDocumentFonts] = createSignal(NO_DOCUMENT_FONTS);
    const listed = (id: string) =>
        groups()
            .flatMap((group) => group.fonts)
            .find((font) => font.id === id);
    /* The faces behind a row that is no face of the manifest: the user's own
     * files, none for a font the document has with it, those of the computer. */
    const facesOf = (id: string): readonly string[] | undefined => {
        const mine = own.of(id);
        if (mine.length > 0) return mine;
        if (!listed(id)) return undefined;
        return documentFonts().families.some((f) => familyId(f) === id) ? [] : local.of(id);
    };
    const ensureFont = (id: string): Promise<void> => {
        const faces = facesOf(id);
        return faces ? Promise.all(faces.map(ensureFace)).then(() => undefined) : ensureFace(id);
    };
    const ensureFace = (id: string): Promise<void> => {
        if (states[id] === 'loaded') return Promise.resolve();
        const existing = inflight.get(id);
        if (existing) return existing;

        const mine = epoch;
        const p = (async () => {
            const manifest = await loadManifest();
            const face = faceOf(id);
            if (face !== id) {
                inflight.delete(id);
                return ensureFace(face);
            }
            const desc = [
                ...manifest.fonts,
                ...(manifest.on_demand ?? []),
                ...styled,
                ...(manifest.math ? [manifest.math] : []),
            ].find((f) => f.id === id);
            const theirs = id.startsWith('own:') ? own : id.startsWith('local:') ? local : undefined;
            const file = desc ? () => fetchFace(id, resolveUrl(desc.url)) : theirs?.file;
            if (!file) throw new Error(`[@nge/core] font '${id}' not in manifest`);
            setStates(id, 'loading');
            try {
                const bytes = await file(id);
                /* The engine crashed meanwhile. The next one may be asking for
                 * this face already: it gets it once. */
                if (mine !== epoch) return await ensureFace(id);
                /* Zero-copy: the ArrayBuffer is transferred to the worker.
                 * `bytes` is detached afterward — we never reuse it. */
                const evt = await engine.dispatch(
                    { type: 'LOAD_FONT', id, bytes },
                    [bytes.buffer as ArrayBuffer],
                );
                if (evt.type === 'ERROR') {
                    throw new Error(`[@nge/core] engine LOAD_FONT '${id}': ${evt.message}`);
                }
                setStates(id, 'loaded');
            } catch (e) {
                if (mine === epoch) setStates(id, 'error');
                throw e;
            } finally {
                if (mine === epoch) inflight.delete(id);
                publishUnavailable();
            }
        })();
        inflight.set(id, p);
        return p;
    };

    /* Issue #1135 — the start has gone on with what was there. */
    const [begun, setBegun] = createSignal(false);
    const [chosen, setChosen] = createSignal<string[]>([]);
    const absent = (...lists: string[][]): string[] =>
        [...new Set(lists.flat())].filter((id) => states[id] !== 'loaded');
    let stopAsking = (): void => undefined;
    if (getOwner()) onCleanup(() => stopAsking());
    /* An export waits for the ones that are on their way, not for a server
     * that is asked again. */
    const comeLate = async (id: string): Promise<boolean> => {
        await bring(id);
        return states[id] === 'loaded';
    };
    const askAgain = (): void => {
        stopAsking();
        stopAsking = keepAsking(
            () => absent(defaults(), substitutes(), chosen()),
            (again) => Promise.allSettled(again.map(comeLate)),
        );
    };
    const loadDefaults = async (): Promise<void> => {
        const mine = epoch;
        const manifest = await loadManifest();
        const ids = [...manifest.defaults, ...(manifest.substitutes ?? [])];
        const loads = ids.map((id) => ensureFace(id));
        const added = own.atStart().then((faces) => Promise.allSettled(faces.map(ensureFace)));
        ids.forEach((id, i) =>
            loads[i]!.catch((e: unknown) =>
                console.warn(`[@nge/core] font '${id}' not loaded:`, e),
            ),
        );
        await Promise.all([enoughFaces(loads), added]);
        if (mine !== epoch) return;
        setBegun(true);
        if (absent(ids).length === 0) return;
        for (const id of absent(ids)) if (inflight.has(id)) void track(comeLate(id));
        askAgain();
    };
    const bringFont = async (id: string): Promise<void> => {
        const files = facesOf(id)?.filter((file) => states[file] !== 'loaded');
        if (files) {
            await track(bring(...files).then((missed) => missed.length < files.length));
            return;
        }
        const [mine, face] = [epoch, faceOf(id)];
        if (states[face] === 'loaded' || (await track(comeLate(face))) || mine !== epoch) return;
        if (absent([face]).length === 0) return;
        setChosen((ids) => absent(ids, [face]));
        askAgain();
    };
    const awaited = (): string[] =>
        begun()
            ? absent(defaults(), chosen()).map(
                  (id) => fonts().find((f) => f.id === id)?.label ?? id,
              )
            : [];
    const seedFace = (): string | undefined =>
        [...(scriptDefaults().latin ?? []), ...defaults(), ...substitutes()].find(
            (id) => states[id] === 'loaded',
        );

    const applyScriptDefaults = async (): Promise<FontPriority[]> => {
        const manifest = await loadManifest();
        const declared = normalizeScriptDefaults(manifest.defaults_by_script);
        const priorities: FontPriority[] = [];
        for (const [key, ids] of Object.entries(declared)) {
            const script = (SCRIPT_KEYS as Record<string, FontPriority['script']>)[key];
            if (script === undefined) {
                console.warn(`[@nge/core] defaults_by_script: unknown script '${key}'`);
                continue;
            }
            priorities.push({ script, ids });
        }
        if (priorities.length === 0) return [];
        try {
            const evt = await engine.dispatch({ type: 'SET_FONT_PRIORITY', priorities });
            if (evt.type === 'FONT_PRIORITY_APPLIED') return evt.priorities;
            console.warn(
                '[@nge/core] SET_FONT_PRIORITY:',
                evt.type === 'ERROR' ? evt.message : evt.type,
            );
        } catch (e) {
            console.warn('[@nge/core] SET_FONT_PRIORITY failed:', e);
        }
        return [];
    };

    /* The open document's characters no font here has (issue #861), told only
     * while no face is on its way: a document restored after a crash is read
     * before the boot faces are back. */
    const [unavailable, setUnavailable] = createSignal('');
    /* What the engine named, and the faces that were asked for it to no avail
     * (unset until the report is looked at). */
    interface Report {
        missing: MissingGlyphs;
        closed?: ReadonlySet<string>;
    }
    let reports: Report[] = [];
    let latest: Report | undefined;
    const planFor = (missing: MissingGlyphs, closed: ReadonlySet<string>): OnDemandPlan => {
        const standIns = onDemand
            .filter((f) => f.color || f.id === mathFace)
            .map((f) => f.id)
            .filter((id) => states[id] === 'loaded');
        return planOnDemand(missing, onDemand, closed, new Set(standIns));
    };
    /* Worked out here, with the faces as they are now: the report that comes
     * with a face is made before the shell knows that the face has arrived. */
    const publishUnavailable = (): void => {
        if (inflight.size > 0) return;
        const noFont = reports.map(({ missing, closed }) =>
            closed ? planFor(missing, closed).unavailable : '',
        );
        setUnavailable([...new Set(noFont.join(''))].join(''));
        if (reports.every(({ closed }) => closed)) {
            setLacking([...new Set(reports.flatMap(({ missing }) => missing.replaced ?? []))]);
        }
    };
    /* Issue #907 — and its fonts that others stand in for: those it was opened
     * with, not what somebody types in. */
    const [lacking, setLacking] = createSignal<readonly string[]>([]);
    const [openedWith, setOpenedWith] = createSignal<readonly string[]>([]);
    const replaced = (): string[] =>
        lacking().filter((family) => {
            const here = [own.of(family), local.of(family), namedFaces([family], fonts())];
            return openedWith().includes(family) && here.every((ids) => ids.length === 0);
        });

    /* On demand (issue #763). `asked` outlives a failed load on purpose: one
     * request per face and engine. */
    const asked = new Set<string>();
    /* What `settled()` waits for: `true` once one of them brought a face. */
    let loads: Promise<boolean> | undefined;
    const track = (load: Promise<boolean>): Promise<boolean> => {
        const mine: Promise<boolean> = Promise.all([
            loads ?? false,
            load.catch((e: unknown) => {
                console.warn('[@nge/core] on-demand fonts:', e);
                return false;
            }),
        ]).then(([a, b]) => {
            if (loads === mine) loads = undefined;
            return a || b;
        });
        loads = mine;
        return mine;
    };
    /* Load faces that belong together and paint with them, once. The ones that
     * did not come are the answer. */
    const bring = async (...ids: string[]): Promise<string[]> => {
        const mine = epoch;
        const missed = await Promise.all(
            ids.map(async (id) => {
                try {
                    await ensureFace(id);
                    return [];
                } catch (e) {
                    console.warn(`[@nge/core] on-demand font '${id}' not loaded:`, e);
                    return [id];
                }
            }),
        );
        const failed = missed.flat();
        if (mine === epoch && failed.length < ids.length) await paint();
        return failed;
    };
    const paint = (): Promise<Event> =>
        engine.dispatch({
            type: 'REQUEST_PAINT',
            viewport: { x: 0, y: 0, w: 0, h: 0 },
            dirty: undefined,
        });
    const loadMathFont = async (): Promise<void> => {
        const load = async (): Promise<boolean> => {
            const { math } = await loadManifest();
            if (!math || asked.has(math.id)) return false;
            asked.add(math.id);
            return (await bring(math.id)).length === 0;
        };
        await track(load());
    };
    /* The faces for text that load without being asked for: at boot, and
     * again after a crash. */
    const arriving = (manifest: FontManifest): Promise<void>[] =>
        manifest.fonts.flatMap(({ id }) => inflight.get(id) ?? []);
    const answerMissing = async (report: Report): Promise<boolean> => {
        const mine = epoch;
        const manifest = await loadManifest();
        /* A document restored after a crash is read as soon as the first boot
         * face is back: what THAT face lacks the next one mostly has. Each
         * arrival brings a new report and voids the ones before it, so only
         * the last is worth a download. */
        for (let on = arriving(manifest); on.length > 0; on = arriving(manifest)) {
            await Promise.allSettled(on);
        }
        if (mine !== epoch || !reports.includes(report)) return false;
        let brought = false;
        /* A face that cannot be fetched passes its characters on to the next;
         * one that is loaded has the engine name what it did not draw. */
        for (let closed = new Set(asked); mine === epoch; ) {
            report.closed = closed;
            const fresh = (id: string): boolean => !asked.has(id);
            const plan = planFor(report.missing, closed);
            const load = plan.load.filter(fresh);
            /* The first list with a face that is still to be had. */
            const wanted = (...lists: (readonly string[])[]): string[] =>
                lists
                    .map((ids) => ids.filter((id) => fresh(id) && states[id] !== 'loaded'))
                    .find((ids) => ids.length > 0) ?? [];
            /* What no font here has may be in one of the user's. */
            const { unavailable: none } = plan;
            const waiting =
                none === '' ? [] : wanted(own.faces().map((f) => f.id), local.forText(none));
            if (waiting.length === 0) publishUnavailable();
            const failed = (id: string): boolean => states[id] === 'error';
            const styles = planStyles(report.missing.styles ?? [], styled, failed);
            /* Issue #1307 — the user's own file of a family before the one of
             * the list, which is for the letters it lacks, and that before the
             * computer's. */
            const named = (report.missing.families ?? []).flatMap((family) =>
                wanted(own.of(family), namedFaces([family], manifest.fonts), local.of(family)),
            );
            const text = wanted([...new Set([...waiting, ...named, ...styles])]);
            for (const id of [...load, ...text]) asked.add(id);
            /* The symbols are painted at once: they are not to wait for the
             * emoji, larger files, nor one of those for the others. The faces
             * text is set in are of one size, and each of them moves the lines:
             * one paint. */
            const missed = (
                await Promise.all([...load.map((id) => bring(id)), bring(...text)])
            ).flat();
            brought ||= missed.length < load.length + text.length;
            if (missed.length === 0) break;
            const arrived = load.filter((id) => !missed.includes(id));
            closed = new Set([...asked].filter((id) => !arrived.includes(id)));
        }
        return brought && mine === epoch;
    };
    engine.subscribe?.((evt) => {
        /* Comes between a report and the reply it belongs to. */
        if (evt.type === 'MATH_FONT_WANTED') {
            void loadMathFont();
            return;
        }
        if (evt.type === 'DOCUMENT_FONTS') {
            setDocumentFonts({ families: evt.families, refused: evt.refused });
            return;
        }
        if (evt.type === 'DOCUMENT_LOADED') setOpenedWith(latest?.missing.replaced ?? []);
        if (evt.type !== 'MISSING_GLYPHS') {
            /* All a new document, or the same one with a new face, is missing
             * was reported right before this reply; older reports are void. */
            const opened = evt.type === 'DOCUMENT_LOADED' || evt.type === 'DOCUMENT_CLOSED';
            if (opened || evt.type === 'FONT_LOADED') {
                reports = latest ? [latest] : [];
                /* Told anew: a notice dismissed for the document before this
                 * one is not dismissed for this one. */
                if (opened) {
                    setUnavailable('');
                    setLacking([]);
                }
                publishUnavailable();
            }
            latest = undefined;
            return;
        }
        const report: Report = { missing: evt };
        latest = report;
        reports.push(report);
        void track(answerMissing(report));
    });
    const settled = async (): Promise<boolean> => {
        let any = false;
        while (loads) any = (await loads) || any;
        return any;
    };

    const answerAgain = (): void => {
        for (const report of reports) void track(answerMissing(report));
    };
    const local = createLocalFonts(answerAgain);
    const own = createOwnFonts(
        (cmd, transfer) => engine.dispatch(cmd, transfer),
        async (here, gone) => {
            for (const id of here) setStates(id, 'loaded');
            for (const id of gone) setStates(id, 'idle');
            /* Another tab added it: a text here may name it. */
            if (here.length + gone.length === 0) answerAgain();
            else await paint();
        },
    );
    /* A computer has hundreds, and every row of a list asks. */
    const groups = createRoot(() =>
        createMemo(() =>
            fontGroups(fonts(), [
                { label: 'In this document', families: documentFonts().families },
                { label: 'Your fonts', families: own.faces().map((f) => f.family) },
                { label: 'On this computer', families: local.families() },
            ]),
        ),
    );
    const stateOf = (id: string): FontLoadState => {
        const all = (facesOf(id) ?? [faceOf(id)]).map((face) => states[face] ?? 'idle');
        const worst = (['loading', 'error', 'idle'] as const).find((s) => all.includes(s));
        return worst ?? 'loaded';
    };

    const reset = (): void => {
        stopAsking();
        setBegun(false);
        setChosen([]);
        /* Issue #1135 — nor is one waited for a second time. */
        if (!manifestReady()) manifestPromise = null;
        inflight.clear();
        asked.clear();
        epoch += 1;
        reports = [];
        latest = undefined;
        setUnavailable('');
        setLacking([]);
        setDocumentFonts(NO_DOCUMENT_FONTS);
        /* Drop every residency flag back to idle. The store has no `clear`,
         * so blank each known key. */
        for (const id of Object.keys(states)) {
            setStates(id, 'idle');
        }
    };

    return {
        fonts,
        defaults,
        substitutes,
        manifestReady,
        documentFont,
        groups,
        offers: (id) => fonts().some((f) => f.id === id) || listed(id) !== undefined,
        nameOf: (id) => (listed(id) ?? wordFont(id))?.label ?? id,
        documentFonts,
        own,
        computer: local,
        replaced,
        stateOf,
        isLoaded: (id) => stateOf(id) === 'loaded',
        scriptDefaults,
        loadManifest,
        ensureFont,
        loadDefaults,
        seedFace,
        bringFont,
        awaited,
        applyScriptDefaults,
        settled,
        loading: () => loads !== undefined,
        unavailable,
        loadMathFont,
        reset,
    };
}
