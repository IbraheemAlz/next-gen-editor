/* Issue #850 - `cmd.goToPage` through the caret reveal: the page is shown
 * from its top, once its paint has brought its geometry; a user scroll after
 * the command was sent wins, and a newer caret move ends the request.
 * Issue #1112 - other paper through it: the caret in view stays in view.
 *
 * The DOM is modelled, not mounted (the vitest harness has no DOM): a fake
 * viewport that records its own scroll events, and a page stack that grows
 * when the test paints. `useEngine` is mocked (`EngineProvider.tsx` is JSX the
 * node-side harness does not compile). Engine px = CSS px. */
import { createRoot } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event } from './types';
import { CARET_REVEAL_MARGIN_PX, PAGE_TOP_GAP_PX } from './caretReveal';

interface FakeEngine {
    renderer: string;
    listeners: Array<(e: Event) => void>;
    subscribe(fn: (e: Event) => void): () => void;
    dispatch: (cmd: { type: string; page?: number }) => Promise<Event>;
    /** Stamped by the reference client for every selection-moving command. */
    lastSelectionMoveSentAt?: number;
}
const current: { engine: FakeEngine } = { engine: undefined as unknown as FakeEngine };
vi.mock('./EngineProvider', () => ({
    useEngine: () => current.engine,
    useDocumentDefaults: () => undefined,
}));

const PAGE = 1000;
const STEP = 1060;
const FIRST_LINE = 96;
const CLIENT_H = 700;
const pageTop = (n: number): number => (n - 1) * STEP;

const POS = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
const selectionChanged = (y: number, extra: Record<string, unknown> = {}): Event =>
    ({
        type: 'SELECTION_CHANGED',
        range: { start: POS, end: POS },
        caret: { x: 90, y, w: 1, h: 20 },
        caret_page: Math.floor(y / STEP),
        rects: [],
        tab_stops: [],
        can_undo: false,
        can_redo: false,
        is_tracking_changes: false,
        field_code_view: false,
        document_revision: 1,
        zoom: 1,
        reveal_caret: true,
        ...extra,
    }) as unknown as Event;

/** What the engine paints with `count` pages laid out. */
const painted = (count: number, full = false): Event =>
    ({
        type: 'PAINTED',
        version: 1,
        paint_ms: 1,
        page_tops: Array.from({ length: count }, (_, i) => pageTop(i + 1)),
        page_heights: Array.from({ length: count }, () => PAGE),
        page_widths: Array.from({ length: count }, () => 800),
        estimated_document_height: 0,
        is_full_layout: full,
    }) as unknown as Event;

const emit = (e: Event): void => {
    for (const l of [...current.engine.listeners]) l(e);
};

/** A viewport whose writes to `scrollTop` clamp to the content it holds and
 *  fire ONE `scroll` event a task later, however many there were, as a
 *  browser's do. */
class FakeViewport {
    private y = 0;
    private scrolled = false;
    scrollLeft = 0;
    readonly clientWidth = 900;
    readonly clientHeight = CLIENT_H;
    readonly clientTop = 0;
    readonly clientLeft = 0;
    /** Pages whose cards are in the DOM. */
    pages = 1;
    readonly handlers = new Map<string, Array<(e: unknown) => void>>();
    get scrollHeight(): number {
        return pageTop(this.pages) + PAGE;
    }
    get scrollTop(): number {
        return this.y;
    }
    set scrollTop(v: number) {
        const next = Math.min(Math.max(0, v), Math.max(0, this.scrollHeight - CLIENT_H));
        if (next === this.y) return;
        this.y = next;
        if (this.scrolled) return;
        this.scrolled = true;
        setTimeout(() => {
            this.scrolled = false;
            this.fire('scroll');
        }, 0);
    }
    addEventListener(type: string, fn: (e: unknown) => void): void {
        this.handlers.set(type, [...(this.handlers.get(type) ?? []), fn]);
    }
    removeEventListener(type: string, fn: (e: unknown) => void): void {
        this.handlers.set(type, (this.handlers.get(type) ?? []).filter((h) => h !== fn));
    }
    fire(type: string): void {
        for (const h of this.handlers.get(type) ?? []) h({ target: this });
    }
    /** The user turns the wheel: the intent first, then the scroll. */
    wheelTo(y: number): void {
        this.fire('wheel');
        this.scrollTop = y;
    }
}

