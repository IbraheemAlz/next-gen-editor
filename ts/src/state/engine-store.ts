/* Phase 4 §9 — engine-derived UI state.
 *
 * The store mirrors engine selection events into Solid signals. It never
 * holds document content — only the geometry the engine reports (§9
 * invariant). Engine rects arrive in canvas device pixels; they are
 * converted to CSS pixels here so the DOM overlays land correctly on
 * high-DPI displays. */
import { batch, createSignal, getOwner, onCleanup } from 'solid-js';
import type { EngineClient } from '../engine/engine-client';
import type {
    A11yNode,
    A11yTable,
    Alignment,
    AttrsMixed,
    BlockPath,
    BridgeStoryRef,
    Command,
    Direction,
    Event,
    HeaderFooterArea,
    ImageWrapMode,
    TextBoxHop,
    LogicalPos,
    LogicalRange,
    Rect,
    SelectionKind,
    TextAttrs,
} from '../engine/types';
import { topPos } from '../engine/types';
import { isShownByItsControl } from '@nge/ui/error-owners';
import { framingOf, type Framing } from '@nge/ui/picture-model';
import {
    SENTINEL_LEN,
    adjacentPicture,
    leavesPicture,
    pictureHittable,
    storyMatches,
    storyOfImage,
    type ActiveStory,
} from '../input/image-keys';
import { onFrame } from '../input/picture-frame';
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

/* Phase 3 (#39) — per-page margins + heights (device px) mirrored for
 * the non-reactive pointer path's header/footer zone gate, and the
 * active story ref for its already-in-this-story exemption. Margins
 * ride every `Painted` (real + synthetic), so the gate stays exact for
 * mixed-geometry sections without a mid-gesture worker round-trip. */
let latestPageMargins: { tops: number[]; bottoms: number[] } | null = null;
let latestPageHeights: number[] | null = null;
/* Issue #71 — per-page EFFECTIVE body extents (page-local device px).
 * Once a band spills past its margin the paginator pushes the body
 * edge, and the whole painted band must stay double-clickable — these
 * supersede the raw margins for the zone gate when present. */
let latestContentExtents: { tops: number[]; bottoms: number[] } | null = null;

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
 * Which margin band a PAGE-LOCAL device-px Y lands in on page `idx`,
 * or `null` for the content area / before the first paginated paint
 * (no gate — pre-paint clicks keep the legacy caret behaviour, the
 * same fallback-then-exact duality the selection overlays use).
 */
export function headerFooterZoneAt(
    pageIdx: number,
    localDeviceY: number,
): 'Header' | 'Footer' | null {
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
    if (localDeviceY >= 0 && localDeviceY < top) return 'Header';
    if (localDeviceY > footerStartY && localDeviceY <= height) return 'Footer';
    return null;
}

/* Issue #36 — same module-level-mirror pattern for the selection view:
 * the pointer path decides on right-click whether the press lands inside
 * the active selection (preserve it for the context menu) or outside
 * (move the caret, Word semantics) without threading the store through
 * `attachPointer`. Rects are CSS px, document-absolute. */
let latestSelectionView: { rects: Rect[]; kind: SelectionKind } = {
    rects: [],
    kind: { kind: 'LINEAR' },
};

/** Latest selection rects + kind from `SELECTION_CHANGED`, for the
 *  non-reactive pointer path. */
export function selectionViewForPointer(): { rects: Rect[]; kind: SelectionKind } {
    return latestSelectionView;
}

