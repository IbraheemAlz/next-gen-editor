/* Phase 4 §9 — engine-derived UI state.
 *
 * The store mirrors engine selection events into Solid signals. It never
 * holds document content — only the geometry the engine reports (§9
 * invariant). Engine rects arrive in canvas device pixels; they are
 * converted to CSS pixels here so the DOM overlays land correctly on
 * high-DPI displays. */
import { batch, createSignal, getOwner, onCleanup } from 'solid-js';
import type { CommandObserver, EngineClient } from '../engine/engine-client';
import type {
    Alignment,
    AttrsMixed,
    BandDrawing,
    BlockPath,
    BridgeStoryRef,
    Command,
    Direction,
    Event,
    HeaderFooterArea,
    ImageWrapMode,
    TextBoxHop,
    LogicalRange,
    Point,
    Rect,
    SelectionKind,
    ShapeLook,
    TextAttrs,
} from '../engine/types';
import { topPos } from '../engine/types';
import { bandOf, tEngine, tn, type Band, type ControlState } from '@nge/core';
import { commandMeta } from '@nge/core/command-meta';
import { framingOf, type Framing } from '@nge/ui/picture-model';
import {
    adjacentPicture,
    pictureHittable,
    storyMatches,
    storyOfImage,
    type ActiveStory,
} from '../input/image-keys';
import { spokenPieces } from '../a11y/spoken';
import { ObjectSelection, type SelectedObject } from './object-selection';
import { oneBehind } from './one-behind';
import { boxPart, onFrame } from '../input/picture-frame';
import {
    applyCaretAtOnce,
    createCaretFrameScheduler,
    isVerticalMove,
} from '../components/caret-frame';

/* ——— Shared page-geometry constants ———
 * ONE source of truth for the pointer path, the per-page overlays, and
 * the layout-config dispatches, so their math can never disagree. Page
 * tops derived from these are uniform-A4 approximations — exact
 * per-section geometry (landscape / custom page sizes) needs
 * engine-reported page tops and is tracked separately. */

/** A4 page height in layout pt — engine `PageGeometry::a4()`. */
export const PAGE_H_PT = 841.9;
/** Inter-page gap in layout pt — engine `render::scene::PAGE_GAP_PT`. */
export const PAGE_GAP_PT = 48;
/** Print → screen DPI conversion: 1 pt (engine) = 1/72 inch; 1 CSS px =
 *  1/96 inch; so `screen_dpi_scale = 96 / 72 = 4 / 3`. Multiplied into
 *  the engine's `device_pixel_ratio` so an A4 page renders at the same
 *  physical size as Word / Google Docs at 100% zoom. */
export const SCREEN_DPI_SCALE = 4 / 3;
/** Exact page height in CSS px (841.9 × 4/3 = 1122.533…). NOT the rounded
 *  1123 — a 0.467 px/page error compounds to over half a line by page 30. */
export const PAGE_H_CSS = PAGE_H_PT * SCREEN_DPI_SCALE;
/** Inter-page gap in CSS px (48 × 4/3 = 64) at 100 % zoom — the
 *  `.editor-pages` gap is this × the engine zoom (issue #280). */
export const PAGE_GAP_CSS = PAGE_GAP_PT * SCREEN_DPI_SCALE;
/** A4 page width in layout pt — engine `PageGeometry::a4()`. */
export const PAGE_W_PT = 595.3;
/** A4 page width in CSS px at 100 % zoom (595.3 × 4/3 = 793.73…). */
export const PAGE_W_CSS = PAGE_W_PT * SCREEN_DPI_SCALE;

/* ——— Issue #280 — zoom + the device-px ↔ CSS-px ratio ———
 *
 * Zoom visibly resizes the page: every page card's CSS box is the
 * engine's device-px page size divided by `deviceRatio()`, so 150 %
 * paints a 1.5× larger card instead of a denser bitmap in a fixed box.
 *
 * The engine paints at `scale = base × zoom` with `base = dpr × 4/3`,
 * capped at `MAX_PAINT_SCALE` device px per pt (never below `base`) so a
 * zoomed-in page's backing store stays inside the memory budget (#63 —
 * every mounted page holds one). Below the cap the ratio IS
 * `devicePixelRatio` (crisp); past it the capped bitmap is stretched to
 * the full zoomed size — the page still grows exactly with the zoom.
 * The engine owns the zoom (`SELECTION_CHANGED.zoom`, `ZOOM_PENDING`,
 * `RECOVERED`); the reply to a `SET_ZOOM` lands before the repaint's
 * `PAINTED` broadcast, so geometry converted at receipt always uses the
 * ratio it was painted at. */

/** MIRROR of the engine's `MAX_PAINT_SCALE` (`crates/engine-wasm`). */
export const MAX_PAINT_SCALE = 4;

const [engineZoomSig, setEngineZoomSig] = createSignal(1);

/** The ENGINE's current user zoom fraction (reactive). */
export function engineZoom(): number {
    return engineZoomSig();
}

/** Device px (engine geometry) per CSS px at `zoom` — `devicePixelRatio`
 *  until the paint-scale cap bites (see above). */
export function deviceRatioFor(zoom: number): number {
    const dpr = window.devicePixelRatio || 1;
    const base = dpr * SCREEN_DPI_SCALE;
    const scale = Math.min(base * zoom, Math.max(MAX_PAINT_SCALE, base));
    return scale / (SCREEN_DPI_SCALE * zoom);
}

/** Device px per CSS px at the engine's current zoom (reactive). */
export function deviceRatio(): number {
    return deviceRatioFor(engineZoomSig());
}

/** The engine's effective paint scale (device px per layout pt). */
export function paintScale(): number {
    return deviceRatio() * SCREEN_DPI_SCALE * engineZoomSig();
}

/* Issue #26 — engine-reported per-page geometry (device px, from the
 * `Painted` event). The signal drives the reactive overlays; the
 * module-level mirror lets the non-reactive pointer path read the
 * latest tops at event time without threading the store through
 * `attachPointer`. */