const later = async (ms = 30): Promise<void> => {
    await new Promise((resolve) => setTimeout(resolve, ms));
};

beforeEach(() => {
    vi.stubGlobal('requestAnimationFrame', (cb: () => void) => setTimeout(cb, 5));
    vi.stubGlobal('cancelAnimationFrame', (id: number) => clearTimeout(id));
});
afterEach(() => {
    vi.unstubAllGlobals();
});

/** Mount the reveal over a fake viewport; `answer` is the engine's reply to
 *  a `GO_TO_PAGE` or a turned page, sent through the event stream before the
 *  promise settles (the client's order). */
async function mount(answer: (page: number) => Event) {
    current.engine = {
        renderer: 'canvas2d',
        listeners: [],
        subscribe(fn) {
            current.engine.listeners.push(fn);
            return () => {};
        },
        dispatch: async (cmd) => {
            if (!['GO_TO_PAGE', 'SET_PAGE_ORIENTATION'].includes(cmd.type)) return { type: 'PONG' };
            if (cmd.type === 'GO_TO_PAGE') {
                current.engine.lastSelectionMoveSentAt = performance.now();
            }
            await later(2);
            const evt = answer(cmd.page ?? 0);
            emit(evt);
            return evt;
        },
    };
    const { createCaretReveal } = await import('./createCaretReveal');
    const { createEditorCommands } = await import('./createEditorCommands');
    const { createEditorState } = await import('./createEditorState');
    const viewport = new FakeViewport();
    return createRoot((dispose) => {
        createCaretReveal({
            viewport: () => viewport as unknown as HTMLElement,
            caretBox: (c) => ({
                top: c.y,
                left: c.x,
                width: c.w,
                height: c.h,
                /* Issue #845: its page card is not there yet. */
                estimated: c.y > viewport.scrollHeight,
            }),
        });
        return { viewport, cmd: createEditorCommands(), state: createEditorState(), dispose };
    });
}

/** The engine's `PAINTED` and the page cards it mounts, in that order. */
function paint(viewport: FakeViewport, count: number, full = false): void {
    emit(painted(count, full));
    viewport.pages = count;
}

const top = (page: number): number => pageTop(page) - PAGE_TOP_GAP_PX;

