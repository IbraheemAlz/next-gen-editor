/* Phase 4 §7 — pointer input.
 *
 * The engine owns hit-testing; the UI only forwards device-pixel coordinates.
 * pointerdown places the caret, drag extends the selection, a double / triple
 * press selects a word / paragraph and a drag after it grows by whole units
 * (SELECT_UNITS_IN_PAGE — issue #598). Caret placement and extension are
 * single-hop commands
 * (PLACE_CARET_AT_POINT / EXTEND_SELECTION_TO_POINT — issues #53/#64) that
 * hit-test and move the selection inside ONE serialized dispatch; the engine
 * answers with SELECTION_CHANGED, which engine-store fans out to the
 * overlays. */
import { bandOf, forMenu, formatPainterFor } from '@nge/core';
import type { EngineClient } from '../engine/engine-client';
import { hitsBox } from '../engine/told-selection';
import type { Command, Event as EngineEvent, Point, SelectionUnit } from '../engine/types';
import {
    PAGE_GAP_PT,
    PAGE_H_PT,
    activeStoryForKeys,
    deviceRatio,
    paintScale,
    editingStoryForPointer,
    enginePageTopDevice,
    equationForKeys,
    headerFooterZoneAt,
    imageAtPoint,
    noteStoryEntry,
    selectImage,
    selectionViewForPointer,
} from '../state/engine-store';
import { createEdgeScroll, seenHeight, viewOf } from './edge-scroll';
import { createFinger } from './finger';
import { grabSelected } from '../state/object-grab';
import { storyMatches, storyOfImage } from './image-keys';
import { attachLinkFollow } from './link-follow';
import { createTablePointer } from './table-pointer';
import { holdsText, isText } from './text-drag';
import { createTextDragPointer } from './text-drag-pointer';

/** Pointer travel (CSS px) past which a press and its release are a drag, not
 *  a click. */
const CLICK_SLOP_PX = 4;

/** Where a pointer is, in the window. */
type ClientPoint = Pick<MouseEvent, 'clientX' | 'clientY'>;

/** A press that can take hold of an object: a finger scrolls the page, and a tap
 *  is over before it says what it was (issue #1137). */
const canHold = (e: MouseEvent): e is PointerEvent =>
    e.type === 'pointerdown' && e.button === 0 && (e as PointerEvent).pointerType !== 'touch';

/**
 * Wire pointer listeners on `canvas` for one page in the multi-canvas DOM
 * architecture (Phase 6c). Returns a teardown that removes them. Pointer
 * events still fire on a `<canvas>` whose drawing surface has been
 * transferred to the worker, so this is safe to attach post-transfer.
 *
 * `pageIdx` is the canvas's page index. Hit-tests ship the click in this
 * page's LOCAL device-pixel coords via `HIT_TEST_IN_PAGE`; the engine adds
 * the page's REAL accumulated top offset (per-section landscape / custom
 * page sizes included), so the TS side does no page-height math at all.
 */