export interface PageGeometry {
    tops: number[];
    heights: number[];
    /** Issue #280 — per-page widths (device px); empty from pre-#280
     *  producers (A4 fallback). */
    widths: number[];
    /** Issue #280 — the device-px-per-CSS-px ratio these numbers were
     *  painted at (captured at receipt, so a card never mixes a new
     *  zoom's ratio with the previous paint's geometry). */
    ratio: number;
}
let latestPageTops: number[] | null = null;

/** Device-px top of page `idx` from the last paginated paint, or `null`
 *  before one lands (callers fall back to the uniform constants). */
export function enginePageTopDevice(idx: number): number | null {
    return latestPageTops?.[idx] ?? null;
}

/** A top and a bottom edge per page (page-local device px). */
interface PageEdges {
    tops: number[];
    bottoms: number[];
}

/** Whether `a` and `b` hold the same numbers in each of `keys`. */
function sameColumns<K extends string>(
    a: Record<K, number[]> | null,
    b: Record<K, number[]> | null,
    keys: readonly K[],
): boolean {
    if (!a || !b) return a === b;
    return keys.every((k) => {
        const [x, y] = [a[k], b[k]];
        return x.length === y.length && x.every((v, i) => v === y[i]);
    });
}

/* Phase 3 (#39) — per-page margins + heights (device px) mirrored for
 * the non-reactive pointer path's header/footer zone gate, and the
 * active story ref for its already-in-this-story exemption. Margins
 * ride every `Painted` (real + synthetic), so the gate stays exact for
 * mixed-geometry sections without a mid-gesture worker round-trip. */
let latestPageMargins: PageEdges | null = null;
let latestPageHeights: number[] | null = null;
/* Issue #71 — per-page EFFECTIVE body extents (page-local device px).
 * Once a band spills past its margin the paginator pushes the body
 * edge, and the whole painted band must stay double-clickable — these
 * supersede the raw margins for the zone gate when present. */
let latestContentExtents: PageEdges | null = null;
/* Issue #602 — where a drawing of a header or footer reaches into the body and
 * is what one sees there (page-local device px). */
let latestBandDrawings: BandDrawing[] = [];

const [editingStorySig, setEditingStorySig] = createSignal<
    BridgeStoryRef | undefined
>(undefined);

/** The active header/footer story (reactive) — also read at event time
 *  by the pointer path. */
export function editingStoryForPointer(): BridgeStoryRef | undefined {
    return editingStorySig();
}

/* Issue #77 — the Alt+F9 field-code view flag, mirrored from every
 * `SelectionChanged` so the key handler can toggle it without a
 * round-trip (the engine owns the state; this is the last broadcast). */
const [fieldCodeViewSig, setFieldCodeViewSig] = createSignal(false);

/** Issue #77 — `true` while field codes are shown (read at key time). */
export function fieldCodeViewForKeys(): boolean {
    return fieldCodeViewSig();
}

/**
 * Which margin band a PAGE-LOCAL device-px point belongs to on page `idx`:
 * the one it lies in, or the one whose drawing it is on (issue #602). `null`
 * for the content area / before the first paginated paint (no gate — pre-paint
 * clicks keep the legacy caret behaviour, the same fallback-then-exact duality
 * the selection overlays use).
 * Issue #162 — a text box is where it is anchored, however far it reaches: a
 * point in one of the edited header is the header's, below its band too, and
 * one in a box of the text is the text's, also in the margin.
 */
export function headerFooterZoneAt(pageIdx: number, at: Point): Band | null {
    const pageTop = latestPageTops?.[pageIdx];
    if (pageTop !== undefined) {
        const dpr = deviceRatio();
        const active = activeStoryForKeys();
        const inBox = imageRectsSig().some(
            (im) =>
                im.textBox &&
                pictureHittable(im, active) &&
                boxPart(im.rect, at.x / dpr, (pageTop + at.y) / dpr) !== undefined,
        );
        if (inBox) return bandOf(active) ?? null;
    }
    /* Issue #71 — prefer the effective content extents (band-intrusion
     * aware); fall back to raw margins for pre-extents paints. */
    const top =
        latestContentExtents?.tops[pageIdx] ?? latestPageMargins?.tops[pageIdx];
    const contentBottomY = latestContentExtents?.bottoms[pageIdx];
    const bottom = latestPageMargins?.bottoms[pageIdx];
    const height = latestPageHeights?.[pageIdx];
    if (top === undefined || height === undefined) {
        return null;
    }
    const footerStartY =
        contentBottomY ?? (bottom !== undefined ? height - bottom : undefined);
    if (footerStartY === undefined) return null;
    if (at.y >= 0 && at.y < top) return 'Header';
    if (at.y > footerStartY && at.y <= height) return 'Footer';
    const drawing = latestBandDrawings.find(
        ({ page, rect: r }) =>
            page === pageIdx &&
            at.x >= r.x &&
            at.x < r.x + r.w &&
            at.y >= r.y &&
            at.y < r.y + r.h,
    );
    return drawing ? (drawing.area === 'Header' ? 'Header' : 'Footer') : null;
}

/* Issue #36 — same module-level-mirror pattern for the selection view:
 * the pointer path decides on right-click whether the press lands inside
 * the active selection (preserve it for the context menu) or outside
 * (move the caret, Word semantics) without threading the store through
 * `attachPointer`. Rects are CSS px, document-absolute. */
interface PointerSelection {
    rects: Rect[];
    kind: SelectionKind;
    /** Issue #1239 — the content control it is in. */
    control?: ControlState | undefined;
}
let latestSelectionView: PointerSelection = {
    rects: [],
    kind: { kind: 'LINEAR' },
};

/** Latest selection rects + kind from `SELECTION_CHANGED`, for the
 *  non-reactive pointer path. */
export function selectionViewForPointer(): PointerSelection {
    return latestSelectionView;
}

/* Issue #44 — inline-image geometry + selection. `imageRectsSig` holds
 * every image's CSS-px rect + resize address (refreshed after each paint
 * via GET_IMAGE_RECTS); `selectedImageSig` is the one the engine has selected
 * (`ObjectSelection`, issue #1024), driving the resize-handle overlay. Both
 * are module-level Solid signals
 * (one editor instance) so the non-reactive pointer path can select an
 * image on pointerdown and the reactive overlay can render its handles. */