describe('goToPage through the caret reveal (#850)', () => {
    it('shows the page from its top, not the caret at the bottom edge', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 6);
        await h.cmd.goToPage(4);
        /* In the task that delivered the reply: no frame shows the minimal
           reveal first. */
        expect(h.viewport.scrollTop).toBe(top(4));
        await later();
        expect(h.viewport.scrollTop).toBe(top(4));
        h.dispose();
    });

    it('waits for the paint of a page this very command laid out', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 2);
        await h.cmd.goToPage(5);
        /* Longer than every frame / timer pass: only the paint itself can
           bring the page in now. */
        await later(150);
        expect(h.viewport.scrollTop).not.toBe(top(5));
        paint(h.viewport, 9);
        await later();
        expect(h.viewport.scrollTop).toBe(top(5));
        h.dispose();
    });

    it('is spent once the page is shown: a click and a repaint leave the view alone', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 6);
        await h.cmd.goToPage(5);
        await later();
        /* A click on the bottom of the page above, still in view: a pointer
           gesture never reveals. */
        emit(selectionChanged(pageTop(4) + PAGE - 10, { reveal_caret: false }));
        paint(h.viewport, 9);
        await later();
        expect(h.viewport.scrollTop).toBe(top(5));
        h.dispose();
    });

    it('scrolls back to the page when the caret already is on its first line', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 6);
        await h.cmd.goToPage(3);
        await later();
        h.viewport.wheelTo(0);
        await later();
        await h.cmd.goToPage(3);
        expect(h.viewport.scrollTop).toBe(top(3));
        h.dispose();
    });

    it('never undoes a scroll the user made after asking', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 6);
        const going = h.cmd.goToPage(5);
        h.viewport.wheelTo(120);
        await going;
        await later();
        expect(h.viewport.scrollTop).toBe(120);
        h.dispose();
    });

    it('a newer caret move ends a request that is still waiting for its paint', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 2);
        h.viewport.pages = 9; // the desk is as tall as the document will be
        await h.cmd.goToPage(5);
        /* The user types in the middle of page 2 before page 5 paints: that
           line is revealed, minimally, and page 2 does not jump to its top. */
        const line = pageTop(2) + 600;
        emit(selectionChanged(line, { document_revision: 2 }));
        await later();
        const minimal = line - CARET_REVEAL_MARGIN_PX;
        expect(h.viewport.scrollTop).toBe(minimal);
        paint(h.viewport, 9);
        await later();
        expect(h.viewport.scrollTop).toBe(minimal);
        h.dispose();
    });

    it('a refused page scrolls nothing', async () => {
        const h = await mount(
            () =>
                ({
                    type: 'ERROR',
                    message: 'GoToPage: there is no page 99, the document has 6 pages',
                    kind: 'OutOfRange',
                }) as unknown as Event,
        );
        paint(h.viewport, 6, true);
        emit(selectionChanged(FIRST_LINE));
        await later();
        const before = h.viewport.scrollTop;
        const evt = await h.cmd.goToPage(99);
        await later();
        expect(evt.type).toBe('ERROR');
        expect(h.viewport.scrollTop).toBe(before);
        h.dispose();
    });
});

describe('what an input method composes (#132)', () => {
    /** The engine's answer to `UPDATE_COMPOSITION`, with the caret behind the
     *  composed text at `y`, or without one. */
    const composed = (y?: number): Event =>
        ({
            type: 'COMPOSITION_UPDATED',
            at: POS,
            text: 'text',
            ...(y === undefined ? {} : { caret_behind: { x: 90, y, w: 1, h: 20 } }),
        }) as unknown as Event;

    it('stays in view while it grows, and a scroll of the user holds until it grows again', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 3);
        emit(selectionChanged(CLIENT_H - 60));
        await later();
        expect(h.viewport.scrollTop).toBe(0);

        /* It reaches the next line, half below the edge of the window. */
        emit(composed(CLIENT_H - 10));
        expect(h.state.caret()?.y).toBe(CLIENT_H - 10);
        const shown = h.viewport.scrollTop;
        expect(shown).toBe(10 + CARET_REVEAL_MARGIN_PX);
        await later();

        h.viewport.wheelTo(400);
        await later();
        emit(composed(CLIENT_H - 10));
        emit(composed());
        await later();
        expect(h.viewport.scrollTop, 'the caret did not move').toBe(400);
        expect(h.state.caret()?.y).toBe(CLIENT_H - 10);
        emit(composed(CLIENT_H + 900));
        await later();
        expect(h.viewport.scrollTop).toBe(920 + CARET_REVEAL_MARGIN_PX);
        h.dispose();
    });
});