export function attachPointer(
    canvas: HTMLCanvasElement,
    client: EngineClient,
    pageIdx: number = 0,
): () => void {
    /* The press whose pointer marks text, where that pointer is, and the place
       it marked to last; `lostpointercapture` ends it however it ends (issue
       #1137: a browser that takes a pointer away sends no `pointerup`). */
    let marking: { press: PointerEvent; at: PointerEvent; to?: string } | undefined;
    /* Issue #847 — the Format Painter paints what a text press selected,
       once it is released. */
    const painter = formatPainterFor(client);
    /* The live press is in a margin band outside header mode: half of the
       double click that enters the band, so the brush stays up for it. */
    let entersBand = false;
    /* Bumped on every new gesture. Issue #64 made the drag path
       (extendTo) single-hop like plain-click placement, so the worker
       queue orders every pointer command itself and no in-flight
       hit-test can resolve out of order any more; the counter survives
       only as the gesture identity the zone / image gates bump. */
    let gesture = 0;
    /* Issue #598 (epic #555 row 22, clean-room cursor memo §6) — a UNIT
       gesture: the double press selects the WORD under it (with its
       trailing spaces), the triple press the PARAGRAPH, at the press
       itself, and a drag after it grows by whole units, anchored at the
       press (`from`, this page's local device px). Cleared by every
       pointerdown; set by the `mousedown` that carries the click count
       (`PointerEvent.detail` is always 0). `undefined` = an ordinary
       press, whose drag extends by characters. */
    let unitGesture: { unit: SelectionUnit; from: Point } | undefined;

    /* Client coords → this page's LOCAL engine device pixels (origin at
       the page's top-left). `HIT_TEST_IN_PAGE` adds the page's real
       accumulated top offset engine-side. A drag leaves the page: its
       place is `dragPlace`. */
    const toLocal = (e: ClientPoint): Point => {
        const r = canvas.getBoundingClientRect();
        const dpr = deviceRatio();
        return {
            x: (e.clientX - r.left) * dpr,
            y: (e.clientY - r.top) * dpr,
        };
    };

    /* Issue #1178 — where a drag is, the pointer being captured by the page it
       began on: the page under it (in the gap the nearer one) and the place
       from THAT page's corner. The cards are centred over each other, so a
       landscape page begins further left than a portrait one. A header, a
       note, a text box is on its page alone. */
    const dragPlace = (e: ClientPoint): { page: number; at: Point } => {
        if (activeStoryForKeys()) return { page: pageIdx, at: toLocal(e) };
        let card = canvas.closest<HTMLElement>('.editor-page');
        let box = canvas.getBoundingClientRect();
        const away = (r: DOMRect): number =>
            Math.max(r.top - e.clientY, e.clientY - r.bottom, 0);
        const down = e.clientY > box.bottom;
        while (card && away(box) > 0) {
            const next = down ? card.nextElementSibling : card.previousElementSibling;
            const there = next?.getBoundingClientRect();
            if (!(next instanceof HTMLElement) || !there || away(there) >= away(box)) break;
            [card, box] = [next, there];
        }
        const dpr = deviceRatio();
        return {
            page: Number(card?.dataset.pageIndex ?? pageIdx),
            at: { x: (e.clientX - box.left) * dpr, y: (e.clientY - box.top) * dpr },
        };
    };

    /* Client coords → DOCUMENT-ABSOLUTE engine device pixels, only for
       the gesture commands that have no page-local bridge variant
       (`SELECT_WORD_AT` / `SELECT_PARAGRAPH_AT` / `SELECT_CELL_AT`).
       The page-top offset is the shared uniform-A4 approximation from
       engine-store — exact for portrait-A4 documents; per-section page
       heights are tracked separately. */
    const inDocument = (page: number, at: Point): Point => {
        /* Engine-reported page top (device px, exact under mixed
           orientations — issue #26); uniform-A4 fallback pre-paint. */
        const pageOffsetY =
            enginePageTopDevice(page) ?? page * (PAGE_H_PT + PAGE_GAP_PT) * paintScale();
        return { x: at.x, y: at.y + pageOffsetY };
    };
    const toGlobal = (e: ClientPoint): Point => inDocument(pageIdx, toLocal(e));

    /* Issue #53 — single-hop caret placement, posted SYNCHRONOUSLY (no
       await between the pointer event and the dispatch). The engine
       hit-tests AND sets the collapsed selection inside ONE serialized
       command, so a keystroke fired <5 ms after the click still enters
       the worker queue AFTER it and inserts at the clicked position.
       The old two-hop HIT_TEST_IN_PAGE → SET_SELECTION needed the
       gesture-staleness guard here; single-hop placements are ordered
       by the queue itself (two single clicks always resolve before the
       dblclick's SELECT_WORD_AT that follows them). */
    const caretAt = (e: ClientPoint): Command => ({
        type: 'PLACE_CARET_AT_POINT',
        page: pageIdx,
        at: toLocal(e),
    });
    const placeCaret = (cmd: Command): Promise<EngineEvent | undefined> =>
        client.dispatch(cmd).catch((e: unknown) => {
            console.error('placeCaret failed', e);
            return undefined;
        });

    /* Issue #862 — a click on a check box ticks it, once it completes: a drag that
       starts on a box does not. Issue #1490 — which box the press hit is for the
       engine to know: the command names none and stands right behind the press, in
       front of whatever is typed next, however late the engine comes to them.
       Where the answer is there by now and says that no box was hit (`onBox`),
       there is nothing to send. */
    let press: { x: number; y: number; onBox?: boolean } | undefined;
    /* The last press was on a picture: its second click selects no word. */
    let pressedPicture = false;
    const tickPressedBox = (e: MouseEvent): void => {
        const p = press;
        press = undefined;
        if (!p || p.onBox === false) return;
        if (Math.hypot(e.clientX - p.x, e.clientY - p.y) > CLICK_SLOP_PX) return;
        client
            .dispatch({ type: 'SET_CONTROL_VALUE', value: { type: 'CHECK' } })
            .catch((err: unknown) => {
                console.error('tick failed', err);
            });
    };

    /* Issue #64 — drag / shift-click extension, posted SYNCHRONOUSLY
       like placeCaret: the engine hit-tests AND extends in one
       serialized command, so a keystroke fired right after a
       shift-click enters the queue behind it and replaces the EXTENDED
       selection. The old HIT_TEST_IN_PAGE → (await) → EXTEND_SELECTION
       let that keystroke execute against the pre-extension selection. */
    const extendTo = (e: ClientPoint): Promise<unknown> =>
        client
            .dispatch({ type: 'EXTEND_SELECTION_TO_POINT', ...dragPlace(e) })
            .catch((err: unknown) => {
                console.error('extendSelection failed', err);
            });

    /* Issue #598 — select whole units from the one under `from` to the
       one under the pointer, single-hop and posted synchronously like
       extendTo. The command knows one page, whose top both heights count
       from; sideways the engine takes a place as counted from the page it is
       on. */
    const selectUnits = (unit: SelectionUnit, from: Point, e: ClientPoint): Promise<unknown> => {
        const to = { x: dragPlace(e).at.x, y: toLocal(e).y };
        return client
            .dispatch({ type: 'SELECT_UNITS_IN_PAGE', page: pageIdx, from, to, unit })
            .catch((err: unknown) => {
                console.error('selectUnits failed', err);
            });
    };

    /* A drag from a press in the text marks up to its pointer, asked once for
       each place. Issue #1448 — held at the edge of the view it scrolls, and
       marks what comes under the pointer. */
    const view = viewOf(canvas);
    const mark = (): Promise<unknown> | undefined => {
        if (!marking) return undefined;
        const { clientX, clientY } = marking.at;
        const e = { clientX, clientY: seenHeight(clientY, view.ends()) };
        const to = JSON.stringify(dragPlace(e));
        if (to === marking.to) return undefined;
        marking.to = to;
        return unitGesture ? selectUnits(unitGesture.unit, unitGesture.from, e) : extendTo(e);
    };
    const edge = createEdgeScroll(view, mark);
    const beginMarking = (press: PointerEvent): void => {
        marking = { press, at: press };
        document.addEventListener('keydown', onEscape, true);
        window.addEventListener('blur', edge.stop);
    };
    const endMarking = (): void => {
        marking = undefined;
        edge.stop();
        document.removeEventListener('keydown', onEscape, true);
        window.removeEventListener('blur', edge.stop);
    };
    /* Escape ends the drag, or the next move would scroll on. What is marked
       stays marked, and the brush of the Format Painter is put down. */
    const onEscape = (e: KeyboardEvent): void => {
        if (e.key !== 'Escape') return;
        e.preventDefault();
        e.stopImmediatePropagation();
        painter.cancel();
        endMarking();
    };

    /* Issue #44 — a press on a picture selects it (showing resize handles)
       instead of placing a caret or starting a text drag. Presses on the
       handles themselves never reach the canvas — the overlay divs sit above
       it and consume the event. Issue #1024 — a press that misses every
       picture needs nothing here: the caret it places ends the selection of
       one. Coordinates are document-absolute CSS px, matching the stored
       image rects.
       Issue #206 — while a text box is being edited, a press on a
       picture INSIDE a text box still selects it (the engine accepts
       picture edits in text-box mode).
       Issue #506 — a picture is only selected IN its own story
       (clean-room memo §2: drawings are hit-tested in the active
       story's layer; §9: leaving the object selection activates the
       story that owns it): a picture of another story — a text-box
       picture from the body or another box, a body picture from inside
       a box (#220) — is entered and selected by the same click. The
       press then goes to PLACE_CARET_AT_POINT first, which routes a press
       inside a box into that box's story (innermost box first) and a
       press outside every box back to the body (#83), so the picture can
       be addressed (positions are story-rooted). Posted synchronously, so a
       key fired right after the click is queued behind the entry;
       `noteStoryEntry` lets the key path count the entry as done
       meanwhile.
       Issue #167 — a text box is an object by its border alone, from its own
       text too, and what floats goes along with the pointer that pressed
       it. */
    const pressPicture = (e: MouseEvent): boolean => {
        const dpr = deviceRatio();
        const gCss = toGlobal(e);
        const active = activeStoryForKeys();
        const hit = imageAtPoint(gCss.x / dpr, gCss.y / dpr, active);
        if (!hit) return false;
        gesture += 1;
        pressedPicture = true;
        if (!storyMatches(hit, active)) {
            const entering = client.dispatch({
                type: 'PLACE_CARET_AT_POINT',
                page: pageIdx,
                at: toLocal(e),
            });
            noteStoryEntry(storyOfImage(hit), entering);
            entering.catch((err: unknown) => {
                console.error('enter the picture\'s story failed', err);
            });
        }
        void selectImage(client, hit);
        if (hit.floating && canHold(e)) grabSelected(pageIdx, e);
        return true;
    };

    const objectUnder = (e: MouseEvent) => {
        const dpr = deviceRatio();
        const g = toGlobal(e);
        return imageAtPoint(g.x / dpr, g.y / dpr, activeStoryForKeys());
    };
    /* Issue #1175 — the lines of the tables on this page, their rows and
       columns. */
    const places = { toLocal, dragPlace };
    const tables = createTablePointer(canvas, client, pageIdx, places, CLICK_SLOP_PX);
    /* Whether a place is on what is selected. */
    const selectedAt = ({ page, at }: { page: number; at: Point }): boolean => {
        const dpr = deviceRatio();
        const g = inDocument(page, at);
        const [x, y] = [g.x / dpr, g.y / dpr];
        return selectionViewForPointer().rects.some(
            (r) => x >= r.x && x <= r.x + r.w && y >= r.y && y <= r.y + r.h,
        );
    };
    /* Issue #1239 — the selected text goes along with the mouse. */
    const textDrag = createTextDragPointer(canvas, client, dragPlace, selectedAt, CLICK_SLOP_PX);
    const takesText = (e: PointerEvent): boolean => {
        const { kind, control } = selectionViewForPointer();
        return holdsText({
            pointerType: e.pointerType,
            button: Math.max(e.button, 0),
            shiftKey: e.shiftKey,
            text: isText(kind.kind, control) && equationForKeys() === false,
            inside: selectedAt({ page: pageIdx, at: toLocal(e) }),
            painting: painter.mode() !== 'off',
        });
    };
    /* The pointer says what a press takes hold of instead of going into the
       text: a text box by its border (issue #167), a line of a table, the
       selected text. */
    const showHold = (e: PointerEvent): void => {
        const on = objectUnder(e);
        canvas.classList.toggle('editor-canvas--border', on?.textBox === true);
        canvas.classList.toggle('editor-canvas--selected', !on && takesText(e));
        /* The brush of the Format Painter marks text, whatever is there. */
        if (on || painter.mode() !== 'off') tables.leave();
        else tables.hover(e);
    };

    /* Whether a press for a menu leaves the selection as it is. */
    const inSelection = (e: MouseEvent): boolean => {
        if (selectionViewForPointer().kind.kind === 'TABLE_CELLS') return true;
        return selectedAt({ page: pageIdx, at: toLocal(e) });
    };

    /* Issue #1137 - the last press was a finger's: the mouse events and the
       click behind it are made up by the browser. Not asked of the click
       itself, which does not say so in every browser. */
    let byFinger = false;
    /* A finger held on the page takes the word under it, and opens the menu
       there once the selection is known to the menu. */
    const finger = createFinger((e: PointerEvent): void => {
        if (doubleClickRoute(e).kind !== 'word') return;
        gesture += 1;
        const known = client.dispatch(
            inSelection(e) || pressPicture(e)
                ? { type: 'PING' }
                : { type: 'SELECT_WORD_AT', at: toGlobal(e) },
        );
        const mine = gesture;
        const menu = { bubbles: true, cancelable: true, button: 2 };
        const at = { clientX: e.clientX, clientY: e.clientY };
        void known
            .then(() => {
                if (gesture !== mine) return;
                canvas.dispatchEvent(new MouseEvent('contextmenu', { ...menu, ...at }));
            })
            .catch((err: unknown) => console.error('selectWord failed', err));
    });
    /* The browser's own menu knows only the page's picture. */
    const onContextMenu = (e: MouseEvent): void => {
        if (!e.isTrusted || !byFinger) return;
        e.preventDefault();
        e.stopPropagation();
    };
    /* No click behind a finger that was held: it would close the menu and move
       the caret. */
    const onTouchEnd = (e: TouchEvent): void => {
        if (finger.held() && e.cancelable) e.preventDefault();
    };

    const onPointerDown = (e: PointerEvent): void => {
        unitGesture = undefined;
        press = undefined;
        pressedPicture = false;
        tables.begin();
        textDrag.cancel();
        byFinger = e.pointerType === 'touch';
        if (byFinger) {
            finger.down(e);
            return;
        }
        /* Non-primary buttons never start a drag (issue #36) — treating a
           right-click like a left-click collapsed the active TABLE_CELLS
           selection before TableContextMenu could read it, leaving "Merge
           cells" permanently disabled. Word semantics for the right
           button: a press INSIDE the active selection (or anywhere while
           a TABLE_CELLS selection is live — its rects cover only the text
           runs, so point-in-rect underreports cell coverage) preserves
           the selection for the context menu; a press OUTSIDE a linear
           selection moves the caret, or selects the picture under it, so menu
           actions never target a stale far-away position. Middle clicks are
           ignored entirely. A pen reports button 0, so it places the caret.
           Control and a click on a Mac are the right button (issue #1239):
           held, the selected text would lose its selection at the release,
           under the open menu. */
        const menu = forMenu(e);
        if (menu || e.button !== 0) {
            if (menu && !inSelection(e) && !pressPicture(e)) {
                gesture += 1;
                void placeCaret(caretAt(e));
            }
            return;
        }
        /* An object lies in front of the table it stands in. */
        if (painter.mode() === 'off' && !objectUnder(e) && tables.press(e)) {
            canvas.setPointerCapture(e.pointerId);
            return;
        }
        if (!pressPage(e, takesText(e) ? e : undefined)) return;
        canvas.setPointerCapture(e.pointerId);
        if (!textDrag.holds(e)) beginMarking(e);
    };

    /** The press of the first button, or a tap: whether it is in the text, so
     *  that a drag from it marks text, or takes the selected text along
     *  (`holding`, issue #1239). */
    const pressPage = (e: MouseEvent, holding?: PointerEvent): boolean => {
        /* Issue #573 — while a header / footer is edited its pictures are
           objects (clean-room memo §2: only the active story's drawing
           layer is hit-tested; "a point inside a header or footer drawing
           counts as that band", so a floating picture that reaches past
           the band still selects). Resolved BEFORE the zone gate, which
           knows bands and no objects. Only the active part's pictures are
           candidates (`imageAtPoint` filters by the active story), on the
           page it is edited on; a press that misses them goes on to the
           gate below. */
        if (bandOf(editingStoryForPointer()) && pressPicture(e)) return false;
        /* Phase 3 (#39) — header/footer zone gate, BEFORE any caret
           placement (mirrors the image-hit early-return below). Rules:
           - body mode + press in a band → an ordinary body press
             (issue #510, Word / the OnlyOffice methods memo §2: a single
             click in a margin band resolves to the nearest body line;
             the dblclick that follows enters the band, and Esc later
             restores that caret). It used to be swallowed so the body
             caret survived for the entry stash — which also left the
             press without any visible effect;
           - story mode + press in the ACTIVE story's own band on its
             anchor page → fall through (caret placement inside the
             band; the engine clamps to the story; issue #162 — in a text
             box of the band the engine goes into its text, beside it back
             into the band);
           - story mode + press in ANY OTHER band → RE-ANCHOR there
             (issue #70 / design review M6: linked parts span many
             pages; the anchor-page-only identity test silently ate
             clicks on every other instance — Word switches the edited
             band on click, so dispatch EnterHeaderFooter for the
             pressed page/area instead);
           - story mode + press on the dimmed body → swallow (dblclick
             exits — Word semantics);
           - issue #80 a story in the page's own flow (a footnote, an
             endnote, a text box of the body) → a press in a margin band is
             swallowed (dblclick enters the band); any other press falls
             through to PLACE_CARET_AT_POINT, which the engine routes itself
             (inside a note band → that note, inside a box → that box,
             elsewhere → back to the body at the point). */
        {
            const zone = headerFooterZoneAt(pageIdx, toLocal(e));
            const story = editingStoryForPointer();
            const band = bandOf(story);
            if (story && !band) {
                if (zone !== null) {
                    gesture += 1;
                    return false;
                }
            } else if (story) {
                const inOwnBand = zone === band && pageIdx === story.page;
                if (!inOwnBand) {
                    gesture += 1;
                    if (zone !== null) {
                        void client.dispatch({
                            type: 'ENTER_HEADER_FOOTER',
                            page: pageIdx,
                            area: zone,
                        });
                    }
                    return false;
                }
            }
        }
        if (pressPicture(e)) return false;
        entersBand =
            editingStoryForPointer() === undefined &&
            headerFooterZoneAt(pageIdx, toLocal(e)) !== null;
        gesture += 1;
        /* Shift+Click extends the existing selection (anchor stays
           put, caret jumps to the hit position) instead of resetting
           it. UX_BEHAVIOR_SPEC §IV.7. */
        if (e.shiftKey) {
            void extendTo(e);
            return true;
        }
        if (holding) textDrag.press(holding);
        else pressText(e);
        return true;
    };
    const pressText = (e: MouseEvent): void => {
        const mine: typeof press = { x: e.clientX, y: e.clientY };
        press = mine;
        void placeCaret(caretAt(e)).then((told) => {
            mine.onBox = hitsBox(told);
        });
    };

    const onPointerMove = (e: PointerEvent): void => {
        finger.move(e);
        if (textDrag.holds(e)) return textDrag.move(e);
        if (tables.holds(e)) {
            if ((e.buttons & 1) === 0) return tables.cancel();
            const onLine = tables.move(e);
            if (onLine && pressPage(onLine)) beginMarking(onLine);
        }
        if (marking?.press.pointerId !== e.pointerId) {
            if (!marking && e.buttons === 0) showHold(e);
            return;
        }
        /* Let go of where the page did not hear it. */
        if ((e.buttons & 1) === 0) return endMarking();
        marking.at = e;
        void mark();
        edge.follow(e, marking.press.clientY);
    };

    /* Phase 3 (#39) — what a double-click does where it lands (the Word
       affordance):
       - a band while NOT already editing that exact band+page →
         ENTER_HEADER_FOOTER for this page's section (the engine
         materialises an absent part, like the toolbar button);
       - the body content area while a story is active → exit AND place
         the body caret at the click (issue #510, Word / the OnlyOffice
         methods memo §2). Issue #573 — on a BODY picture the same exit
         object-selects the picture (memo §2: objects beat text, a click
         on an inline picture places no caret), its story being the body
         the exit lands in;
       - the ACTIVE band → word selection (the critic-flagged hijack:
         in-band dblclick must keep its editing affordance). Issue #80 —
         inside a note story a body double-click selects a word like
         anywhere else (the note lives in the page flow; a single click
         already routes story ↔ body engine-side). */
    type DoubleClickRoute =
        | { kind: 'enter-band'; zone: 'Header' | 'Footer' }
        | { kind: 'exit-story' }
        | { kind: 'word' };
    const doubleClickRoute = (e: MouseEvent): DoubleClickRoute => {
        const zone = headerFooterZoneAt(pageIdx, toLocal(e));
        const story = editingStoryForPointer();
        const band = bandOf(story);
        const inOwnBand = band !== undefined && zone === band && pageIdx === story?.page;
        if (zone !== null && !inOwnBand) return { kind: 'enter-band', zone };
        if (band && zone === null) return { kind: 'exit-story' };
        return { kind: 'word' };
    };

    /* Issue #598 — the double / triple PRESS selects its unit at once (the
       `mousedown` carries the click count), so a drag before the release
       grows by whole units and a key fired right after the press is
       queued behind the selection. Only a live text press (one that
       started a drag: not an image, not a swallowed band / dimmed-body
       press, not Shift) — anything else keeps the `dblclick` / `click`
       path below. A double press that would enter or leave a band is
       left to `dblclick` too. */
    const onMouseDown = (e: MouseEvent): void => {
        /* The keys went to the text when the finger was lifted, just before. */
        if (byFinger) e.preventDefault();
        /* Issue #1239 — the second press in quick succession is no hold on the
           selected text. */
        const held = e.detail > 1 ? textDrag.giveBack() : undefined;
        if (held) {
            pressText(held);
            beginMarking(held);
        }
        if (e.button !== 0 || e.shiftKey || !marking) return;
        const unit: SelectionUnit | undefined =
            e.detail === 2 ? 'Word' : e.detail === 3 ? 'Paragraph' : undefined;
        if (unit === undefined) return;
        if (unit === 'Word' && doubleClickRoute(e).kind !== 'word') return;
        const from = toLocal(e);
        unitGesture = { unit, from };
        void selectUnits(unit, from, e);
    };

    const onPointerUp = (e: PointerEvent): void => {
        finger.end(e);
        /* Issue #1175 — a press on a line that moved none is one like any
           other. */
        const onLine = tables.holds(e) ? tables.up(e) : undefined;
        if (onLine && pressPage(onLine)) beginMarking(onLine);
        /* Issue #1239 — nor is one on the selected text: the caret goes there. */
        const onText = textDrag.holds(e) ? textDrag.up(e) : undefined;
        if (onText) pressText(onText);
        const selectedText = marking?.press.pointerId === e.pointerId;
        if (selectedText) endMarking();
        if (canvas.hasPointerCapture(e.pointerId)) {
            canvas.releasePointerCapture(e.pointerId);
        }
        /* Issue #847 — posted behind the press's own selection commands, so
           the engine paints exactly what it selected. */
        if (selectedText && !entersBand) painter.paint();
    };
    const onPointerLost = (e: PointerEvent): void => {
        finger.end(e);
        if (tables.holds(e)) tables.cancel();
        if (textDrag.holds(e)) textDrag.cancel();
        if (marking?.press.pointerId === e.pointerId) endMarking();
    };

    const onDblClick = (e: MouseEvent): void => {
        if (tables.took()) return;
        /* Bump past the two single-clicks' in-flight hit-tests so their
           SET_SELECTIONs are dropped and the word selection survives. */
        gesture += 1;
        const route = doubleClickRoute(e);
        if (route.kind === 'enter-band') {
            void client
                .dispatch({ type: 'ENTER_HEADER_FOOTER', page: pageIdx, area: route.zone })
                .catch((err: unknown) => {
                    console.error('enterHeaderFooter failed', err);
                });
            return;
        }
        /* Both posted synchronously, so the worker queue applies them in
           order and a keystroke queued behind them types at the clicked
           spot. */
        if (route.kind === 'exit-story') {
            void client.dispatch({ type: 'EXIT_HEADER_FOOTER' }).catch((err: unknown) => {
                console.error('exitHeaderFooter failed', err);
            });
            const dpr = deviceRatio();
            const gCss = toGlobal(e);
            /* The press is resolved for the story the exit lands in: the
               body. */
            const bodyPicture = imageAtPoint(
                gCss.x / dpr,
                gCss.y / dpr,
                undefined,
                (im) => storyOfImage(im) === undefined,
            );
            const placing = client.dispatch({
                type: 'PLACE_CARET_AT_POINT',
                page: pageIdx,
                at: toLocal(e),
            });
            placing.catch((err: unknown) => {
                console.error('placeCaret failed', err);
            });
            if (bodyPicture) {
                noteStoryEntry(undefined, placing);
                void selectImage(client, bodyPicture);
            }
            return;
        }
        /* Issue #598 — the double press already selected the word, and a
           drag may have grown it: re-selecting here would undo the drag.
           Without one the dblclick selects the same word (a synthetic one,
           or a touch double-tap, the first time), and only now, with the
           button up, follows the mark of a note (issue #133). */
        if (pressedPicture) return;
        if (unitGesture?.unit === 'Word') {
            const { from } = unitGesture;
            const to = toLocal(e);
            const moved = Math.hypot(to.x - from.x, to.y - from.y) / deviceRatio();
            if (moved > CLICK_SLOP_PX) return;
        }
        void client.dispatch({ type: 'SELECT_WORD_AT', at: toGlobal(e) });
    };

    /* Triple-click — whole paragraph. Quadruple-click — whole cell
       (when inside a table) or whole document (UX_BEHAVIOR_SPEC §I.3).
       DOM has no native triple/quadruple events; `e.detail` carries
       the click count. Bump `gesture` on each so the pending
       hit-tests from the inner clicks get dropped (mirrors dblclick's
       defence against the two single-clicks). `SELECT_CELL_AT`
       resolves the click's owning cell engine-side and falls back to
       `SELECT_ALL` when the hit lands outside any cell. */
    const onClick = (e: MouseEvent): void => {
        if (tables.took()) return;
        /* Issue #1137 - a tap: the finger scrolled nothing and was not held. */
        if (byFinger) {
            if (finger.held()) return;
            if (pressPage(e) && !entersBand) painter.paint();
        }
        tickPressedBox(e);
        if (pressedPicture) return;
        if (e.detail === 3) {
            gesture += 1;
            /* Issue #598 — the triple press already selected (and its drag
               grew) the paragraph. */
            if (unitGesture?.unit === 'Paragraph') return;
            void client.dispatch({ type: 'SELECT_PARAGRAPH_AT', at: toGlobal(e) });
        } else if (e.detail >= 4) {
            gesture += 1;
            void client.dispatch({ type: 'SELECT_CELL_AT', at: toGlobal(e) });
        }
    };

    canvas.addEventListener('pointerdown', onPointerDown);
    canvas.addEventListener('mousedown', onMouseDown);
    canvas.addEventListener('pointermove', onPointerMove);
    canvas.addEventListener('pointerup', onPointerUp);
    canvas.addEventListener('pointercancel', onPointerLost);
    canvas.addEventListener('pointerleave', tables.leave);
    canvas.addEventListener('lostpointercapture', onPointerLost);
    canvas.addEventListener('touchend', onTouchEnd);
    canvas.addEventListener('contextmenu', onContextMenu);
    canvas.addEventListener('dblclick', onDblClick);
    canvas.addEventListener('click', onClick);
    const detachLinks = attachLinkFollow(canvas, client, pageIdx, toLocal);

    return () => {
        detachLinks();
        canvas.removeEventListener('pointerdown', onPointerDown);
        canvas.removeEventListener('mousedown', onMouseDown);
        canvas.removeEventListener('pointermove', onPointerMove);
        canvas.removeEventListener('pointerup', onPointerUp);
        canvas.removeEventListener('pointercancel', onPointerLost);
        canvas.removeEventListener('pointerleave', tables.leave);
        tables.detach();
        textDrag.cancel();
        endMarking();
        canvas.removeEventListener('lostpointercapture', onPointerLost);
        canvas.removeEventListener('touchend', onTouchEnd);
        canvas.removeEventListener('contextmenu', onContextMenu);
        finger.forget();
        canvas.removeEventListener('dblclick', onDblClick);
        canvas.removeEventListener('click', onClick);
    };
}