/* Issue #44 — inline-image geometry + selection. `imageRectsSig` holds
 * every image's CSS-px rect + resize address (refreshed after each paint
 * via GET_IMAGE_RECTS); `selectedImageSig` is the image the user clicked,
 * driving the resize-handle overlay. Both are module-level Solid signals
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
     *  picture tools change them. All zero for a drawing. */
    framing: Framing;
    widthEmu: number;
    heightEmu: number;
    /** Issue #69 — `true` for a floating (`<wp:anchor>`) image: the body
     *  drags to reposition it (`MOVE_IMAGE`); inline images only resize. */
    floating: boolean;
    /** Issue #69 — top-left of the float's reference frame, CSS px,
     *  document-absolute (same space as `rect`; 0,0 for inline images).
     *  A dragged rect converts back to frame-relative EMU offsets with the
     *  pure ratio `widthEmu / rect.w`, like the resize handles. */
    frameX: number;
    frameY: number;
    /** Issue #853 — the axis is aligned (left, centred, …), not placed at a
     *  distance: only a drag or a typed distance changes that. */
    alignedH: boolean;
    alignedV: boolean;
    /** Issue #82 — the floating image's text-wrap mode (`undefined` for
     *  an inline image); drives the image toolbar's wrap picker. */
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
    /** Issue #554 — the picture's paragraph runs right-to-left, so its
     *  visual left edge is the byte offset AFTER the sentinel. */
    rtl: boolean;
    /** Issue #896 — Word's horizontal line: a size and nothing else. */
    line: boolean;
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
     *  `GET_IMAGE_RECTS` reply has listed it yet (the object selection an
     *  `INSERT_IMAGE` leaves behind, until the paint's rect query answers):
     *  what the key path needs meanwhile. The first refresh that lists the
     *  picture drops it; one that does not drops the selection. */
    unlisted?: { rtl: boolean };
    /** Issue #789 — the picture is selected because it was just put in (a
     *  paste, the toolbar), not because the user selected it: a paste goes
     *  in behind it instead of replacing it (`pasteOver`). A click or Tab
     *  selects it for good (`selectImage` leaves this out). */
    inserted?: true;
}
const [imageRectsSig, setImageRectsSig] = createSignal<ImageRectCss[]>([]);
const [selectedImageSig, setSelectedImageSig] = createSignal<ImageAddr | null>(null);
/* Issue #506 — the caret overlay stays hidden while this is set: a key that
 * LEAVES the object selection posts the command that places the caret, and
 * until its reply lands the engine's caret is still the stale one the
 * object selection had replaced (the parked caret flashed there for a
 * frame). Released in the same task as that reply's caret update. */
const [caretHeldSig, setCaretHeldSig] = createSignal(false);
let caretHoldToken = 0;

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

/** The address of a listed picture. */
const addrOf = (im: ImageRectCss): ImageAddr => ({
    path: im.path,
    at: im.at,
    story: im.story,
    storyArea: im.storyArea,
    storyRid: im.storyRid,
});

/** The picture under a document-absolute CSS point that a click may select
 *  while the engine edits `active` (`pictureHittable`, issue #573: only
 *  the active story's drawings when a header / footer is edited, never a
 *  header / footer picture otherwise), if any. No side effect. Nested
 *  pictures are listed after their box's, so the innermost hit wins. `only`
 *  narrows the candidates further. */
export function imageAtPoint(
    cssX: number,
    cssY: number,
    active: ActiveStory | undefined,
    only: (im: ImageRectCss) => boolean = () => true,
): ImageRectCss | undefined {
    const hits = imageRectsSig().filter(
        (im) =>
            /* Issue #191 — on the turned picture itself: a press beside it, in
               its bounding box, belongs to the text. */
            onFrame(im.rect, im.rotationDeg, cssX, cssY) &&
            pictureHittable(im, active) &&
            only(im),
    );
    return hits[hits.length - 1];
}

/** Object-select `im` (resize handles, the caret hidden). */
export function selectImage(im: ImageRectCss): void {
    setSelectedImageSig(addrOf(im));
}

/** Select the image under a document-absolute CSS point, if any. Returns
 *  the picture when one was hit (and selected); `undefined` clears the
 *  selection. Called synchronously by the pointer path before it places a
 *  caret. Issue #506 — a body or text-box picture can be hit from the body
 *  or a text box; the pointer path enters the picture's story in the same
 *  click when it is not the active one. Issue #573 — while a header /
 *  footer is edited only its own pictures (`imageAtPoint`). */
