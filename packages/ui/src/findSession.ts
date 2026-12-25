/**
 * findSession — what the Navigation pane is looking for, and what came of it
 * (issue #845). One per engine: the pane and the highlight overlay of every
 * page share it. Rules only, no DOM.
 *
 * The engine does the finding. Every request carries the query and is read
 * against the document as it is when it arrives, so nothing here remembers a
 * position; which match is the current one is the engine's to say.
 *
 * - A text typed into the box selects its first match from where the
 *   selection is. While a search is on its way the next one waits, and only
 *   the newest text is asked for: a long document never queues a search per
 *   letter. A step (Enter) first sends the text that is still waiting, so
 *   fast typing ends on the same match as slow typing.
 * - After an edit in the document the highlights follow at once (they cost
 *   the pages on screen), the count once the typing pauses.
 * - After "Replace All" nothing is highlighted and the pane says what was
 *   done, until something else happens.
 * - Ctrl+Z in the pane takes back the last thing done there: a replacement, or
 *   else what was typed in a box, which is the browser's.
 */
import { batch, createRoot, createSignal, onCleanup, type Accessor, type Signal } from 'solid-js';
import { deviceRatioFor } from '@nge/core';
import type {
    EditorCommands,
    EngineHandle,
    Event,
    FindQuery,
    FindRow,
    LogicalRange,
    MatchTarget,
    Rect,
} from '@nge/core';

export type NavigationTab = 'headings' | 'find' | 'replace';

export interface FindOptions {
    matchCase: boolean;
    wholeWords: boolean;
    /** Arabic vowel marks count. */
    matchHarakat: boolean;
    /** The forms of alef, ya / alef maqsura and ta marbuta / ha are one. */
    sameLetters: boolean;
}

export type FindPort = Pick<
    EditorCommands,
    | 'getFindSeed'
    | 'find'
    | 'getFindHighlights'
    | 'goToMatch'
    | 'replaceMatch'
    | 'replaceAllMatches'
    | 'undo'
    | 'redo'
>;

export interface FindResults {
    count: number;
    /** The match gone to, else the first the selection covers. */
    current: number | undefined;
    /** `rows[0]` is match number `firstRow`. */
    firstRow: number;
    rows: readonly FindRow[];
    revision: number;
}

/** Where a match is on a page. */
export interface Highlight extends Rect {
    /** Of the match gone to, where the selection does not show which it is: it
     *  covers a whole field, and the match is some of its text. */
    current: boolean;
}

interface PageHighlights {
    /** Device px from each page's top left, painted at `zoom`. */
    pages: ReadonlyMap<number, readonly Highlight[]>;
    zoom: number;
}

export interface ReplaceOutcome {
    from: string;
    to: string;
    replaced: number;
    skipped: number;
}

export interface FindSession {
    /** The open tab; `undefined` = the pane is closed. */
    tab: Accessor<NavigationTab | undefined>;
    text: Accessor<string>;
    replacement: Accessor<string>;
    options: Accessor<FindOptions>;
    results: Accessor<FindResults | undefined>;
    /** The matches to draw on `page`, in CSS px from its top left at
     *  `dpr` device px per CSS px; not the one that is the document's
     *  selection. Reactive. */
    highlights(page: number, dpr: number): Highlight[];
    outcome: Accessor<ReplaceOutcome | undefined>;
    /** Moves when the search box should take the focus. */
    focusWanted: Accessor<number>;
    /** Change the tab (opening the pane). */
    show(tab: NavigationTab): void;
    /** Open the pane to type in its box: it takes the focus, and starts with
     *  the selected words if there are a few. `keep`: with the text that is
     *  in it, if there is any (the shortcut was pressed in the pane). */
    open(tab: NavigationTab, keep?: boolean): void;
    close(): void;
    type(text: string): void;
    setReplacement(text: string): void;
    setOption(name: keyof FindOptions, on: boolean): void;
    step(to: 'NEXT' | 'PREVIOUS'): void;
    goTo(index: number): void;
    /** Bring the rows from match `first` on. */
    showRows(first: number): void;
    replace(): void;
    replaceAll(): void;
    /** Ctrl+Z or Ctrl+Y was pressed in the pane. Whether it was about a
     *  replacement; else it is about the box it was pressed in. */
    history(to: 'undo' | 'redo'): boolean;
    /** The document's text changed. */
    documentChanged(): void;
    /** The selection moved. */
    selectionChanged(): void;
    /** The pages were painted again: what is where may have moved. */
    painted(): void;
    pageVisible(page: number, visible: boolean): void;
}

