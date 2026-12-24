/**
 * Ruler — horizontal page ruler for indentation + tab stops.
 *
 * Sprint 11 (#13). Reads the active section's geometry through
 * `createEditorState().sectionGeometry()`. The 0-mark stands at the
 * leading edge of the text area the caret is in (`caret_area`, issue
 * #1142): the column, the table cell, the note or the text box; without
 * one at that of the section.
 * Falls back to A4 + 1-inch margins when the engine has not emitted
 * geometry yet (fresh, empty document).
 *
 * **Layout sync (Sprint 15).** The ruler row spans the full shell
 * width, but the strip, as wide as the paper of the caret's section,
 * is centred on the *measured* middle of the page cards
 * (`measurePage()` + a ResizeObserver / scroll listener): the cards are
 * centred on each other, so it stands over a page of any paper (issue
 * #1140). That inherits the viewport's centering, scrollbar gutter, and
 * live horizontal scroll, so the 0-mark always sits over the paper's
 * leading edge — like Word / Google Docs. Every `getBoundingClientRect`
 * runs after `onMount` behind a null guard, so the component never
 * measures an unmounted node.
 *
 * **Indent read-back (Sprint 15).** The active paragraph's `<w:ind>`
 * rides on `SELECTION_CHANGED` as `state.paragraphIndent()`. The
 * handles jump to those values when the caret moves, and a drag of one
 * handle preserves the other two (no more zero-clobber).
 *
 * Drag discipline:
 *  - First-line handle (▽) edits `Paragraph.props.indent.first_line`
 *    (positive) or `hanging` (negative).
 *  - Left-margin handle (△) edits `Paragraph.props.indent.start`.
 *  - Tab-stop markers (`L` triangle) — click on an empty ruler slot
 *    adds a Left tab; click on an existing marker cycles
 *    `Left → Center → Right → Decimal → removed`; drag to move;
 *    drag below the ruler-strip to remove.
 *
 * **Bridge discipline (load-bearing).** All drag motion updates a
 * pure local Solid signal — NEVER a `cmd.*` dispatch. We commit
 * exactly once, on `pointerup`. The engine receives one
 * `Command::SetParagraphIndent` / `Command::SetTabStops` per gesture,
 * which the undo stack records as a single entry.
 *
 * **RTL.** When `paragraphDirection() === 'Rtl'`, the leading edge is
 * the right side of the content area, so handles + tick math flip
 * horizontally (Word's ruler does the same).
 */
import {
    createEffect,
    createMemo,
    createSignal,
    onCleanup,
    onMount,
    Show,
    For,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type BridgeTabKind,
    type BridgeTabLeader,
    type BridgeTabStop,
} from '@nge/core';
import { focusEditorInput } from './focus';
import { interfaceLanguage, t } from './language';
import { isEvenPage, textLeftOn } from './pageSide';
import { protectionGate } from './protectionGate';
import './Ruler.css';

const PT_PER_INCH = 72;
const PX_PER_PT = 96 / 72; /* CSS px per layout pt (1 in = 96 px / 72 pt). */
const MAJOR_PER_INCH = 1;
const MINOR_PER_INCH = 8; /* 0.125-inch tick spacing. */

interface DragState {
    kind: 'first-line' | 'left-indent' | 'end-indent' | 'tab-move' | 'tab-add';
    /** Tab-stop index in the local copy, when kind is `tab-move`. */
    tabIndex?: number;
    /** Where the pointer took hold of it, client px. */
    fromX: number;
    /** Live position in pt relative to content-area leading edge. */
    livePt: number;
    /** Whether the drag is below the ruler strip — triggers remove on release. */
    discard: boolean;
    /** It went further than a hand slips in a click. */
    moved?: boolean;
}

const HANDLE_HIT_PX = 14;
/** A press that moved less is a click. */
const SLIP_PX = 4;

/* Cycle order for tab kinds when clicking an existing marker. */
const TAB_CYCLE: BridgeTabKind[] = ['Left', 'Center', 'Right', 'Decimal', 'Bar'];

function nextKind(k: BridgeTabKind): BridgeTabKind {
    const i = TAB_CYCLE.indexOf(k);
    /* Beyond `Bar` (a vertical line, issue #880) wraps to `Left`; `Clear`
    comes from a document and is not part of the UI cycle. */
    return TAB_CYCLE[(i + 1) % TAB_CYCLE.length] ?? 'Left';
}