describe('other paper through the caret reveal (#1112)', () => {
    /** The caret's line before and behind the turn of the page. */
    const [LINE, TURNED] = [pageTop(20) + 500, pageTop(25) + 140];
    /** The document changed, and no caret moved by a key. */
    const NEW_PAPER = { reveal_caret: false, document_revision: 2 };
    /** 40 pages, the caret on page 20 and in the middle of the window. */
    const onPage20 = async (answer = selectionChanged(TURNED, NEW_PAPER)) => {
        const h = await mount(() => answer);
        paint(h.viewport, 40);
        emit(selectionChanged(LINE));
        await later();
        h.viewport.wheelTo(LINE - 300);
        await later();
        return h;
    };

    it('the caret stays at its height in the window', async () => {
        const h = await onPage20();
        await h.cmd.setPageOrientationAtCaret('Landscape');
        /* Its new place, between the old pages: nothing to go by yet. */
        expect(h.viewport.scrollTop).toBe(LINE - 300);
        paint(h.viewport, 50);
        await later();
        expect(h.viewport.scrollTop).toBe(TURNED - 300);
        /* And it is done: the next paint is none of its business. */
        h.viewport.scrollTop = 0;
        paint(h.viewport, 50);
        await later();
        expect(h.viewport.scrollTop).toBe(0);
        h.dispose();
    });

    it('a scroll of the browser itself, on pages of another height, is not the user', async () => {
        const h = await onPage20();
        await h.cmd.setPageOrientationAtCaret('Landscape');
        h.viewport.scrollTop = LINE - 700;
        await later();
        paint(h.viewport, 50);
        await later();
        expect(h.viewport.scrollTop).toBe(TURNED - 300);
        h.dispose();
    });

    it('waits for the card of the page the caret is on now', async () => {
        const h = await onPage20();
        await h.cmd.setPageOrientationAtCaret('Landscape');
        paint(h.viewport, 22);
        await later();
        expect(h.viewport.scrollTop).toBe(LINE - 300);
        paint(h.viewport, 50);
        await later();
        expect(h.viewport.scrollTop).toBe(TURNED - 300);
        h.dispose();
    });

    it('holds it over the zoom that "Fit width" asks for on the new paper', async () => {
        const h = await onPage20();
        await h.cmd.setPageOrientationAtCaret('Landscape');
        /* The paper is painted, and the wider page asks for a zoom. */
        emit(painted(50));
        await h.cmd.setZoom(0.75);
        h.viewport.pages = 50;
        await later();
        expect(h.viewport.scrollTop).toBe(LINE - 300);
        /* A paint in front of the zoom's, as when more pages are laid out. */
        paint(h.viewport, 51);
        await later(140);
        expect(h.viewport.scrollTop).toBe(TURNED - 300);
        emit(selectionChanged(TURNED * 0.75, { ...NEW_PAPER, zoom: 0.75 }));
        paint(h.viewport, 51);
        await later();
        expect(h.viewport.scrollTop).toBe(TURNED * 0.75 - 300);
        /* Done: a zoom of the user's own is anchored like any other. */
        await h.cmd.setZoom(1);
        emit(selectionChanged(TURNED, NEW_PAPER));
        paint(h.viewport, 51);
        await later();
        expect(h.viewport.scrollTop).toBe(TURNED * 0.75 - 300);
        h.dispose();
    });

    it('holds it however long the engine lays out the pages for that zoom', async () => {
        const real = performance.now.bind(performance);
        for (const [untilAnswer, untilPaint, to] of [
            [4000, 0, TURNED * 0.75 - 300],
            /* A paint that belongs to something else by then. */
            [0, 4000, LINE - 300],
        ] as const) {
            const h = await onPage20();
            await h.cmd.setPageOrientationAtCaret('Landscape');
            let ahead = 0;
            const clock = vi.spyOn(performance, 'now').mockImplementation(() => real() + ahead);
            const zoomed = h.cmd.setZoom(0.75);
            ahead += untilAnswer;
            emit(selectionChanged(TURNED * 0.75, { ...NEW_PAPER, zoom: 0.75 }));
            await zoomed;
            ahead += untilPaint;
            paint(h.viewport, 50);
            await later();
            expect(h.viewport.scrollTop).toBe(to);
            clock.mockRestore();
            h.dispose();
        }
    });

    it('the page stands still when the caret is in the window as before', async () => {
        /* From the head of column 2 into the middle of a wider column 1. */
        const h = await onPage20(selectionChanged(LINE + 150, NEW_PAPER));
        await h.cmd.setPageOrientationAtCaret('Landscape');
        paint(h.viewport, 40);
        await later();
        expect(h.viewport.scrollTop).toBe(LINE - 300);
        h.dispose();
    });

    it('a caret one had scrolled away from is not fetched', async () => {
        const h = await onPage20();
        h.viewport.wheelTo(120);
        await later();
        await h.cmd.setPageOrientationAtCaret('Landscape');
        paint(h.viewport, 50);
        await later();
        expect(h.viewport.scrollTop).toBe(120);
        h.dispose();
    });

    it('never undoes a scroll the user made after asking', async () => {
        const h = await onPage20();
        const turning = h.cmd.setPageOrientationAtCaret('Landscape');
        h.viewport.wheelTo(120);
        await turning;
        paint(h.viewport, 50);
        await later();
        expect(h.viewport.scrollTop).toBe(120);
        h.dispose();
    });

    it('the paper the page had, or a refusal, leaves nothing behind', async () => {
        const refusal = {
            type: 'ERROR',
            message: 'the document is protected',
            kind: 'Protected',
        } as unknown as Event;
        for (const answer of [selectionChanged(LINE, { reveal_caret: false }), refusal]) {
            const h = await onPage20(answer);
            await h.cmd.setPageOrientationAtCaret('Landscape');
            /* A click into another page, and a paint of something else. */
            emit(selectionChanged(TURNED, { reveal_caret: false }));
            paint(h.viewport, 50);
            await later();
            expect(h.viewport.scrollTop).toBe(LINE - 300);
            h.dispose();
        }
    });
});