export interface FindSessionDeps {
    port: FindPort;
    zoom: () => number;
    selection: () => LogicalRange | undefined;
    /** Where the selection is drawn: document device px. */
    selectionRects: () => readonly Rect[];
    /** Each page's top, in the same units. */
    pageTops: () => readonly number[];
    /** Scroll the selection into view: a step that lands on the match that
     *  is selected already moves nothing, and may be out of sight. */
    reveal: () => void;
}

/** Rows of the list at a time. */
export const ROWS = 100;
/** How long the document has to rest before its matches are counted again. */
export const SETTLE_MS = 200;

/** The first row of the part of the list that shows `match`. */
const pageOf = (match: number): number => Math.floor(match / ROWS) * ROWS;

const NO_OPTIONS: FindOptions = {
    matchCase: false,
    wholeWords: false,
    matchHarakat: false,
    sameLetters: false,
};

export function createFindSession(deps: FindSessionDeps): FindSession {
    const { port } = deps;
    const [tab, setTab] = createSignal<NavigationTab | undefined>(undefined);
    const [text, setText] = createSignal('');
    const [replacement, setReplacement] = createSignal('');
    const [options, setOptions] = createSignal<FindOptions>(NO_OPTIONS);
    const [results, setResults] = createSignal<FindResults | undefined>(undefined);
    const [drawn, setDrawn] = createSignal<PageHighlights | undefined>(undefined);
    const [outcome, setOutcome] = createSignal<ReplaceOutcome | undefined>(undefined);
    const [focusWanted, setFocusWanted] = createSignal(0);

    /* Counts what the user asked for; a reply to an older question is
       dropped. */
    let asked = 0;
    let searching = false;
    let searchWanted = false;
    /* The text changed and its first match has not been asked for. */
    let moveWanted = false;
    let firstRow = 0;
    let drawing = false;
    let drawWanted = false;
    /* Commands of ours that move the selection or edit, not answered yet:
       their effects are no news. */
    let own = 0;
    /* The document as the last answer saw it; the replacements since something
       was typed in a box, each a step of the document's history, and those
       that Ctrl+Z took back. */
    let revision: number | undefined;
    let made = 0;
    let takenBack = 0;
    let settle: ReturnType<typeof setTimeout> | undefined;
    let shown: ReturnType<typeof setTimeout> | undefined;
    const visible = new Set<number>();

    const query = (): FindQuery | undefined => {
        const t = tab();
        if ((t !== 'find' && t !== 'replace') || text() === '') return undefined;
        const o = options();
        return {
            text: text(),
            match_case: o.matchCase,
            whole_words: o.wholeWords,
            match_harakat: o.matchHarakat,
            same_letters: o.sameLetters,
        };
    };

    const quietly = async (reply: Promise<Event>): Promise<Event | undefined> => {
        try {
            return await reply;
        } catch {
            /* The engine stopped; its recovery asks again. */
            return undefined;
        }
    };

    const mine = async (reply: Promise<Event>): Promise<Event | undefined> => {
        own += 1;
        const evt = await quietly(reply);
        own -= 1;
        if (evt?.type === 'SELECTION_CHANGED') {
            /* The same text again was replaced and is no edit. */
            if (evt.replaced?.replaced && evt.document_revision !== revision) {
                made += 1;
                takenBack = 0;
            }
            revision = evt.document_revision;
        }
        return evt;
    };

    /** The last thing done is something else than a replacement. */
    const otherwise = (): void => {
        made = 0;
        takenBack = 0;
    };

    const go = (q: FindQuery, to: MatchTarget): void => {
        const before = JSON.stringify(deps.selection());
        void mine(port.goToMatch(q, to)).then((evt) => {
            if (evt?.type === 'SELECTION_CHANGED' && JSON.stringify(evt.range) === before) {
                deps.reveal();
            }
        });
    };

    /** Send the move the typed text is waiting for. */
    const flushMove = (q: FindQuery): void => {
        if (!moveWanted) return;
        moveWanted = false;
        void mine(port.goToMatch(q, { type: 'FROM_SELECTION' }));
    };

    const clear = (): void => {
        batch(() => {
            setResults(undefined);
            setDrawn(undefined);
        });
    };

    const search = (): void => {
        if (searching || !searchWanted) return;
        searchWanted = false;
        const q = query();
        if (q === undefined || outcome() !== undefined) return;
        flushMove(q);
        const at = asked;
        searching = true;
        void quietly(port.find(q, firstRow, ROWS)).then((evt) => {
            searching = false;
            if (evt?.type === 'FIND_RESULTS' && at === asked) found(evt);
            search();
        });
        draw();
    };

    const listFrom = (row: number): void => {
        if (row === firstRow) return;
        firstRow = row;
        searchWanted = true;
    };

    const found = (evt: Extract<Event, { type: 'FIND_RESULTS' }>): void => {
        revision = evt.document_revision;
        if (evt.count > 0 && evt.first_row >= evt.count) {
            /* There are fewer matches now than the list was scrolled past
               (an undo, another document): the reply has no rows. */
            listFrom(pageOf(evt.count - 1));
            return;
        }
        const before = results();
        /* The same rows: the list keeps its elements (and its focus). Told by
           what they say: Alt+F9 changes them and no revision. */
        const same =
            before !== undefined && JSON.stringify(before.rows) === JSON.stringify(evt.rows);
        setResults({
            count: evt.count,
            current: evt.current,
            firstRow: evt.first_row,
            rows: same ? before.rows : evt.rows,
            revision: evt.document_revision,
        });
        if (evt.current !== undefined && evt.current !== before?.current) {
            listFrom(pageOf(evt.current));
        }
    };

    /** The user asked for something else. */
    const ask = (): void => {
        asked += 1;
        clearTimeout(settle);
        searchWanted = true;
        drawWanted = true;
        if (query() === undefined) {
            moveWanted = false;
            clear();
            return;
        }
        search();
    };

    const draw = (): void => {
        if (drawing || !drawWanted) return;
        drawWanted = false;
        const q = query();
        if (q === undefined || outcome() !== undefined || visible.size === 0) {
            setDrawn(undefined);
            return;
        }
        const at = asked;
        drawing = true;
        void quietly(port.getFindHighlights(q, Math.min(...visible), Math.max(...visible))).then(
            (evt) => {
                drawing = false;
                if (
                    evt?.type === 'FIND_HIGHLIGHTS' &&
                    at === asked &&
                    outcome() === undefined
                ) {
                    const drawnAs = (rects: readonly Rect[], current: boolean): Highlight[] =>
                        rects.map((r) => ({ ...r, current }));
                    setDrawn({
                        pages: new Map(
                            evt.pages.map((p) => [
                                p.page,
                                [...drawnAs(p.rects, false), ...drawnAs(p.current ?? [], true)],
                            ]),
                        ),
                        zoom: deps.zoom(),
                    });
                }
                draw();
            },
        );
    };

    const redraw = (): void => {
        drawWanted = true;
        draw();
    };

    const searchSoon = (): void => {
        clearTimeout(settle);
        settle = setTimeout(() => {
            searchWanted = true;
            search();
        }, SETTLE_MS);
    };

    /** Forget what "Replace All" said. */
    const resume = (): void => {
        setOutcome(undefined);
    };

    return {
        tab,
        text,
        replacement,
        options,
        results,
        outcome,
        focusWanted,
        highlights(page, dpr) {
            const now = drawn();
            const here = now?.pages.get(page);
            if (now === undefined || here === undefined) return [];
            const top = deps.pageTops()[page] ?? 0;
            const selected = deps.selectionRects();
            const isSelected = (r: Rect): boolean =>
                selected.some(
                    (s) =>
                        Math.abs(s.x - r.x) < 1 &&
                        Math.abs(s.y - top - r.y) < 1 &&
                        Math.abs(s.w - r.w) < 1,
                );
            /* Drawn for the zoom they were asked at: they follow the page
               until the new ones are here. */
            const ratio = (deviceRatioFor(now.zoom, dpr) * now.zoom) / deps.zoom();
            return here
                .filter((r) => !isSelected(r))
                .map((r) => ({
                    x: r.x / ratio,
                    y: r.y / ratio,
                    w: r.w / ratio,
                    h: r.h / ratio,
                    current: r.current,
                }));
        },
        show(next) {
            batch(() => {
                setTab(next);
                resume();
            });
            ask();
        },
        open(next, keep = false) {
            batch(() => {
                setTab(next);
                resume();
            });
            setFocusWanted((n) => n + 1);
            if (keep && text() !== '') {
                ask();
                return;
            }
            asked += 1;
            const at = asked;
            void quietly(port.getFindSeed()).then((evt) => {
                /* Typed in the meantime: that is what is looked for. */
                if (at !== asked) return;
                const seed = evt?.type === 'FIND_SEED' ? evt.text : undefined;
                if (seed !== undefined && seed !== '') {
                    setText(seed);
                    firstRow = 0;
                    moveWanted = true;
                }
                ask();
            });
        },
        close() {
            setTab(undefined);
            otherwise();
            resume();
            ask();
        },
        type(next) {
            otherwise();
            batch(() => {
                setText(next);
                resume();
            });
            firstRow = 0;
            moveWanted = true;
            ask();
        },
        setReplacement(next) {
            otherwise();
            setReplacement(next);
        },
        setOption(name, on) {
            batch(() => {
                setOptions((o) => ({ ...o, [name]: on }));
                resume();
            });
            firstRow = 0;
            moveWanted = true;
            ask();
        },
        step(to) {
            const q = query();
            if (q === undefined) return;
            resume();
            flushMove(q);
            go(q, { type: to });
            ask();
        },
        goTo(index) {
            const q = query();
            if (q === undefined) return;
            flushMove(q);
            go(q, { type: 'INDEX', index });
            ask();
        },
        showRows(first) {
            firstRow = Math.max(0, first);
            ask();
        },
        replace() {
            const q = query();
            if (q === undefined) return;
            resume();
            flushMove(q);
            void mine(port.replaceMatch(q, replacement()));
            go(q, { type: 'NEXT' });
            ask();
        },
        replaceAll() {
            const q = query();
            if (q === undefined) return;
            const to = replacement();
            resume();
            moveWanted = false;
            asked += 1;
            const at = asked;
            clearTimeout(settle);
            void mine(port.replaceAllMatches(q, to)).then((evt) => {
                if (at !== asked) return;
                if (evt?.type === 'SELECTION_CHANGED' && evt.replaced !== undefined) {
                    batch(() => {
                        setOutcome({ from: q.text, to, ...evt.replaced! });
                        clear();
                    });
                } else {
                    ask();
                }
            });
        },
        history(to) {
            if ((to === 'undo' ? made : takenBack) === 0) return false;
            const by = to === 'undo' ? -1 : 1;
            made += by;
            takenBack -= by;
            resume();
            void mine(port[to]());
            ask();
            return true;
        },
        documentChanged() {
            if (own === 0) otherwise();
            if (query() === undefined) return;
            if (own === 0) {
                resume();
                searchSoon();
            }
            redraw();
        },
        selectionChanged() {
            if (query() === undefined || own > 0) return;
            searchSoon();
            /* The one pointed out was that of another selection. */
            const pages = [...(drawn()?.pages.values() ?? [])];
            if (pages.some((rects) => rects.some((r) => r.current))) redraw();
        },
        painted() {
            if (query() !== undefined) redraw();
        },
        pageVisible(page, on) {
            if (on === visible.has(page)) return;
            if (on) visible.add(page);
            else visible.delete(page);
            /* A jump reports the pages it left and reached one by one. */
            if (on && query() !== undefined) {
                clearTimeout(shown);
                shown = setTimeout(redraw, 0);
            }
        },
    };
}

const sessions = new WeakMap<EngineHandle, Signal<FindSession | undefined>>();

function slot(engine: EngineHandle): Signal<FindSession | undefined> {
    let signal = sessions.get(engine);
    if (signal === undefined) {
        signal = createRoot(() => createSignal<FindSession | undefined>(undefined));
        sessions.set(engine, signal);
    }
    return signal;
}

/** The session of the mounted Navigation pane, if there is one. */
export function findSessionOf(engine: EngineHandle): Accessor<FindSession | undefined> {
    return slot(engine)[0];
}

/** Make `session` the engine's for as long as the calling component lives. */
export function provideFindSession(engine: EngineHandle, session: FindSession): void {
    const set = slot(engine)[1];
    set(session);
    onCleanup(() => set(undefined));
}