function tabLabel(k: BridgeTabKind): string {
    switch (k) {
        case 'Left':
            return 'L';
        case 'Center':
            return 'C';
        case 'Right':
            return 'R';
        case 'Decimal':
            return 'D';
        case 'Clear':
            return '–';
        case 'Bar':
            return '|';
        default:
            return 'L';
    }
}

/* Human-readable tab-stop name for the marker tooltip. */
function tabKindName(k: BridgeTabKind): string {
    switch (k) {
        case 'Left':
            return 'Left';
        case 'Center':
            return 'Center';
        case 'Right':
            return 'Right';
        case 'Decimal':
            return 'Decimal';
        case 'Bar':
            return 'Bar';
        default:
            return 'Left';
    }
}

/**
 * Issue #145 — human-readable leader name for the marker tooltip, so a
 * TOC entry's dot leader is visible in the Ruler (not just silently
 * preserved). `undefined` / `'None'` renders nothing — most tab stops
 * carry no leader.
 */
function leaderName(l: BridgeTabLeader | undefined): string | null {
    switch (l) {
        case 'Dot':
            return t('dot leader');
        case 'Hyphen':
            return t('hyphen leader');
        case 'Underscore':
            return t('underscore leader');
        case 'Heavy':
            return t('heavy leader');
        case 'MiddleDot':
            return t('middle-dot leader');
        default:
            return null;
    }
}

export interface RulerProps {
    /**
     * Optional explicit unit toggle. Defaults to `in` (inches) — the
     * Word default. Units affect only label rendering; engine commits
     * always use pt.
     */
    unit?: 'in' | 'pt';
}

/* A4-portrait fallback in pt (matches `engine::PageGeometry::a4`). */
const A4_FALLBACK = {
    width_pt: 595.3,
    margin_left_pt: 72,
    margin_right_pt: 72,
};

/** A mark: px from the page's left edge, and its number when it has one. */
interface Tick {
    x: number;
    major: boolean;
    label: string;
}

/** The engine tells the page's measures with every key: only a list that looks
 *  different is a new one, or each key would build all marks anew. */
const sameTicks = (a: Tick[], b: Tick[]): boolean =>
    a.length === b.length &&
    a.every((tick, i) => tick.x === b[i]!.x && tick.label === b[i]!.label);