export interface ImageRectCss {
    path: BlockPath;
    at: number;
    /** Issue #224 — the `DocumentTree::media` key (`ImageRect.media_key`),
     *  not the deprecated `rel_id`. */
    mediaKey: string;
    /** CSS px, document-absolute. Issue #191 — the UNROTATED frame: the
     *  picture on the page is this rect turned by {@link rotationDeg}. */
    rect: Rect;
    /** Issue #191 — clockwise rotation about the rect's centre, degrees. */
    rotationDeg: number;
    /** Issue #853 — what is cropped away, the turn and the mirror, as the
     *  picture tools change them. A drawing has no crop, and all zero is what
     *  one says that cannot be turned. */
    framing: Framing;
    /** Issue #1099 — the tools can turn and mirror it. */
    canTurn: boolean;
    /** Issue #1237 — another picture file can take its place. */
    canReplace: boolean;
    widthEmu: number;
    heightEmu: number;
    /** Issue #69 — `true` for a floating (`<wp:anchor>`) image: the body
     *  drags to reposition it (`MOVE_IMAGE`); inline images only resize. */
    floating: boolean;
    /** Issue #137 — it can be made floating where it stands. */
    canFloat: boolean;
    /** Issue #69 — top-left of the float's reference frame, CSS px,
     *  document-absolute (same space as `rect`).
     *  A dragged rect converts back to frame-relative EMU offsets with the
     *  pure ratio `widthEmu / rect.w`, like the resize handles. */
    frameX: number;
    frameY: number;
    /** Issue #853 — the axis is aligned (left, centred, …), not placed at a
     *  distance: only a drag or a typed distance changes that. */
    alignedH: boolean;
    alignedV: boolean;
    /** Issue #82 — the floating image's text-wrap mode (`undefined` for
     *  an inline image). */
    wrap: ImageWrapMode | undefined;
    /** Issue #206 — the text-box story chain the picture lives in (empty
     *  for a body picture); `path` is rooted in that story. Handed back as
     *  the `story` of RESIZE_IMAGE / MOVE_IMAGE / SET_IMAGE_WRAP. */
    story: TextBoxHop[];
    /** Issue #206 — the owning story's `outer/inner` id (`''` for body);
     *  issue #573 — the part's rid for a header / footer picture; issue #853
     *  — the note's id. */
    storyRid: string;
    /** Issue #573 — `ImageRect.story_area`: `'Header'` / `'Footer'` for a
     *  picture of the header / footer being edited (listed only then, its
     *  `path` rooted in that part, `story` empty), the same for the footnote
     *  or endnote being edited (issue #853), `'TextBox'` for a text-box
     *  picture, `undefined` for a body picture. */
    storyArea: HeaderFooterArea | undefined;
    /** Issue #162 — `ImageRect.band`: the header or footer it stands in, itself
     *  or in a text box there. */
    band: HeaderFooterArea | undefined;
    /** Issue #896 — Word's horizontal line: a size and nothing else. */
    line: boolean;
    /** Issue #167 — a text box: its border takes hold of it, a press inside
     *  it is for its text. */
    textBox: boolean;
    /** Issue #1304 — how a shape or text box is painted. */
    look: ShapeLook | undefined;
    /** Issue #123 — of an object behind the text: the lines of text over it,
     *  CSS px, document-absolute. A press on one is the text's. */
    textOver: Rect[];
    /** Issue #947 — a chart. */
    chart: boolean;
}
export interface ImageAddr {
    path: BlockPath;
    at: number;
    /** Issue #206 — the picture's text-box story chain (empty = body). */
    story: TextBoxHop[];
    /** Issue #573 — the header, footer or note a picture is in (its `path` is
     *  rooted there, so `(path, at)` alone collides with a body picture). */
    storyArea?: HeaderFooterArea | undefined;
    storyRid?: string | undefined;
    /** Issue #506 — set while the picture is selected but no
     *  `GET_IMAGE_RECTS` reply has listed it yet (one just put in). */
    unlisted?: true;
}
const [imageRectsSig, setImageRectsSig] = createSignal<ImageRectCss[]>([]);
const [selectedImageSig, setSelectedImageSig] = createSignal<ImageAddr | null>(null, {
    equals: (a, b) =>
        a === b ||
        (a !== null &&
            b !== null &&
            sameImageAddr(a, b) &&
            a.unlisted === b.unlisted),
});
/* Issue #506 — the caret overlay stays hidden while this is set: a command
 * has left the object selection, and until it is answered the last caret is
 * the one the object selection had replaced. Released in the task of that
 * answer, together with the caret it brings. */
const [caretHeldSig, setCaretHeldSig] = createSignal(false);

/** Latest image rects (CSS px) for the non-reactive pointer path. */
export function imageRectsForPointer(): ImageRectCss[] {
    return imageRectsSig();
}

const samePath = (a: BlockPath, b: BlockPath): boolean =>
    a.steps.length === b.steps.length &&
    a.steps.every((s, i) => {
        const o = b.steps[i]!;
        if (s.kind !== o.kind) return false;
        if (s.kind === 'BLOCK' && o.kind === 'BLOCK') return s.idx === o.idx;
        if (s.kind === 'CELL' && o.kind === 'CELL')
            return s.row === o.row && s.col === o.col;
        return false;
    });

/** Issue #573 — the story a picture belongs to: `''` for the body, else the
 *  header, footer, note or text box (whose `storyRid` spells its chain). */
const storyKey = (a: ImageAddr): string =>
    a.storyArea === undefined ? '' : `${a.storyArea}:${a.storyRid ?? ''}`;

/** `true` when two image addresses name the same picture — same story (issue
 *  #206: a picture's path is rooted there, so `(path, at)` alone can collide
 *  with a body picture), path and anchor byte. */
export const sameImageAddr = (a: ImageAddr, b: ImageAddr): boolean =>
    a.at === b.at && samePath(a.path, b.path) && storyKey(a) === storyKey(b);

/** The picture under a document-absolute CSS point that a click may select
 *  while the engine edits `active` (`pictureHittable`, issue #573: only
 *  the active story's drawings when a header / footer is edited, never a
 *  header / footer picture otherwise), if any. No side effect. The list is in
 *  the order of painting, what stands in a box behind the box, so the last hit
 *  is on top. Issue #123 — the letters over an object behind the text are the
 *  text's. Issue #167 — a text box is hit by its border; its inside is its
 *  text's, whatever lies under it. `only` narrows the candidates further. */