describe('text that an edit leaves selected (#1451)', () => {
    const line = (y: number) => ({ x: 90, y, w: 400, h: 20 });
    const FIRST = pageTop(2) + FIRST_LINE;
    const END = pageTop(9) + 500;
    /** Two pages down in a text of ten, all of page 2 to 9 selected. */
    const selected = async (extra: Record<string, unknown>) => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        paint(h.viewport, 10);
        emit(selectionChanged(pageTop(4), { reveal_caret: false }));
        h.viewport.wheelTo(pageTop(4));
        await later();
        emit(selectionChanged(END, { rects: [line(FIRST), line(END)], ...extra }));
        await later(150);
        return h;
    };

    it('leaves the view on the part it shows, when it was an Undo or a sort', async () => {
        const h = await selected({ document_revision: 2 });
        expect(h.viewport.scrollTop).toBe(pageTop(4));
        h.dispose();
    });

    it('goes to its end when a key selected it', async () => {
        const h = await selected({ document_revision: 1 });
        expect(h.viewport.scrollTop).toBe(END + 20 + CARET_REVEAL_MARGIN_PX - CLIENT_H);
        h.dispose();
    });

    it('goes to where it begins when nothing of it shows', async () => {
        const rects = [line(pageTop(6)), line(END)];
        const h = await selected({ document_revision: 2, rects });
        expect(h.viewport.scrollTop).toBe(pageTop(6) + 20 + CARET_REVEAL_MARGIN_PX - CLIENT_H);
        /* The next letter is typed at a caret again. */
        emit(selectionChanged(END, { document_revision: 3 }));
        expect(h.viewport.scrollTop).toBe(END + 20 + CARET_REVEAL_MARGIN_PX - CLIENT_H);
        h.dispose();
    });
});

describe('pageCount() / caretPage() (#850)', () => {
    it('counts the pages laid out so far and says whether that is all of them', async () => {
        const h = await mount((p) => selectionChanged(pageTop(p) + FIRST_LINE));
        expect(h.state.pageCount()).toBeUndefined();
        expect(h.state.caretPage()).toBeUndefined();
        emit(selectionChanged(FIRST_LINE));
        paint(h.viewport, 3);
        expect(h.state.pageCount()).toEqual({ laid: 3, complete: false });
        expect(h.state.caretPage()).toBe(1);
        emit(selectionChanged(pageTop(3) + FIRST_LINE));
        expect(h.state.caretPage()).toBe(3);
        paint(h.viewport, 12, true);
        expect(h.state.pageCount()).toEqual({ laid: 12, complete: true });
        /* An equal count is the same value: a counter does not re-render on
           every keystroke's paint. */
        const same = h.state.pageCount();
        paint(h.viewport, 12, true);
        expect(h.state.pageCount()).toBe(same);
        h.dispose();
    });
});