export const Ruler: Component<RulerProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #449 - indents and tab stops are refused by every protection
       mode: the strip and its handles stop answering the pointer (and
       say why) instead of letting a drag end in a refusal toast. */
    const gate = protectionGate(state, 'setParagraphIndent', 'setTabStops');
    const [drag, setDrag] = createSignal<DragState | null>(null);
    /* Local copy of tab stops the user is editing this gesture — bound
     * to the engine's authoritative list on every SELECTION_CHANGED
     * but mutated locally during a drag for instant visual feedback.
     * Committed back via `cmd.setTabStops` on drag release. */
    const [localStops, setLocalStops] = createSignal<BridgeTabStop[] | null>(null);
    /* Ref to the ruler strip — bound by the JSX `ref={stripEl}` attribute.
     * Used by the window-level pointermove handler, which sees
     * `e.currentTarget === window` (no `.getBoundingClientRect`); reading
     * the strip directly via this ref is the only safe path. */
    let stripEl: HTMLDivElement | undefined;
    /* Ref to the ruler root — the measurement frame the strip is pinned
     * inside. `getBoundingClientRect` on either ref is ONLY ever called
     * after `onMount` (and re-guarded with a null check), so the
     * component never measures an unmounted node (failure #2). */
    let rulerEl: HTMLDivElement | undefined;

    /* Sprint 15 (#13) — measured middle of the page cards, expressed in
     * CSS px RELATIVE TO the ruler root. The strip is centred on this so
     * the 0-mark sits exactly over the paper's left edge, inheriting the
     * viewport's centering, scrollbar gutter, and live horizontal scroll
     * for free (failure #1 — alignment). `null` until the first
     * measurement lands; the strip then falls back to the left edge for
     * the single boot frame. */
    const [pagesMiddlePx, setPagesMiddlePx] = createSignal<number | null>(null);

    /* Re-measure the paper relative to the ruler. Guarded end-to-end:
     * bails if either node is missing (pre-mount, crash remount) or the
     * page has no layout box yet (width 0 before first paint). */
    const measurePage = () => {
        if (!rulerEl) return;
        const page = document.querySelector<HTMLElement>(
            '.editor-page[data-page-index="0"]',
        );
        if (!page) return;
        const pageRect = page.getBoundingClientRect();
        if (pageRect.width <= 0) return;
        const rulerRect = rulerEl.getBoundingClientRect();
        setPagesMiddlePx(pageRect.left + pageRect.width / 2 - rulerRect.left);
    };

    /* Wire the measurement to every input that can move the paper:
     * window resize + rail/toolbar reflow (ResizeObserver on the ruler
     * itself), viewport resize, and live scroll. All teardown is
     * registered through onCleanup so a crash remount leaves no dangling
     * listeners. The scroll listener is `passive` — the ruler never
     * cancels the scroll, it only follows it. */
    onMount(() => {
        const viewport = document.querySelector<HTMLElement>('.editor-viewport');

        /* Initial measure now, plus one on the next frame in case the
         * page card has not taken its final centered position yet (fonts,
         * scrollbar appearing on first paint). */
        measurePage();
        const raf = requestAnimationFrame(measurePage);
        onCleanup(() => cancelAnimationFrame(raf));

        const onScroll = () => measurePage();
        viewport?.addEventListener('scroll', onScroll, { passive: true });
        onCleanup(() => viewport?.removeEventListener('scroll', onScroll));

        if (typeof ResizeObserver !== 'undefined') {
            const ro = new ResizeObserver(() => measurePage());
            if (rulerEl) ro.observe(rulerEl);
            if (viewport) ro.observe(viewport);
            /* Issue #280 — the page card itself resizes with the zoom.
             * Issue #1140 — and a wider page moves the others. */
            const page0 = document.querySelector<HTMLElement>(
                '.editor-page[data-page-index="0"]',
            );
            if (page0) ro.observe(page0);
            if (page0?.parentElement) ro.observe(page0.parentElement);
            onCleanup(() => ro.disconnect());
        }

        /* Window resize re-centres the page even when neither observed box
         * changes size (e.g. devtools dock toggling the inner width). */
        window.addEventListener('resize', onScroll);
        onCleanup(() => window.removeEventListener('resize', onScroll));
    });

    /* Issue #280 — a zoom resizes the page card (and so re-centres it in
     * the desk) without resizing the ruler or the viewport; re-measure on
     * the frame after the engine's zoom lands, once the card's new CSS
     * size has been laid out. The page-card ResizeObserver above covers
     * the later geometry `PAINTED`; this covers the reply itself.
     * Issue #454 — a pane that changes sides with the language moves the page
     * and resizes nothing. */
    createEffect(() => {
        void state.zoom();
        void interfaceLanguage();
        const raf = requestAnimationFrame(measurePage);
        onCleanup(() => cancelAnimationFrame(raf));
    });

    const geom = () => state.sectionGeometry();
    /* Issue #611 — the number of the document's first page. Only the caret's
     * section is reported; a document opens with the caret in the first one. */
    const firstNumber = createMemo<number>((known) => {
        const g = geom();
        return g?.section_index === 0 ? (g.page_number_start ?? 1) : known;
    }, 1);
    const onEvenSide = createMemo(
        () =>
            geom()?.mirror_margins === true && isEvenPage(state.caretPage() ?? 1, firstNumber()),
    );
    const isRtl = () => state.paragraphDirection() === 'Rtl';
    /* Story editing v2 (#72) lifted the engine's story-mode gate for
     * `Command::SetParagraphIndent` / `Command::SetTabStops`. */

    /* Direction-aware marker tooltips. The handles edit LOGICAL indents
     * (`<w:start>` / `<w:firstLine>`), so the label names the logical
     * property and the physical edge it currently sits on — the start
     * handle is on the RIGHT for an RTL paragraph. */
    const firstLineLabel = () => t('First-line indent');
    const startIndentLabel = () =>
        t(isRtl() ? 'Start indent (leading — right edge)' : 'Left (start) indent');
    const endIndentLabel = () => t('End indent (trailing edge)');

    /** Content-area width in pt: the engine's text area, which a binding
     * gutter (`<w:pgMar w:gutter>`, issue #610) makes narrower than the page
     * less its margins. */
    const contentWidthPt = () => {
        const g = geom();
        if (!g) return A4_FALLBACK.width_pt - A4_FALLBACK.margin_left_pt - A4_FALLBACK.margin_right_pt;
        if (g.caret_area) return g.caret_area.width_pt;
        return g.text_width_pt ?? g.width_pt - g.margin_left_pt - g.margin_right_pt;
    };

    /** LOGICAL leading margin width in pt (the margin on the *leading* side:
     * physical-left for LTR, physical-right for RTL). Bounds the outdent
     * drag on the leading side. */
    const leadingMarginPt = () => (isRtl() ? physRightMarginPt() : physLeftMarginPt());

    /** LOGICAL trailing margin width in pt (physical-right for LTR,
     * physical-left for RTL). Bounds the outdent drag on the trailing side. */
    const trailingMarginPt = () => (isRtl() ? physLeftMarginPt() : physRightMarginPt());

    /* ---- PHYSICAL geometry (px-from-page-left) ---------------------- *
     * Bug C — pixel parity. The strip is pinned to the page card's physical
     * left edge (device x = 0), so every px coordinate must be measured from
     * there. The physical margins are direction-INVARIANT: the text area's
     * left edge is always `text_left_pt` from the page's (margin + gutter),
     * and what is left beside it is the physical right margin. Only the
     * *logical→physical* mapping uses direction. The pre-fix
     * code anchored RTL on the logical `margin_right`, which silently drifted
     * by `(margin_right − margin_left)` whenever the page margins were
     * asymmetric. */
    const physLeftMarginPt = () => {
        const g = geom();
        /* It is on the page the caret is on, mirrored or not. */
        if (g?.caret_area) return g.caret_area.left_pt;
        const left = g?.text_left_pt ?? g?.margin_left_pt ?? A4_FALLBACK.margin_left_pt;
        return textLeftOn(onEvenSide(), totalWidthPt(), left, contentWidthPt());
    };
    const physRightMarginPt = () => totalWidthPt() - physLeftMarginPt() - contentWidthPt();

    /** Physical px-from-page-left (in pt) of the content area's LEADING edge:
     * the physical-left margin for LTR; the content's physical-right edge
     * (`margin_left + contentWidth`) for RTL. */
    const leadingEdgePhysPt = () =>
        isRtl() ? physLeftMarginPt() + contentWidthPt() : physLeftMarginPt();

    const totalWidthPt = () => {
        const g = geom();
        return g?.width_pt ?? A4_FALLBACK.width_pt;
    };

    /** Issue #280 — CSS px per pt at the ENGINE's zoom: the page card now
     * grows with the zoom, so the ruler's scale must follow it or the
     * marks drift off the paper at anything but 100 %. */
    const pxPerPt = () => PX_PER_PT * state.zoom();

    /** pt → CSS px (for absolute positioning inside the ruler). */
    const ptToPx = (pt: number) => pt * pxPerPt();

    /** Map a pointer client-x to a LOGICAL pt offset from the 0-mark (the
     * content-area leading edge). The pointer's physical distance from the
     * page-left (`rect.left` is the strip = page card left) converts to a
     * logical offset via the leading-edge physical anchor; RTL flips the
     * axis. */
    const clientXToContentPt = (clientX: number, rect: DOMRect): number => {
        const physPt = (clientX - rect.left) / pxPerPt();
        const raw = isRtl()
            ? leadingEdgePhysPt() - physPt
            : physPt - leadingEdgePhysPt();
        /* Bug B — margin-aware bounds. A marker MAY be dragged into the grey
         * page margins (negative indent / outdent), but never off the
         * physical page: clamp to [−leadingMargin, contentWidth +
         * trailingMargin] so the leading edge stops at the page edge on its
         * side and the trailing edge at the page edge on the other. */
        const lo = -leadingMarginPt();
        const hi = contentWidthPt() + trailingMarginPt();
        return Math.max(lo, Math.min(hi, raw));
    };

    /** CSS `left` (px, from the strip = page-left) for a LOGICAL content-pt
     * offset measured from the leading edge. Maps through the physical
     * leading-edge anchor so it is pixel-exact for any margin configuration
     * and direction (Bug C). RTL grows leftward from the right edge. */
    const contentPtToLeftPx = (contentPt: number): number => {
        const physPt = isRtl()
            ? leadingEdgePhysPt() - contentPt
            : leadingEdgePhysPt() + contentPt;
        return ptToPx(physPt);
    };

    /* ---- pointer drag plumbing ------------------------------------- */

    const onPointerMove = (e: PointerEvent) => {
        const d = drag();
        if (!d) return;
        /* `e.currentTarget` is `window` for the window-level listener and
         * has no `.getBoundingClientRect`. Read the strip via the bound
         * ref instead; guard in case Solid disposed the node mid-drag. */
        if (!stripEl) return;
        const rect = stripEl.getBoundingClientRect();
        const pt = clientXToContentPt(e.clientX, rect);
        /* Discard when the pointer leaves the ruler strip vertically by
         * more than a tolerance, EITHER above or below — Word's "drag a tab
         * stop off the ruler to remove it" behaviour. */
        const discard =
            e.clientY > rect.bottom + HANDLE_HIT_PX ||
            e.clientY < rect.top - HANDLE_HIT_PX;
        const moved = d.moved || Math.abs(e.clientX - d.fromX) > SLIP_PX;
        setDrag({ ...d, livePt: pt, discard, moved });
        if (d.kind === 'tab-move' && d.tabIndex !== undefined) {
            const stops = localStops();
            if (stops) {
                const next = stops.slice();
                const existing = next[d.tabIndex];
                if (existing) {
                    next[d.tabIndex] = { ...existing, position_pt: pt };
                }
                setLocalStops(next);
            }
        }
    };

    const commitDrag = () => {
        const d = drag();
        if (!d) return;
        setDrag(null);
        const range = state.selection();
        if (!range) return;
        /* A click on a handle takes hold of it and lets it go. */
        if (d.kind !== 'tab-add' && d.kind !== 'tab-move' && !d.moved) return;
        switch (d.kind) {
            case 'first-line': {
                /* The pointer stands in the text area; a first line indents
                 * from the paragraph's own edge. Left of it: hanging. */
                void cmd.setParagraphIndent({ firstLinePt: d.livePt - currentStartPt() });
                break;
            }
            case 'left-indent': {
                void cmd.setParagraphIndent({ startPt: d.livePt });
                break;
            }
            case 'end-indent': {
                /* `d.livePt` is the pointer's content-pt measured from the
                 * LEADING edge; the end indent is the inset from the
                 * TRAILING edge, so `end = contentWidth - livePt`. May be
                 * negative — a trailing-edge outdent into the grey margin
                 * (Bug B); `d.livePt` is already clamped to the page edge. */
                void cmd.setParagraphIndent({ endPt: contentWidthPt() - d.livePt });
                break;
            }
            case 'tab-add': {
                const stops = (localStops() ?? state.tabStops()).slice();
                /* A brand-new stop has nothing to inherit; `leader:
                 * undefined` is the wire's "no leader" — not "keep
                 * whatever was there," since there is no prior entry
                 * at this index (issue #145). */
                stops.push({ position_pt: d.livePt, kind: 'Left', leader: undefined });
                stops.sort((a, b) => a.position_pt - b.position_pt);
                void cmd.setTabStops(stops);
                setLocalStops(null);
                break;
            }
            case 'tab-move': {
                if (d.tabIndex === undefined) return;
                const stops = (localStops() ?? state.tabStops()).slice();
                if (d.discard) {
                    stops.splice(d.tabIndex, 1);
                } else {
                    const existing = stops[d.tabIndex];
                    if (existing) {
                        stops[d.tabIndex] = { ...existing, position_pt: d.livePt };
                    }
                }
                stops.sort((a, b) => a.position_pt - b.position_pt);
                void cmd.setTabStops(stops);
                setLocalStops(null);
                break;
            }
        }
    };

    /* The drag state retains its handle identity until pointerup; we
     * attach window listeners so a drag that leaves the ruler still
     * tracks. Cleaned up in onCleanup. */
    const onWindowMove = (e: PointerEvent) => onPointerMove(e);
    const onWindowUp = () => commitDrag();
    window.addEventListener('pointermove', onWindowMove);
    window.addEventListener('pointerup', onWindowUp);
    onCleanup(() => {
        window.removeEventListener('pointermove', onWindowMove);
        window.removeEventListener('pointerup', onWindowUp);
    });

    /* ---- indent value accessors (in pt) ---------------------------- */

    /* Sprint 15 (#13) — read-back of the active paragraph's `<w:ind>`,
     * surfaced on every `SELECTION_CHANGED` via
     * `state.paragraphIndent()`. This is what makes the handles JUMP to
     * a paragraph's real indent when the caret lands there (failure #3),
     * and what lets a drag of one handle PRESERVE the others instead of
     * zeroing them — `commitDrag` reads the two it isn't editing from
     * here. `first_line_pt` is SIGNED + relative to `start` (positive →
     * first-line, negative → hanging), matching the engine. */
    const currentStartPt = () => state.paragraphIndent().start_pt;
    const currentEndPt = () => state.paragraphIndent().end_pt;
    const currentFirstLinePt = () => state.paragraphIndent().first_line_pt;

    /* ---- tab-stop accessors ---------------------------------------- */

    const effectiveStops = createMemo<BridgeTabStop[]>(() => localStops() ?? state.tabStops());

    /* ---- click handlers -------------------------------------------- */

    const onStripPointerDown = (e: PointerEvent) => {
        if (e.button !== 0 || gate.locked()) return;
        const target = e.target as HTMLElement;
        /* Clicks on a handle / marker have their own onpointerdown. */
        if (target.closest('.nge-ruler__handle, .nge-ruler__tab')) return;
        /* Prefer the bound ref; fall back to `currentTarget` so the
         * listener still works if it ever moves off the strip. */
        const strip = stripEl ?? (e.currentTarget as HTMLElement | null);
        if (!strip) return;
        const rect = strip.getBoundingClientRect();
        const pt = clientXToContentPt(e.clientX, rect);
        /* Outside content area = no-op. */
        if (pt < 0 || pt > contentWidthPt()) return;
        setDrag({ kind: 'tab-add', fromX: e.clientX, livePt: pt, discard: false });
    };

    const onHandlePointerDown = (
        e: PointerEvent,
        kind: 'first-line' | 'left-indent' | 'end-indent',
    ) => {
        e.stopPropagation();
        e.preventDefault();
        if (gate.locked()) return;
        /* Seed `livePt` at the marker's CURRENT content-pt (not 0) so the
         * handle does not snap to the leading edge on grab. The first
         * pointermove overwrites this with the pointer position. */
        const initialPt =
            kind === 'first-line'
                ? currentStartPt() + currentFirstLinePt()
                : kind === 'left-indent'
                  ? currentStartPt()
                  : contentWidthPt() - currentEndPt();
        setDrag({ kind, fromX: e.clientX, livePt: initialPt, discard: false });
    };

    const onTabPointerDown = (e: PointerEvent, index: number, stop: BridgeTabStop) => {
        e.stopPropagation();
        e.preventDefault();
        if (gate.locked()) return;
        /* Cache the current stops list as the "local" baseline so a
         * drag mutates this copy until release. A plain click (no
         * meaningful move) commits as a kind-cycle. */
        setLocalStops(state.tabStops().slice());
        setDrag({
            kind: 'tab-move',
            tabIndex: index,
            fromX: e.clientX,
            livePt: stop.position_pt,
            discard: false,
        });
    };

    /* Click vs drag — a press that went nowhere cycles the kind, BEFORE
     * `commitDrag` (the window's pointerup) sends the list. The pointer's
     * own way decides: the marker is drawn anew at every step of a drag, so
     * it always stands under the pointer that lets it go. */
    const onTabPointerUp = (e: PointerEvent, index: number) => {
        const d = drag();
        if (!d || d.kind !== 'tab-move') return;
        const moved = Math.abs(e.clientX - d.fromX) > SLIP_PX;
        /* `moved` is HORIZONTAL only. A drag straight DOWN to remove the stop
         * has no horizontal delta, so without the `d.discard` guard it would
         * be mistaken for a click (kind-cycle) and cancel the removal. When
         * the pointer left the strip vertically, let `commitDrag` run its
         * discard/splice branch instead. */
        if (moved || d.discard) return;
        /* Pure click — cycle kind, where it stands. Replace the drag intent
         * with an in-place kind change; cancel commitDrag's tab-move branch
         * by short-circuiting. */
        e.stopPropagation();
        const stops = state.tabStops().slice();
        const existing = stops[index];
        if (existing) {
            stops[index] = { ...existing, kind: nextKind(existing.kind) };
            void cmd.setTabStops(stops);
        }
        setLocalStops(null);
        setDrag(null);
    };

    /* ---- ruler geometry / ticks ------------------------------------ */

    const totalPx = () => ptToPx(totalWidthPt());
    /** The strip's left edge, over that of the caret's page. */
    const stripLeftPx = () => {
        const middle = pagesMiddlePx();
        return middle === null ? 0 : middle - totalPx() / 2;
    };

    const drawnTicks = (): Tick[] => {
        const tot = totalWidthPt();
        const out: Tick[] = [];
        const ticksPerPt = MINOR_PER_INCH / PT_PER_INCH;
        const totalTicks = Math.floor(tot * ticksPerPt);
        for (let i = 0; i <= totalTicks; i++) {
            const pt = i / ticksPerPt;
            const major = i % MINOR_PER_INCH === 0;
            /* Label inches relative to the content area's leading edge —
             * the canonical Word ruler convention. `pt` is physical
             * px-from-page-left, so map through the physical leading-edge
             * anchor (Bug C — asymmetric-margin safe). */
            const contentPt = isRtl() ? leadingEdgePhysPt() - pt : pt - leadingEdgePhysPt();
            let label = '';
            if (major && contentPt >= 0 && contentPt <= contentWidthPt() + 0.1) {
                const inches = contentPt / PT_PER_INCH;
                if (Math.abs(inches) > 0.01) {
                    label = Math.round(inches).toString();
                }
            }
            out.push({ x: ptToPx(pt), major, label });
        }
        return out;
    };
    const ticks = createMemo(drawnTicks, undefined, { equals: sameTicks });

    /* ---- handle positions ------------------------------------------ */

    /* Effective indent values during a live drag fall back to the
     * committed engine state (zero shims today; the read-back path
     * lives on a separate issue — see comment near currentStartPt). */
    const liveFirstLinePt = () => {
        const d = drag();
        if (d?.kind === 'first-line') return d.livePt;
        /* Dragging the left indent carries the first-line marker with it
         * (the engine stores first-line RELATIVE to start), so preview it
         * at the dragged start + the preserved relative offset. */
        if (d?.kind === 'left-indent') return d.livePt + currentFirstLinePt();
        return currentStartPt() + currentFirstLinePt();
    };
    const liveLeftIndentPt = () => {
        const d = drag();
        if (d?.kind === 'left-indent') return d.livePt;
        return currentStartPt();
    };
    /** End (trailing-edge) indent in pt. During a drag the pointer's
     * leading-relative content-pt converts to a trailing inset
     * (`contentWidth - livePt`); otherwise the committed engine value. */
    const liveEndIndentPt = () => {
        const d = drag();
        if (d?.kind === 'end-indent') {
            /* Signed — a negative end is a trailing-edge outdent (Bug B). */
            return contentWidthPt() - d.livePt;
        }
        return currentEndPt();
    };

    /* Reset focus to whatever owned it before the drag — the canvas
     * input must keep focus so typing continues into the document. */
    const restoreFocus = () => focusEditorInput();

    return (
        <div
            ref={rulerEl}
            class="nge-ruler"
            data-rtl={isRtl() ? 'true' : 'false'}
            data-locked={gate.locked() ? 'true' : 'false'}
            role="region"
            aria-label={t('Page ruler — drag to set indents and tab stops')}
            title={gate.refusal()?.title}
        >
            <div
                ref={stripEl}
                class="nge-ruler__strip"
                style={{
                    width: `${totalPx()}px`,
                    left: `${stripLeftPx()}px`,
                }}
                onPointerDown={onStripPointerDown}
                onPointerUp={restoreFocus}
            >
                {/* Grey margin bands. PHYSICAL (direction-invariant): the
                 * left band is always the physical-left margin, the right
                 * band the physical-right margin. The pre-fix code keyed
                 * these off the logical leading/trailing margins and even
                 * swapped their widths for RTL — correct only when the
                 * margins were symmetric (Bug C). */}
                <div
                    class="nge-ruler__margin nge-ruler__margin--left"
                    style={{ left: '0', width: `${ptToPx(physLeftMarginPt())}px` }}
                />
                <div
                    class="nge-ruler__margin nge-ruler__margin--right"
                    style={{ right: '0', width: `${ptToPx(physRightMarginPt())}px` }}
                />

                {/* Tick marks. */}
                <For each={ticks()}>
                    {(t) => (
                        <div
                            class="nge-ruler__tick"
                            data-major={t.major ? 'true' : 'false'}
                            style={{ left: `${t.x}px` }}
                        >
                            <Show when={t.label !== ''}>
                                <span class="nge-ruler__tick-label">{t.label}</span>
                            </Show>
                        </div>
                    )}
                </For>

                {/* Tab-stop markers. */}
                <For each={effectiveStops()}>
                    {(stop, i) => (
                        <button
                            type="button"
                            class="nge-ruler__tab"
                            data-kind={stop.kind}
                            data-leader={leaderName(stop.leader) !== null ? 'true' : 'false'}
                            style={{ left: `${contentPtToLeftPx(stop.position_pt)}px` }}
                            disabled={gate.locked()}
                            title={gate.title(
                                t(
                                    leaderName(stop.leader) === null
                                        ? '{kind} tab stop — click to cycle kind, drag off ruler to remove'
                                        : '{kind} tab stop ({leader}) — click to cycle kind, drag off ruler to remove',
                                    {
                                        kind: t(tabKindName(stop.kind)),
                                        leader: leaderName(stop.leader) ?? '',
                                    },
                                ),
                            )}
                            onPointerDown={(e) => onTabPointerDown(e, i(), stop)}
                            onPointerUp={(e) => onTabPointerUp(e, i())}
                        >
                            {tabLabel(stop.kind)}
                        </button>
                    )}
                </For>

                {/* Indent handles. Always at the leading edge so the
                 * ruler looks like Word's even before any indent value
                 * is wired through SELECTION_CHANGED. Tooltips use the
                 * LOGICAL name (`start`, not `left`) and call out the
                 * physical edge per direction — the start handle sits on
                 * the RIGHT for an RTL paragraph (`<w:start>` is the
                 * leading edge), so a hard-coded "Left indent" label
                 * would mislead. Standard `title` attributes, matching
                 * the toolbar's tooltip convention (no Tooltip component
                 * exists in @nge/ui). */}
                <div
                    class="nge-ruler__handle nge-ruler__handle--first-line"
                    role="slider"
                    aria-label={firstLineLabel()}
                    title={gate.title(firstLineLabel())}
                    aria-disabled={gate.locked()}
                    aria-valuenow={liveFirstLinePt()}
                    style={{ left: `${contentPtToLeftPx(liveFirstLinePt())}px` }}
                    onPointerDown={(e) => onHandlePointerDown(e, 'first-line')}
                >
                    ▽
                </div>
                <div
                    class="nge-ruler__handle nge-ruler__handle--left-indent"
                    role="slider"
                    aria-label={startIndentLabel()}
                    title={gate.title(startIndentLabel())}
                    aria-disabled={gate.locked()}
                    aria-valuenow={liveLeftIndentPt()}
                    style={{ left: `${contentPtToLeftPx(liveLeftIndentPt())}px` }}
                    onPointerDown={(e) => onHandlePointerDown(e, 'left-indent')}
                >
                    △
                </div>
                {/* End (trailing-edge) indent — physical RIGHT for LTR,
                 * physical LEFT for RTL. Position is logically driven:
                 * `contentWidth - end` from the leading edge, fed through
                 * the same direction-aware `contentPtToLeftPx` as every
                 * other marker, so the physical side flips for free. */}
                <div
                    class="nge-ruler__handle nge-ruler__handle--end-indent"
                    role="slider"
                    aria-label={endIndentLabel()}
                    title={gate.title(endIndentLabel())}
                    aria-disabled={gate.locked()}
                    aria-valuenow={liveEndIndentPt()}
                    style={{
                        left: `${contentPtToLeftPx(contentWidthPt() - liveEndIndentPt())}px`,
                    }}
                    onPointerDown={(e) => onHandlePointerDown(e, 'end-indent')}
                >
                    △
                </div>

                {/* Live drag preview marker — only visible during a tab-add. */}
                <Show when={drag()?.kind === 'tab-add'}>
                    <div
                        class="nge-ruler__ghost"
                        style={{ left: `${contentPtToLeftPx(drag()!.livePt)}px` }}
                    >
                        L
                    </div>
                </Show>
            </div>
            <Show when={props.unit === 'pt'}>
                <span class="nge-ruler__unit-badge">{t('pt')}</span>
            </Show>
        </div>
    );
};