export function imageAtPoint(
    cssX: number,
    cssY: number,
    active: ActiveStory | undefined,
    only: (im: ImageRectCss) => boolean = () => true,
): ImageRectCss | undefined {
    let hit: ImageRectCss | undefined;
    for (const im of imageRectsSig()) {
        if (!pictureHittable(im, active) || !only(im)) continue;
        if (im.textOver.some((line) => onFrame(line, 0, cssX, cssY))) continue;
        if (im.textBox) {
            const part = boxPart(im.rect, cssX, cssY);
            if (part) hit = part === 'border' ? im : undefined;
        } else if (onFrame(im.rect, im.rotationDeg, cssX, cssY)) {
            /* Issue #191 — on the turned picture itself: a press beside it, in
               its bounding box, belongs to the text. */
            hit = im;
        }
    }
    return hit;
}

/** Select `im` as an object, for the next command and on the page (handles, no
 *  caret). Its story is the one being edited, or the caller has just sent the
 *  engine there. Resolves when the engine has answered. */
export async function selectImage(
    client: Pick<EngineClient, 'dispatch'>,
    im: Omit<SelectedImageForKeys, 'floating'>,
): Promise<void> {
    const story = storyOfImage(im);
    const { path, at } = im;
    await client
        .dispatch({
            type: 'SELECT_OBJECT',
            path,
            at,
            ...(story && { story_area: story.area as HeaderFooterArea, story_rid: story.rid }),
        })
        .catch((e: unknown) => console.error('select the picture failed', e));
}

/** The address of the object the engine has selected, from the list of
 *  pictures; `null` when the list, being `listed`, does not have it. A picture
 *  in a text box needs the list, which names the boxes around it. */
function imageAddr(object: SelectedObject, listed: boolean): ImageAddr | null {
    const { path, at, story } = object;
    const im = imageRectsSig().find(
        (r) => r.at === at && samePath(r.path, path) && storyMatches(r, story),
    );
    if (im) {
        const { storyArea, storyRid } = im;
        return { path, at, story: im.story, storyArea, storyRid };
    }
    if (listed || story?.area === 'TextBox') return null;
    return {
        path,
        at,
        story: [],
        storyArea: story?.area as HeaderFooterArea | undefined,
        storyRid: story?.rid,
        unlisted: true,
    };
}

/** What the key path needs of the selected picture (`input/image-keys.ts`
 *  `KeyedImage`). */
export type SelectedImageForKeys = Pick<
    ImageRectCss,
    'path' | 'at' | 'story' | 'storyRid' | 'storyArea' | 'band' | 'floating'
>;

/** Issue #863 — the selected picture or shape as the page shows it, for the
 *  tabs of the ribbon that are about it. */
export function selectedObject(): ImageRectCss | undefined {
    const sel = selectedImageSig();
    return sel ? imageRectsSig().find((r) => sameImageAddr(r, sel)) : undefined;
}

/** Issue #554 — the selected picture's current rect, for the non-reactive
 *  key path (`undefined` when nothing is selected or the engine no longer
 *  lists it). Issue #506 — one the rect query has not listed yet answers
 *  from its address. */
export function selectedImageForKeys(): SelectedImageForKeys | undefined {
    const sel = selectedImageSig();
    if (!sel) return undefined;
    const listed = selectedObject();
    if (listed) return listed;
    if (sel.unlisted) {
        return {
            path: sel.path,
            at: sel.at,
            story: sel.story,
            storyRid: sel.storyRid ?? '',
            storyArea: sel.storyArea,
            band: undefined,
            floating: false,
        };
    }
    return undefined;
}

/* Issue #506 — a press on a picture of a story that is NOT the active one
 * (a text-box picture from the body or from another box, a body picture
 * from inside a box: #220) enters the picture's story and selects it in
 * one click: the same press goes to `PLACE_CARET_AT_POINT`, which routes a
 * press inside a box into its story and a press outside every box back to
 * the body (#83). Until that reply lands the mirrored editing story is
 * still the old one, so the key path answers with the story the engine
 * WILL be in when the next command runs (the worker queue applies the
 * entry first). */
let pendingStoryEntry: { target: ActiveStory | undefined; token: number } | null = null;
let storyEntryToken = 0;

/** The story a picture's positions are rooted in (`input/image-keys.ts`). */
export { storyOfImage };

/** Record that `settled` (a `PLACE_CARET_AT_POINT`) enters `target`. When
 *  it lands in another story (the press was on a part of a box picture
 *  outside the box's frame, or on a body picture under a box), the engine
 *  refuses to select the picture: only the active story's pictures are
 *  selectable. */
export function noteStoryEntry(target: ActiveStory | undefined, settled: Promise<unknown>): void {
    const token = ++storyEntryToken;
    pendingStoryEntry = { target, token };
    const done = (): void => {
        if (pendingStoryEntry?.token === token) pendingStoryEntry = null;
    };
    settled.then(done, done);
}

/** The last broadcast editing story as `ActiveStory`. */
function editingStoryForKeys(): ActiveStory | undefined {
    const s = editingStorySig();
    return s && { area: s.area, rid: s.rid, band: s.band };
}

/** Issue #506 — the story the engine's caret is in for the next command
 *  (`input/image-keys.ts` `ActiveStory`): a pending story entry, else the
 *  last broadcast editing story (`undefined` = the body). */
export function activeStoryForKeys(): ActiveStory | undefined {
    return pendingStoryEntry ? pendingStoryEntry.target : editingStoryForKeys();
}

/* Issue #898 — whether the engine's caret is in an equation, as far as the
 * page has heard, and the commands on their way that may move it. */
let caretInEquation = false;
const movesAhead = new Set<Command>();

/** Whether the next command finds the caret in an equation. One that is still
 *  on its way in counts (Alt+= with Escape right behind it); `undefined`: an
 *  arrow key or a click that is not answered yet may have gone into one. */
export function equationForKeys(): boolean | undefined {
    if (caretInEquation) return true;
    if (movesAhead.size === 0) return false;
    return [...movesAhead].some((cmd) => cmd.type === 'INSERT_EQUATION') || undefined;
}

