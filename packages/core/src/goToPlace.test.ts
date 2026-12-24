/* Issue #1092, point 7 - a jump to a place in the document (a link to a
 * bookmark, a heading, a cross-reference) shows it near the top of the view,
 * as Word for the web does; every other move of the caret keeps the smallest
 * scroll (#387).
 *
 * No DOM here: a view that scrolls and tells so a task later, as a browser
 * does, over pages that are there once they are painted. Engine px = CSS px. */
import { createRoot } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { CARET_REVEAL_MARGIN_PX, PLACE_TOP_GAP_PX, placeTopScroll } from './caretReveal';
import type { DocumentPlace, Event } from './types';

interface FakeEngine {
    listeners: Array<(e: Event) => void>;
    subscribe(fn: (e: Event) => void): () => void;
    dispatch: (cmd: { type: string }) => Promise<Event>;
    /** The client says when it sent the command that moved the caret. */
    lastSelectionMoveSentAt?: number;
}
const current: { engine: FakeEngine } = { engine: undefined as unknown as FakeEngine };
vi.mock('./EngineProvider', () => ({
    useEngine: () => current.engine,
    useDocumentDefaults: () => undefined,
}));
const { createCaretReveal, goToPlace } = await import('./createCaretReveal');
const { createEditorCommands } = await import('./createEditorCommands');

const PAGE = 1000;
const STEP = 1060;
/** What Word's text area measured, 735 px. */
const VIEW = 735;
const LINE = 20;
/** Above every page there is one of 24 px, so what is placed by estimate
 *  (page x step) is that much off until the page is there. */
const DESK = 24;

const BOOKMARK: DocumentPlace = { type: 'BOOKMARK', name: 'far' };
const POS = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
const caretAt = (y: number, extra: Record<string, unknown> = {}): Event =>
    ({
        type: 'SELECTION_CHANGED',
        range: { start: POS, end: POS },
        caret: { x: 90, y, w: 1, h: LINE },
        rects: [],
        tab_stops: [],
        document_revision: 1,
        zoom: 1,
        reveal_caret: true,
        ...extra,
    }) as unknown as Event;

const emit = (e: Event): void => {
    for (const l of [...current.engine.listeners]) l(e);
};
const later = (ms = 30): Promise<void> => new Promise((resolve) => setTimeout(resolve, ms));

/** The scroller with `pages` page cards in it. */
class View {
    private y = 0;
    private told = true;
    private readonly handlers = new Map<string, Array<(e: unknown) => void>>();
    scrollLeft = 0;
    clientHeight = VIEW;
    readonly clientWidth = 900;
    readonly clientTop = 0;
    readonly clientLeft = 0;
    readonly scrollWidth = 900;
    pages = 1;
    /** As tall as the document will be, before its cards are there. */
    scrollHeight = 40 * STEP;
    get scrollTop(): number {
        return this.y;
    }
    set scrollTop(to: number) {
        const next = Math.min(Math.max(0, to), Math.max(0, this.scrollHeight - this.clientHeight));
        if (next === this.y) return;
        this.y = next;
        if (this.told) setTimeout(() => ((this.told = true), this.fire('scroll')), 0);
        this.told = false;
    }
    addEventListener(type: string, fn: (e: unknown) => void): void {
        this.handlers.set(type, [...(this.handlers.get(type) ?? []), fn]);
    }
    removeEventListener(type: string, fn: (e: unknown) => void): void {
        this.handlers.set(type, (this.handlers.get(type) ?? []).filter((h) => h !== fn));
    }
    private fire(type: string): void {
        for (const h of this.handlers.get(type) ?? []) h({ target: this });
    }
    wheelTo(y: number): void {
        this.fire('wheel');
        this.scrollTop = y;
    }
    /** How far the line at engine height `y` stands under the upper edge. */
    under(y: number): number {
        return y + DESK - this.scrollTop;
    }
}

/** The engine's `PAINTED`, and the cards of that many pages. */
const paint = (view: View, count: number): void => {
    emit({
        type: 'PAINTED',
        version: count,
        page_tops: Array.from({ length: count }, (_, i) => i * STEP),
        page_heights: Array.from({ length: count }, () => PAGE),
        page_widths: Array.from({ length: count }, () => 800),
        estimated_document_height: 0,
        is_full_layout: false,
    } as unknown as Event);
    view.pages = count;
};

/** The reveal over a view, with an engine that answers a jump with `answer`. */
function mount(answer: () => Event) {
    current.engine = {
        listeners: [],
        subscribe(fn) {
            current.engine.listeners.push(fn);
            return () => {};
        },
        dispatch: async () => {
            current.engine.lastSelectionMoveSentAt = performance.now();
            await later(2);
            const evt = answer();
            emit(evt);
            return evt;
        },
    };
    const view = new View();
    return createRoot((dispose) => {
        createCaretReveal({
            viewport: () => view as unknown as HTMLElement,
            caretBox: (c) => {
                const estimated = c.y >= view.pages * STEP;
                return {
                    top: c.y + (estimated ? 0 : DESK),
                    left: c.x,
                    width: c.w,
                    height: c.h,
                    ...(estimated ? { estimated } : {}),
                };
            },
        });
        return { view, cmd: createEditorCommands(), dispose };
    });
}

beforeEach(() => {
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 5));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
});
afterEach(() => {
    vi.unstubAllGlobals();
});