export function selectImageByPoint(cssX: number, cssY: number): ImageRectCss | undefined {
    const hit = imageAtPoint(cssX, cssY, activeStoryForKeys());
    if (hit) {
        selectImage(hit);
        return hit;
    }
    setSelectedImageSig(null);
    return undefined;
}

/** What the key path needs of the selected picture (`input/image-keys.ts`
 *  `KeyedImage`). */
export type SelectedImageForKeys = Pick<
    ImageRectCss,
    'path' | 'at' | 'story' | 'storyRid' | 'storyArea' | 'rtl' | 'floating'
>;

/** Issue #863 — the selected picture or shape as the page shows it, for the
 *  tabs of the ribbon that are about it. */
export function selectedObject(): ImageRectCss | undefined {
    const sel = selectedImageSig();
    return sel ? imageRectsSig().find((r) => sameImageAddr(r, sel)) : undefined;
}

/** Issue #554 — the selected picture's current rect, for the non-reactive
 *  key path (`undefined` when nothing is selected or the engine no longer
 *  lists it). Issue #506 — a picture selected by its own insert answers
 *  from its address until the rect query lists it, so a key typed in that
 *  window still resolves against the picture. */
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
            rtl: sel.unlisted.rtl,
            floating: false,
        };
    }
    return undefined;
}

/** Issue #866 — the selected picture's place in the text, while the engine
 *  edits the story the picture is in. */
export function selectedPictureRange(): LogicalRange | undefined {
    const img = selectedImageForKeys();
    if (!img || !storyMatches(img, editingStoryForKeys())) return undefined;
    const at = (offset: number): LogicalPos => ({ path: img.path, offset });
    return { start: at(img.at), end: at(img.at + SENTINEL_LEN) };
}

/** Issue #789 — whether the selected picture is selected only because it was
 *  just put in (`ImageAddr.inserted`). */
export const pictureJustInserted = (): boolean => selectedImageSig()?.inserted === true;

/** Issue #789 — whether `range` covers exactly the picture's sentinel. */
export const coversPicture = (range: LogicalRange, im: Pick<ImageAddr, 'path' | 'at'>): boolean =>
    range.start.offset === im.at &&
    range.end.offset === im.at + SENTINEL_LEN &&
    samePath(range.start.path, im.path) &&
    samePath(range.end.path, im.path);

/** Clear any selected-image state (e.g. on a caret-placing click). */
export function clearSelectedImage(): void {
    setSelectedImageSig(null);
}

/** Issue #506 — leave the object selection. With `settled` (the reply to
 *  the command that places the caret, posted by the key that left it) the
 *  caret overlay stays hidden until that reply lands, instead of flashing
 *  the stale engine caret for a frame; the release runs in the same task
 *  as the reply's caret update. Without it the caret shows at once (the
 *  engine caret is where the next command acts). */