const equationObserver: CommandObserver = {
    posted: (cmd) => {
        if (commandMeta(cmd.type).moves_selection) movesAhead.add(cmd);
    },
    answered: (cmd) => void movesAhead.delete(cmd),
};

/** The current selection: its logical range plus rendered rectangles. */
export interface SelectionView {
    range: LogicalRange;
    rects: Rect[];
}

/** Undo/redo availability — drives the toolbar's Undo/Redo buttons. */
export interface UndoState {
    canUndo: boolean;
    canRedo: boolean;
}

const EMPTY_RANGE: LogicalRange = {
    start: topPos(0, 0),
    end: topPos(0, 0),
};

/** Device-pixel rect → CSS-pixel rect. */
function toCssRect(r: Rect, dpr: number): Rect {
    return { x: r.x / dpr, y: r.y / dpr, w: r.w / dpr, h: r.h / dpr };
}

/**
 * Subscribe to the engine and expose its selection state as Solid signals.
 * Created once by `App` and passed to the overlays.
 */
export function createEngineStore(client: EngineClient) {
    const [caret, setCaret] = createSignal<Rect | null>(null);
    /* Issue #559 (memo §11) - the caret rect the OVERLAYS draw: the newest
       engine caret applied once per animation frame (`caret-frame.ts`), or
       at once for the reply to a vertical `MOVE_CARET`. ONE scheduler for
       every page's overlay; `caret` above stays the engine's latest (IME
       anchoring, the caret reveal and the toolbar read that one). */
    const [overlayCaret, setOverlayCaret] = createSignal<Rect | null>(null);
    const caretFrame = createCaretFrameScheduler<Rect>((rect) => setOverlayCaret(rect));
    if (getOwner()) onCleanup(() => caretFrame.dispose());
    /* Set by the reply observer for the `SELECTION_CHANGED` that answers a
       vertical `MOVE_CARET`; consumed by the very next subscriber call (the
       client runs the observers, then fans the same reply out). */
    let verticalMoveReply = false;
    /* The caret of the last selection: what an input method composes has carets
       of its own, and this one is drawn again when none of it is left. */
    let selectionCaret: Rect | null = null;
    const [selection, setSelection] = createSignal<SelectionView>({
        range: EMPTY_RANGE,
        rects: [],
    });
    const [attrsAtCaret, setAttrsAtCaret] = createSignal<TextAttrs | null>(null);
    /* Phase 9b — per-flag "mixed across the selection" bitmap. The
       toolbar reads it to switch each B/I/U/S button between
       OFF/ON/INDETERMINATE so a selection straddling a styled boundary
       doesn't mis-render the start position's value as the whole
       selection's. Default to all-false on no selection. */
    const [attrsMixed, setAttrsMixed] = createSignal<AttrsMixed>({
        bold: false,
        italic: false,
        underline: false,
        strike: false,
        font_size: false,
        font_family: false,
    });
    const [undoState, setUndoState] = createSignal<UndoState>({
        canUndo: false,
        canRedo: false,
    });
    /* Effective alignment of the caret's paragraph + the document base
       direction — together they drive the toolbar's alignment picker. */
    const [paragraphAlignment, setParagraphAlignment] = createSignal<Alignment>('Start');
    const [baseDirection, setBaseDirection] = createSignal<Direction>('Ltr');
    /* Phase 9c — effective paragraph base direction (`<w:bidi>`),
       tri-state: `Ltr` / `Rtl` when every paragraph in the range
       agrees, `null` when they disagree → toolbar's LTR/RTL buttons
       render INDETERMINATE. Distinct from `baseDirection`, which is
       the document-level direction for the alignment picker; this
       reflects the SELECTION's paragraph direction. */
    const [paragraphDirection, setParagraphDirection] = createSignal<Direction | null>('Ltr');
    const [announcement, setAnnouncement] = createSignal('');
    /* Sprint 10 — separate `aria-live="assertive"` channel. Engine
       emits this priority only for errors / blocked actions; the UI
       interrupts the screen reader instead of waiting for a pause. */
    const [assertiveAnnouncement, setAssertiveAnnouncement] = createSignal('');
    /* Issue #1322 — what the caret meets. New runs for every message, so new
       elements: one that says the same as the one before is read again. */
    const [spoken, setSpoken] = createSignal<ReturnType<typeof spokenPieces>>([]);
    /* Issue #48 — UI-side (non-engine) failure channel. Browser-API
       failures (e.g. a clipboard write blocked by lost focus or
       permissions) never produce an `Event::Error` — the engine was
       never involved — so the shell needs its own signal for the
       visible error banner. Setting a message also re-emits it on the
       assertive live region (mirroring the `Event::Error` handling
       below) so screen readers hear it; clearing (`null`) is silent. */
    /* `equals: false` so a REPEATED identical failure still re-arms the
       banner's 6 s dismiss timer (createSignal's default === comparator
       would swallow the second set as a no-op). No assertive live-region
       mirror here: the visible banner itself carries role="alert", so a
       second pipe would announce every error twice to screen readers. */
    const [uiError, setUiError] = createSignal<string | null>(null, {
        equals: false,
    });
    /* PR 4 — selection flavour. Linear by default; `TableCells` when the
       drag stayed inside a single table and covered multiple cells. */
    const [selectionKind, setSelectionKind] = createSignal<SelectionKind>({ kind: 'LINEAR' });
    /* Phase 6b — paginated layout reach. `documentHeight` is the engine's
       total Y span (every page + the inter-page gap) in device px; the
       canvas mount divides by `devicePixelRatio` to set its CSS height
       so the browser scrollbar exposes every page. `pageCount` drives
       the document-info UI strip. */
    const [documentHeight, setDocumentHeight] = createSignal(0);
    /* Issue #51 — virtual scroll range. With the viewport cull actually
       firing, `documentHeight` covers only the laid-out band; the
       engine's per-paint estimate (real band + avg-height fudge per
       unlaid block) is what the scroller must expose, or the user can
       never scroll INTO the unlaid tail to trigger EXPAND_LAYOUT. */
    const [estimatedDocumentHeight, setEstimatedDocumentHeight] = createSignal(0);
    const [pageCount, setPageCount] = createSignal(1);
    /* Audit gap C.H1 — `true` once the lazy paginator has laid out every
       block; gates the shell's scroll-driven EXPAND_LAYOUT dispatches
       (an expand past a fully-laid-out tail would repaint for nothing). */
    const [isFullLayout, setIsFullLayout] = createSignal(false);
    /* Issue #922 — the geometry signals move only with the numbers: every
       keystroke paints, and each page card reads them. */
    const [pageGeometry, setPageGeometry] = createSignal<PageGeometry | null>(null, {
        equals: (a, b) => a?.ratio === b?.ratio && sameColumns(a, b, ['tops', 'heights', 'widths']),
    });
    const sameEdges = {
        equals: (a: PageEdges | null, b: PageEdges | null) => sameColumns(a, b, ['tops', 'bottoms']),
    };
    /* Phase 3 (#39) — reactive per-page margins (device px) for the
       StoryModeOverlay's dim + band-outline geometry. */
    const [marginGeometry, setMarginGeometry] = createSignal<PageEdges | null>(null, sameEdges);
    /* Issue #505 — reactive twin of `latestContentExtents` (page-local
       device px of each page's EFFECTIVE body top / bottom edge: the
       margins pushed inward by a band that overflows them). The story
       overlay outlines the band the zone gate tests against, so the
       band you double-click, the band that lights up and the band the
       entry caret sits in are one region. */
    const [contentGeometry, setContentGeometry] = createSignal<PageEdges | null>(null, sameEdges);
    let announced = false;

    /** `PAINTED.image_count`: every picture of the body and its text boxes
     *  (and of the header, footer or note being edited), laid out or not. */
    let imageCount = 0;
    /* Issue #1024 — the picture the engine has selected, on the page. */
    const objects = new ObjectSelection((what, listed) => {
        const object = typeof what === 'object' ? what : undefined;
        const addr = object ? imageAddr(object, listed) : null;
        batch(() => {
            setCaretHeldSig(what === 'waiting');
            setSelectedImageSig(addr);
        });
        if (object && !listed && (!addr || addr.unlisted)) void refreshImageRects();
    });
    client.observeCommands(objects);
    client.observeCommands(equationObserver);

    /* Issue #44 — query image geometry and mirror it (device px → CSS
       px) into the module-level signal the overlay + pointer path read.
       Every paint asks: a burst of them gets one answer behind the first. */
    const refreshImageRects = oneBehind(async () => {
        try {
            const evt = await client.dispatch({ type: 'GET_IMAGE_RECTS' });
            if (evt.type !== 'IMAGE_RECTS') return;
            const dpr = deviceRatio();
            const rects: ImageRectCss[] = evt.images.map((im) => ({
                path: im.path,
                at: im.at,
                mediaKey: im.media_key,
                rect: toCssRect(im.rect, dpr),
                rotationDeg: im.rotation_deg ?? 0,
                framing: framingOf(im.framing),
                canTurn: im.can_turn ?? false,
                canReplace: im.can_replace ?? false,
                widthEmu: im.width_emu,
                heightEmu: im.height_emu,
                floating: im.floating,
                canFloat: im.can_float ?? false,
                frameX: im.frame_x / dpr,
                frameY: im.frame_y / dpr,
                alignedH: im.aligned_h ?? false,
                alignedV: im.aligned_v ?? false,
                wrap: im.wrap,
                story: im.story ?? [],
                storyRid: im.story_rid ?? '',
                storyArea: im.story_area,
                band: im.band,
                line: im.line ?? false,
                textBox: im.text_box ?? false,
                look: im.look,
                textOver: (im.text_over ?? []).map((line) => toCssRect(line, dpr)),
                chart: im.chart ?? false,
            }));
            batch(() => {
                setImageRectsSig(rects);
                objects.listed();
            });
        } catch (e) {
            console.error('refreshImageRects failed', e);
        }
    });

    /** Select the next / previous picture of `story` from `from`
     *  (`adjacentPicture`), then `onSelected` (bring it into view). `false`:
     *  there is none, and the selection stays. The engine lists the pictures of
     *  the laid-out pages only, so on the way down the layout grows - doubling,
     *  a handful of rounds at most - while the document holds pictures that are
     *  not listed yet. Another key or a click that comes first wins: then
     *  `from` is not where the selection is (`still`). */
    const selectAdjacentImage = async (
        from: Pick<SelectedImageForKeys, 'path' | 'at'>,
        story: ActiveStory | undefined,
        forward: boolean,
        still: () => boolean,
        onSelected: () => void,
    ): Promise<boolean> => {
        const find = () => adjacentPicture(imageRectsSig(), from, story, forward);
        let next = find();
        while (
            !next &&
            forward &&
            story === undefined &&
            !isFullLayout() &&
            imageRectsSig().length < imageCount
        ) {
            const laidOut = documentHeight();
            await client.dispatch({ type: 'EXPAND_LAYOUT', target_y: (2 * laidOut) / paintScale() });
            await refreshImageRects();
            if (!still()) return true;
            next = find();
            if (documentHeight() <= laidOut) break;
        }
        if (!next) return false;
        await selectImage(client, next);
        /* Its page is mounted with the caret (issue #922), the handles too. */
        const sel = selectedImageSig();
        if (sel && sameImageAddr(sel, next)) onSelected();
        return true;
    };

    /** Issue #789 — Tab / Shift+Tab with a picture selected. */
    const stepSelectedImage = async (forward: boolean, onSelected: () => void): Promise<void> => {
        const from = selectedImageForKeys();
        if (!from) return;
        const still = (): boolean => {
            const sel = selectedImageSig();
            return sel !== null && sameImageAddr(sel, from);
        };
        await selectAdjacentImage(from, storyOfImage(from), forward, still, onSelected);
    };

    /** Issue #1453 — Ctrl+Alt+5: select the picture nearest to the caret in its
     *  story, the next one behind it, else the last one in front of it. From a
     *  selected picture the key goes on like Tab. */
    const selectNearestImage = async (onSelected: () => void): Promise<void> => {
        if (selectedImageForKeys()) return stepSelectedImage(true, onSelected);
        /* The answer comes behind those to the keys pressed before. */
        await refreshImageRects();
        const { start: caret } = selection().range;
        const still = (): boolean => {
            const { start } = selection().range;
            const there = start.offset === caret.offset && samePath(start.path, caret.path);
            return there && selectedImageSig() === null;
        };
        if (selectedImageSig() !== null) return;
        /* As if the character in front of the caret were the selected one: a
           picture right behind the caret is the next. */
        const from = { path: caret.path, at: caret.offset - 1 };
        const story = activeStoryForKeys();
        const found = await selectAdjacentImage(from, story, true, still, onSelected);
        if (!found) await selectAdjacentImage(from, story, false, still, onSelected);
    };

    client.onCommandReply((cmd, evt) => {
        verticalMoveReply =
            cmd.type === 'MOVE_CARET' &&
            evt.type === 'SELECTION_CHANGED' &&
            isVerticalMove(cmd.direction);
    });

    const onEvent = (ev: Event): void => {
        /* No caret on the page until now: the next one is drawn at once. */
        const caretHidden = caretHeldSig() || selectedImageSig() !== null;
        objects.event(ev);
        if (ev.type === 'SELECTION_CHANGED') {
            /* Issue #280 — the zoom rides this very event; adopt it BEFORE
               converting its rects so they use the ratio they were
               produced at. */
            if (ev.zoom !== undefined) setEngineZoomSig(ev.zoom);
            const dpr = deviceRatio();
            const cssRects = ev.rects.map((r) => toCssRect(r, dpr));
            latestSelectionView = {
                rects: cssRects,
                kind: ev.selection_kind,
                control: ev.control,
            };
            const caretRect = toCssRect(ev.caret, dpr);
            selectionCaret = caretRect;
            setCaret(caretRect);
            const previousStory = editingStorySig();
            const story = ev.editing_story;
            const storyChanged =
                previousStory?.rid !== story?.rid ||
                previousStory?.area !== story?.area ||
                previousStory?.page !== story?.page;
            caretFrame.push(
                caretRect,
                applyCaretAtOnce({
                    vertical: verticalMoveReply,
                    overlayHidden: caretHidden || selectedImageSig() !== null,
                    storyChanged,
                }),
            );
            verticalMoveReply = false;
            setSelection({
                range: ev.range,
                rects: cssRects,
            });
            setAttrsAtCaret(ev.attrs_at_caret);
            setAttrsMixed(ev.attrs_mixed);
            setParagraphDirection(ev.paragraph_direction ?? null);
            setUndoState({ canUndo: ev.can_undo, canRedo: ev.can_redo });
            setParagraphAlignment(ev.paragraph_alignment);
            setBaseDirection(ev.direction);
            setSelectionKind(ev.selection_kind);
            caretInEquation = ev.selection_kind.kind === 'EQUATION';
            setEditingStorySig(ev.editing_story);
            setFieldCodeViewSig(ev.field_code_view);
            /* Issue #853 — the pictures of a header, footer or note are listed
               while it is edited, and a click into a note paints nothing. */
            if (storyChanged) void refreshImageRects();
        } else if (ev.type === 'COMPOSITION_UPDATED') {
            /* Issues #571, #132 and #633 — the page shows the composed text,
               and no longer what it stands in for: that highlight goes. (The
               logical range stays: a composition that is given up brings the
               selection back.) The windows of the input method open in front
               of the text, where the hidden input stands; the caret is drawn
               behind it, where the next letter goes. Both come without a value
               when nothing of it shows, or a click has moved the selection
               away: then that one's caret is drawn. */
            const css = (r: Rect | undefined): Rect | null =>
                r ? toCssRect(r, deviceRatio()) : selectionCaret;
            const front = css(ev.caret);
            const behind = css(ev.caret_behind);
            if (front) setCaret(front);
            /* Issue #559 — the overlays draw through the ONE frame scheduler,
               like every other caret move. */
            if (behind)
                caretFrame.push(
                    behind,
                    applyCaretAtOnce({
                        vertical: false,
                        overlayHidden: caretHidden || selectedImageSig() !== null,
                        storyChanged: false,
                    }),
                );
            if (ev.replaces) {
                latestSelectionView = { ...latestSelectionView, rects: [] };
                setSelection({ range: selection().range, rects: [] });
            }
        } else if (ev.type === 'ZOOM_PENDING') {
            /* Issue #239/#280 — a zoom queued before the first paint: the
               boot paint will already be at this zoom. */
            setEngineZoomSig(ev.zoom);
        } else if (ev.type === 'RECOVERED') {
            movesAhead.clear();
            /* Issue #97/#280 — the respawned engine's restored zoom. */
            setEngineZoomSig(ev.zoom ?? 1);
        } else if (ev.type === 'PAINTED') {
            /* Phase 6b — paginator reach. The engine emits
               `document_height` (device px) and `page_count` on every
               paint; mirror them into signals so `EditorCanvas` resizes
               itself to fit every page and the scrollbar exposes
               them. Edits that grow / shrink the page count flow
               through here. */
            setDocumentHeight(ev.document_height);
            setEstimatedDocumentHeight(ev.estimated_document_height);
            setPageCount(ev.page_count);
            setIsFullLayout(ev.is_full_layout);
            /* Issue #26 — harness paths bypass pagination and emit empty
               arrays; keep the last real geometry in that case. */
            if (ev.page_tops.length > 0) {
                latestPageTops = ev.page_tops;
                latestPageHeights = ev.page_heights;
                setPageGeometry({
                    tops: ev.page_tops,
                    heights: ev.page_heights,
                    widths: ev.page_widths ?? [],
                    ratio: deviceRatio(),
                });
            }
            /* Phase 3 (#39) — margin zones for the pointer gate + the
               story overlay. */
            if (ev.page_margin_tops.length > 0) {
                latestPageMargins = {
                    tops: ev.page_margin_tops,
                    bottoms: ev.page_margin_bottoms,
                };
                setMarginGeometry({
                    tops: ev.page_margin_tops,
                    bottoms: ev.page_margin_bottoms,
                });
            }
            /* Issue #71 — effective body extents (band-intrusion
               aware): the zone gate's preferred truth. */
            if (ev.page_content_tops.length > 0) {
                latestContentExtents = {
                    tops: ev.page_content_tops,
                    bottoms: ev.page_content_bottoms,
                };
                setContentGeometry(latestContentExtents);
                latestBandDrawings = ev.band_drawings ?? [];
            }
            /* Issue #44 — refresh inline-image geometry after a paint so
               the resize-handle overlay tracks images through edits,
               scroll (lazy layout), and resizes. Pure query — no repaint,
               so no feedback loop. Gated on `image_count` so an image-free
               document (the common case) never pays the extra worker
               round-trip; the `imageRects` check still fires the final
               clearing refresh when the last image was just removed. */
            imageCount = ev.image_count;
            if (ev.image_count > 0 || imageRectsSig().length > 0) {
                void refreshImageRects();
            }
        } else if (ev.type === 'ACCESSIBILITY_TREE_DELTA') {
            /* The first delta from a fresh engine is a single REPLACE; use its
               node count for the one-time "document loaded" announcement. */
            if (!announced) {
                announced = true;
                const first = ev.patches[0];
                const n = first && first.type === 'REPLACE' ? first.tree.nodes.length : 0;
                setAnnouncement(
                    tn(n, 'Document loaded — 1 block.', 'Document loaded — {n} blocks.'),
                );
            }
        } else if (ev.type === 'ANNOUNCEMENT') {
            /* Sprint 10 — engine-side announcement (priority + message
               computed by the engine; the UI just routes to the right
               aria-live region). Re-emit on every event so a duplicate
               message still narrates (the screen reader otherwise
               skips identical successive content). */
            if (ev.spoken?.length) {
                setSpoken(spokenPieces(ev.spoken));
            } else if (ev.priority === 'Assertive') {
                setAssertiveAnnouncement('');
                queueMicrotask(() => setAssertiveAnnouncement(tEngine(ev.message)));
            } else {
                setAnnouncement('');
                queueMicrotask(() => setAnnouncement(tEngine(ev.message)));
            }
        }
        /* An `ERROR` is not repeated here: whoever shows a refusal (the
           toast, the File menu's banner, the dialog that asked) is a live
           region of its own, and in the user's words. */
    };
    /* What one event says is drawn in one go. */
    client.subscribe((ev) => batch(() => onEvent(ev)));

    return {
        caret,
        /** Issue #559 - the caret rect the overlays draw (coalesced to one
         *  update per frame; vertical moves apply at once). */
        overlayCaret,
        selection,
        attrsAtCaret,
        attrsMixed,
        undoState,
        paragraphAlignment,
        baseDirection,
        paragraphDirection,
        announcement,
        assertiveAnnouncement,
        spoken,
        uiError,
        setUiError,
        selectionKind,
        documentHeight,
        estimatedDocumentHeight,
        pageCount,
        isFullLayout,
        pageGeometry,
        /* Issue #44 — inline-image rects + selection for the resize
           overlay. `imageRects` are CSS px, document-absolute. */
        imageRects: imageRectsSig,
        selectedImage: selectedImageSig,
        /** Issue #506 — the caret overlay waits for the reply that places
         *  the caret after a key left the object selection. */
        caretHeld: caretHeldSig,
        refreshImageRects,
        stepSelectedImage,
        selectNearestImage,
        /* Phase 3 (#39) — active story for overlays + control gating. */
        editingStory: editingStorySig,
        /* Issue #77 — Alt+F9 field-code view flag. */
        fieldCodeView: fieldCodeViewSig,
        marginGeometry,
        /** Issue #505 — effective body extents per page (device px,
         *  page-local), `null` before a paginated paint. */
        contentGeometry,
        /** Issue #280 — the engine's user zoom (reactive). */
        zoom: engineZoomSig,
        /** Issue #280 — device px per CSS px at the last paint (the
         *  ratio the page geometry + margins were produced at). */
        paintRatio: (): number => pageGeometry()?.ratio ?? deviceRatio(),
        /** CSS-px top of page `idx` — engine-exact once a paginated paint
         *  reported geometry; uniform-A4 fallback (× zoom) before that. */
        pageTopCss: (idx: number): number => {
            const g = pageGeometry();
            const top = g?.tops[idx];
            return g && top !== undefined
                ? top / g.ratio
                : idx * (PAGE_H_CSS + PAGE_GAP_CSS) * engineZoomSig();
        },
        /** CSS-px height of page `idx` — same fallback rules. */
        pageHeightCss: (idx: number): number => {
            const g = pageGeometry();
            const h = g?.heights[idx];
            return g && h !== undefined ? h / g.ratio : PAGE_H_CSS * engineZoomSig();
        },
        /** Issue #280 — CSS-px width of page `idx` — same fallback rules. */
        pageWidthCss: (idx: number): number => {
            const g = pageGeometry();
            const w = g?.widths[idx];
            return g && w !== undefined ? w / g.ratio : PAGE_W_CSS * engineZoomSig();
        },
        /** Issue #280 — CSS size of page `idx`'s CARD: the engine sizes the
         *  canvas backing store to `ceil(device px)`, so the card is that
         *  bitmap ÷ the ratio — one bitmap pixel per device pixel at
         *  100 % (no resampling blur), overlays in the same page-local
         *  CSS space. */
        pageCardCss: (idx: number): { w: number; h: number } => {
            const g = pageGeometry();
            const w = g?.widths[idx];
            const h = g?.heights[idx];
            const z = engineZoomSig();
            return {
                w: g && w !== undefined ? Math.ceil(w) / g.ratio : PAGE_W_CSS * z,
                h: g && h !== undefined ? Math.ceil(h) / g.ratio : PAGE_H_CSS * z,
            };
        },
        /** Issue #280 — inter-page gap in CSS px at the engine zoom (the
         *  engine's `PAGE_GAP_PT × scale`, ÷ the ratio). */
        pageGapCss: (): number => PAGE_GAP_CSS * engineZoomSig(),
        /** Issue #280 — device px → CSS px at the last paint's ratio. */
        deviceToCss: (v: number): number => v / (pageGeometry()?.ratio ?? deviceRatio()),
    };
}

export type EngineStore = ReturnType<typeof createEngineStore>;