describe('where a jump shows its target (#1092)', () => {
    const view = (scrollTop: number, clientHeight = VIEW) => ({
        scrollTop,
        scrollLeft: 0,
        clientWidth: 900,
        clientHeight,
        scrollWidth: 900,
        scrollHeight: 10_000,
    });
    const line = (top: number, left = 90) => ({ top, left, width: 1, height: LINE });

    it('is as far under the upper edge as in Word for the web, 110 to 115 px of 735', () => {
        expect(PLACE_TOP_GAP_PX).toBeGreaterThanOrEqual(110);
        expect(PLACE_TOP_GAP_PX).toBeLessThanOrEqual(115);
        for (const from of [0, 4_700, 9_000]) {
            expect(placeTopScroll(view(from), line(5_000)).top).toBe(5_000 - PLACE_TOP_GAP_PX);
        }
    });

    it('stays as high as it gets at both ends of the document', () => {
        expect(placeTopScroll(view(3_000), line(60)).top).toBe(0);
        /* The browser goes no further than the last page either. */
        const end = placeTopScroll(view(0), line(9_900)).top;
        expect(Math.min(end, 10_000 - VIEW)).toBe(10_000 - VIEW);
    });

    it('a low window keeps a quarter of its height above the line, and shows the line', () => {
        expect(placeTopScroll(view(0, 300), line(5_000)).top).toBe(5_000 - 75);
        const { top } = placeTopScroll(view(0, 60), line(5_000));
        expect(top).toBeLessThanOrEqual(5_000);
        expect(top + 60).toBeGreaterThanOrEqual(5_000 + LINE);
    });

    it('sideways the page moves only as far as it has to', () => {
        const wide = { ...view(0), scrollWidth: 2_000 };
        expect(placeTopScroll(wide, line(5_000)).left).toBe(0);
        expect(placeTopScroll(wide, line(5_000, 1_500)).left).toBe(
            1_501 + CARET_REVEAL_MARGIN_PX - 900,
        );
    });
});

describe('goToPlace through the caret reveal (#1092)', () => {
    const TARGET = 7 * STEP + 300;

    it('going down, going up, and where the place is in view already', async () => {
        const h = mount(() => caretAt(TARGET));
        paint(h.view, 20);
        for (const from of [0, 15 * STEP, TARGET - 500]) {
            h.view.wheelTo(from);
            await later();
            await h.cmd.goToPlace(BOOKMARK);
            /* In the task of the answer: no frame shows another place first. */
            expect(h.view.under(TARGET), `from ${from}`).toBe(PLACE_TOP_GAP_PX);
            await later();
            expect(h.view.under(TARGET), `from ${from}`).toBe(PLACE_TOP_GAP_PX);
        }
        h.dispose();
    });

    it('a page that was not laid out yet: the place is right once its card is there', async () => {
        const h = mount(() => caretAt(TARGET));
        paint(h.view, 2);
        await h.cmd.goToPlace(BOOKMARK);
        await later(150);
        expect(h.view.under(TARGET), 'by estimate').toBe(PLACE_TOP_GAP_PX + DESK);
        paint(h.view, 9);
        await later();
        expect(h.view.under(TARGET)).toBe(PLACE_TOP_GAP_PX);
        /* Done: the next pages are none of its business. */
        h.view.wheelTo(400);
        await later();
        paint(h.view, 20);
        await later();
        expect(h.view.scrollTop).toBe(400);
        h.dispose();
    });

    it('for a host that follows a link itself, as for a component', async () => {
        const h = mount(() => caretAt(TARGET));
        paint(h.view, 20);
        await goToPlace(current.engine as never, BOOKMARK);
        expect(h.view.under(TARGET)).toBe(PLACE_TOP_GAP_PX);
        h.dispose();
    });

    it('a scroll of the user after the click is the last word', async () => {
        const h = mount(() => caretAt(TARGET));
        paint(h.view, 20);
        const going = h.cmd.goToPlace(BOOKMARK);
        await later(1);
        h.view.wheelTo(120);
        await going;
        await later();
        expect(h.view.scrollTop).toBe(120);
        h.dispose();
    });

    it('a key pressed behind it is shown with the smallest scroll', async () => {
        const h = mount(() => caretAt(TARGET));
        paint(h.view, 20);
        await h.cmd.goToPlace(BOOKMARK);
        await later();
        const shown = h.view.scrollTop;
        /* The next lines are in view: nothing moves. */
        emit(caretAt(TARGET + LINE));
        await later();
        expect(h.view.scrollTop).toBe(shown);
        /* One below the lower edge comes in at that edge. */
        emit(caretAt(TARGET + VIEW));
        await later();
        expect(h.view.under(TARGET + VIEW)).toBe(VIEW - LINE - CARET_REVEAL_MARGIN_PX);
        h.dispose();
    });

    it('a comment, which its rail shows, and a place that is gone scroll nothing', async () => {
        let answer = caretAt(TARGET);
        const h = mount(() => answer);
        paint(h.view, 20);
        await h.cmd.goToPlace({ type: 'COMMENT', id: 3 });
        await later();
        expect(h.view.under(TARGET)).toBe(VIEW - LINE - CARET_REVEAL_MARGIN_PX);
        h.view.wheelTo(0);
        await later();
        answer = { type: 'ERROR', message: 'GoToPlace: no such place' } as unknown as Event;
        await h.cmd.goToPlace(BOOKMARK);
        await later();
        expect(h.view.scrollTop).toBe(0);
        h.dispose();
    });
});