export function leaveImageSelection(settled?: Promise<unknown>): void {
    batch(() => {
        if (settled) {
            const token = ++caretHoldToken;
            setCaretHeldSig(true);
            const release = (): void => {
                if (token === caretHoldToken) setCaretHeldSig(false);
            };
            settled.then(release, release);
        }
        setSelectedImageSig(null);
    });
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
 *  outside the box's frame, or on a body picture under a box), the
 *  selected picture of that story cannot stay selected: only the active
 *  story's pictures are selectable. */
export function noteStoryEntry(target: ActiveStory | undefined, settled: Promise<unknown>): void {
    const token = ++storyEntryToken;
    pendingStoryEntry = { target, token };
    const done = (): void => {
        if (pendingStoryEntry?.token !== token) return;
        pendingStoryEntry = null;
        const sel = selectedImageForKeys();
        if (sel && !storyMatches(sel, editingStoryForKeys())) setSelectedImageSig(null);
    };
    settled.then(done, done);
}

/** The last broadcast editing story as `ActiveStory`. */
function editingStoryForKeys(): ActiveStory | undefined {
    const s = editingStorySig();
    return s && { area: s.area, rid: s.rid };
}

/** Issue #506 — the story the engine's caret is in for the next command
 *  (`input/image-keys.ts` `ActiveStory`): a pending story entry, else the
 *  last broadcast editing story (`undefined` = the body). */
export function activeStoryForKeys(): ActiveStory | undefined {
    return pendingStoryEntry ? pendingStoryEntry.target : editingStoryForKeys();
}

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
    const [caretLogical, setCaretLogical] = createSignal<LogicalPos | null>(null);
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
    /* Mirror of every table in the document — extracted from the a11y
       delta stream so the Table panel can list/target tables by
       BlockPath::top(block_index). The current paragraph-flat
       LogicalPos can't address a cell, so PR 3b targets tables by
       block index rather than by caret position. */
    const [tables, setTables] = createSignal<A11yTable[]>([]);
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
    const [pageGeometry, setPageGeometry] = createSignal<PageGeometry | null>(null);
    /* Phase 3 (#39) — reactive per-page margins (device px) for the
       StoryModeOverlay's dim + band-outline geometry. */
    const [marginGeometry, setMarginGeometry] = createSignal<{
        tops: number[];
        bottoms: number[];
    } | null>(null);
    /* Issue #505 — reactive twin of `latestContentExtents` (page-local
       device px of each page's EFFECTIVE body top / bottom edge: the
       margins pushed inward by a band that overflows them). The story
       overlay outlines the band the zone gate tests against, so the
       band you double-click, the band that lights up and the band the
       entry caret sits in are one region. */
    const [contentGeometry, setContentGeometry] = createSignal<{
        tops: number[];
        bottoms: number[];
    } | null>(null);
    let nodes: A11yNode[] = [];
    let announced = false;

    const recomputeTables = (): void => {
        const out: A11yTable[] = [];
        for (const n of nodes) if (n.kind === 'TABLE') out.push(n);
        setTables(out);
    };

    /** `PAINTED.image_count`: every picture of the body and its text boxes
     *  (and of the header, footer or note being edited), laid out or not. */
    let imageCount = 0;
    /* Issue #44 — query image geometry and mirror it (device px → CSS
       px) into the module-level signal the overlay + pointer path read.
       If the currently-selected image vanished (deleted / undo), drop the
       selection so stale handles never linger. */
    const refreshImageRects = async (): Promise<void> => {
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
                widthEmu: im.width_emu,
                heightEmu: im.height_emu,
                floating: im.floating,
                frameX: im.frame_x / dpr,
                frameY: im.frame_y / dpr,
                alignedH: im.aligned_h ?? false,
                alignedV: im.aligned_v ?? false,
                wrap: im.wrap,
                story: im.story ?? [],
                storyRid: im.story_rid ?? '',
                storyArea: im.story_area,
                rtl: im.rtl ?? false,
                line: im.line ?? false,
            }));
            batch(() => {
                setImageRectsSig(rects);
                reselectUndonePicture(rects);
                const sel = selectedImageSig();
                const listed = sel && rects.find((r) => sameImageAddr(r, sel));
                if (sel && !listed) {
                    setSelectedImageSig(null);
                } else if (listed && sel?.unlisted) {
                    /* Issue #506 — the inserted picture is listed now. */
                    setSelectedImageSig({ ...addrOf(listed), inserted: true });
                }
            });
        } catch (e) {
            console.error('refreshImageRects failed', e);
        }
    };

    /* Issue #789 — Ctrl+Z after a paste over a picture (or its cut): the
       engine restores the selection the step replaced, which is exactly the
       picture's sentinel, and Word shows the picture selected. It is matched
       against the first picture list after the undo - never guessed from the
       range alone - and only while nothing else is on its way to the engine
       (a key pressed meanwhile acts on the restored text selection). */
    let undone = false;
    client.onCommandReply((cmd, evt) => {
        if (evt.type === 'SELECTION_CHANGED') undone = cmd.type === 'UNDO';
    });
    const reselectUndonePicture = (rects: ImageRectCss[]): void => {
        if (!undone) return;
        undone = false;
        if (selectedImageSig() || client.writesInFlight > 0) return;
        const range = selection().range;
        const active = editingStoryForKeys();
        const back = rects.find((r) => coversPicture(range, r) && storyMatches(r, active));
        if (back) selectImage(back);
    };

    /** Issue #789 — Tab / Shift+Tab with a picture selected: select the next /
     *  previous picture of its story (`adjacentPicture`), then `onSelected`
     *  (bring it into view). None: the selection stays. The engine lists the
     *  pictures of the laid-out pages only, so on the way down the layout
     *  grows - doubling, a handful of rounds at most - while the document
     *  holds pictures that are not listed yet. */
    const stepSelectedImage = async (forward: boolean, onSelected: () => void): Promise<void> => {
        const from = selectedImageForKeys();
        if (!from) return;
        let next = adjacentPicture(imageRectsSig(), from, forward);
        while (
            !next &&
            forward &&
            storyOfImage(from) === undefined &&
            !isFullLayout() &&
            imageRectsSig().length < imageCount
        ) {
            const laidOut = documentHeight();
            await client.dispatch({ type: 'EXPAND_LAYOUT', target_y: (2 * laidOut) / paintScale() });
            await refreshImageRects();
            /* Another key or a click came first: it wins. */
            const sel = selectedImageSig();
            if (!sel || !sameImageAddr(sel, from)) return;
            next = adjacentPicture(imageRectsSig(), from, forward);
            if (documentHeight() <= laidOut) break;
        }
        if (!next) return;
        selectImage(next);
        onSelected();
    };

    /* Issue #506 — after inserting a picture, the picture is object-selected
       (clean-room memo `onlyoffice-cursor-memo.md` §9), exactly as if it had
       been clicked: handles, no caret. The command names no place (it goes to
       the engine's caret, in the story being edited, issues #964 / #897), so
       the picture's is read off the REPLY, which leaves the caret right behind
       it (of several, behind the last); an address that names no
       picture is dropped by the first rect refresh that does not list it.
       Runs before the reply fans out, so the caret the reply moves is never
       drawn behind the new picture. */
    client.onCommandReply((cmd, evt) => {
        if (cmd.type !== 'INSERT_IMAGE' || evt.type !== 'SELECTION_CHANGED') return;
        const behind = evt.range.end;
        const at = cmd.at ?? { path: behind.path, offset: behind.offset - SENTINEL_LEN };
        setSelectedImageSig({
            path: at.path,
            at: at.offset,
            story: [],
            storyArea: evt.editing_story?.area,
            storyRid: evt.editing_story?.rid,
            unlisted: { rtl: evt.paragraph_direction === 'Rtl' },
            inserted: true,
        });
    });

    /* Issue #845 — a match, a page, a comment the user went to is selected,
       not the picture that was; before the reply fans out, so its caret and
       rects are drawn. */
    client.onCommandReply((cmd, evt) => {
        const picture = selectedImageSig();
        if (picture && leavesPicture(cmd, evt, picture, selection().range)) clearSelectedImage();
    });

    client.onCommandReply((cmd, evt) => {
        verticalMoveReply =
            cmd.type === 'MOVE_CARET' &&
            evt.type === 'SELECTION_CHANGED' &&
            isVerticalMove(cmd.direction);
    });

    client.subscribe((ev: Event) => {
        if (ev.type === 'SELECTION_CHANGED') {
            /* Issue #280 — the zoom rides this very event; adopt it BEFORE
               converting its rects so they use the ratio they were
               produced at. */
            if (ev.zoom !== undefined) setEngineZoomSig(ev.zoom);
            const dpr = deviceRatio();
            const cssRects = ev.rects.map((r) => toCssRect(r, dpr));
            latestSelectionView = { rects: cssRects, kind: ev.selection_kind };
            const caretRect = toCssRect(ev.caret, dpr);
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
                    overlayHidden: caretHeldSig() || selectedImageSig() !== null,
                    storyChanged,
                }),
            );
            verticalMoveReply = false;
            setCaretLogical(ev.range.end);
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
            setEditingStorySig(ev.editing_story);
            setFieldCodeViewSig(ev.field_code_view);
            /* Issue #853 — the pictures of a header, footer or note are listed
               while it is edited, and a click into a note paints nothing. */
            if (storyChanged) void refreshImageRects();
        } else if (ev.type === 'COMPOSITION_UPDATED') {
            /* Issue #571 (clean-room cursor memo §10) — a composition over
               a selection REPLACES it: the engine's preview no longer shows
               the selected text, so its highlight goes and the caret sits
               where the composition starts. The logical range stays (an
               empty or cancelled commit restores the selection); the
               SELECTION_CHANGED that ends the composition redraws both. */
            if (ev.replaces && ev.caret) {
                const css = toCssRect(ev.caret, deviceRatio());
                latestSelectionView = { rects: [], kind: latestSelectionView.kind };
                setCaret(css);
                /* Issue #559 — the overlays draw through the ONE frame
                   scheduler, like every other caret move. */
                caretFrame.push(
                    css,
                    applyCaretAtOnce({
                        vertical: false,
                        overlayHidden: caretHeldSig() || selectedImageSig() !== null,
                        storyChanged: false,
                    }),
                );
                setSelection({ range: selection().range, rects: [] });
            }
        } else if (ev.type === 'ZOOM_PENDING') {
            /* Issue #239/#280 — a zoom queued before the first paint: the
               boot paint will already be at this zoom. */
            setEngineZoomSig(ev.zoom);
        } else if (ev.type === 'RECOVERED') {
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
            /* Mirror the patch stream into the local `nodes` array so the
               Table panel sees the same view the reconciler renders. */
            for (const patch of ev.patches) {
                if (patch.type === 'REPLACE') {
                    nodes = [...patch.tree.nodes];
                } else if (patch.type === 'UPDATE') {
                    nodes[patch.index] = patch.node;
                } else if (patch.type === 'INSERT') {
                    nodes.splice(patch.index, 0, patch.node);
                } else if (patch.type === 'REMOVE') {
                    nodes.splice(patch.index, 1);
                }
                /* `RELABEL` (issue #758) moves no node and names paragraphs
                   only: nothing here reads their list markers. */
            }
            recomputeTables();
            /* The first delta from a fresh engine is a single REPLACE; use its
               node count for the one-time "document loaded" announcement. */
            if (!announced) {
                announced = true;
                const first = ev.patches[0];
                const n = first && first.type === 'REPLACE' ? first.tree.nodes.length : 0;
                setAnnouncement(`Document loaded — ${n} block${n === 1 ? '' : 's'}.`);
            }
        } else if (ev.type === 'ANNOUNCEMENT') {
            /* Sprint 10 — engine-side announcement (priority + message
               computed by the engine; the UI just routes to the right
               aria-live region). Re-emit on every event so a duplicate
               message still narrates (the screen reader otherwise
               skips identical successive content). */
            if (ev.priority === 'Assertive') {
                setAssertiveAnnouncement('');
                queueMicrotask(() => setAssertiveAnnouncement(ev.message));
            } else {
                setAnnouncement('');
                queueMicrotask(() => setAnnouncement(ev.message));
            }
        } else if (ev.type === 'ERROR' && !isShownByItsControl(ev)) {
            /* Sprint 10 — errors interrupt; the engine doesn't emit an
               explicit Assertive announcement for these (Event::Error
               is the primary reply, not a broadcast), so we synthesise
               one client-side. A control that shows the refusal itself (the
               page box, a print) announces it in its own words. */
            setAssertiveAnnouncement('');
            queueMicrotask(() => setAssertiveAnnouncement(`Error: ${ev.message}`));
        }
    });

    return {
        caret,
        /** Issue #559 - the caret rect the overlays draw (coalesced to one
         *  update per frame; vertical moves apply at once). */
        overlayCaret,
        caretLogical,
        selection,
        attrsAtCaret,
        attrsMixed,
        undoState,
        paragraphAlignment,
        baseDirection,
        paragraphDirection,
        announcement,
        assertiveAnnouncement,
        uiError,
        setUiError,
        tables,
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
        setSelectedImage: setSelectedImageSig,
        refreshImageRects,
        stepSelectedImage,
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
