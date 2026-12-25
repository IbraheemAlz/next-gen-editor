import { createRoot } from 'solid-js';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event, FindQuery, LogicalRange, Rect } from '@nge/core';
import { createFindSession, ROWS, SETTLE_MS, type FindPort, type FindSession } from './findSession';

/* Issue #845 — the bookkeeping of the Navigation pane against an engine that
 * answers when the test says so. */

/** The parts of a reply the session reads. */
type Reply = { type: Event['type'] } & Record<string, unknown>;

interface Sent {
    what: keyof FindPort;
    args: unknown[];
    answer(evt: Reply): Promise<void>;
    fail(): Promise<void>;
}

const at = (offset: number): LogicalRange => {
    const pos = { path: { steps: [{ kind: 'BLOCK' as const, idx: 0 }] }, offset };
    return { start: pos, end: pos };
};

describe('findSession', () => {
    let sent: Sent[];
    let session: FindSession;
    let selection: LogicalRange;
    let selected: Rect[];
    let zoom: number;
    let reveals: number;
    let dispose: () => void;

    const of = (what: Sent['what']): Sent[] => sent.filter((s) => s.what === what);
    const last = (what: Sent['what']): Sent => of(what)[of(what).length - 1]!;
    const texts = (what: Sent['what']): string[] =>
        of(what).map((s) => (s.args[0] as FindQuery).text);
    const results = (count: number, current?: number, first_row = 0): Reply => ({
        type: 'FIND_RESULTS',
        count,
        current,
        first_row,
        rows: [],
        document_revision: 1,
    });
    const moved = (range = at(1), more = {}): Reply => ({
        type: 'SELECTION_CHANGED',
        range,
        ...more,
    });

    beforeEach(() => {
        vi.useFakeTimers();
        sent = [];
        selection = at(0);
        selected = [];
        zoom = 1;
        reveals = 0;
        const call =
            (what: Sent['what']) =>
            (...args: unknown[]) =>
                new Promise<Event>((resolve, reject) => {
                    const flush = async () => {
                        for (let i = 0; i < 5; i++) await Promise.resolve();
                    };
                    sent.push({
                        what,
                        args,
                        answer: (evt) => (resolve(evt as unknown as Event), flush()),
                        fail: () => (reject(new Error('stopped')), flush()),
                    });
                });
        const port: FindPort = {
            getFindSeed: call('getFindSeed'),
            find: call('find'),
            getFindHighlights: call('getFindHighlights'),
            goToMatch: call('goToMatch'),
            replaceMatch: call('replaceMatch'),
            replaceAllMatches: call('replaceAllMatches'),
            undo: call('undo'),
            redo: call('redo'),
        };
        session = createRoot((end) => {
            dispose = end;
            return createFindSession({
                port,
                zoom: () => zoom,
                selection: () => selection,
                selectionRects: () => selected,
                pageTops: () => [0, 1000],
                reveal: () => (reveals += 1),
            });
        });
    });
    afterEach(() => {
        dispose();
        vi.useRealTimers();
    });

    it('asks only for the newest text while a search is on its way', async () => {
        session.show('find');
        for (const text of ['c', 'ca', 'cat', 'cats']) session.type(text);
        expect(texts('find')).toEqual(['c']);
        await last('find').answer(results(9, 0));
        expect(session.results(), 'an answer to an older text is dropped').toBeUndefined();
        expect(texts('find')).toEqual(['c', 'cats']);
        await last('find').answer(results(2, 0));
        expect(session.results()?.count).toBe(2);
        expect(texts('goToMatch'), 'each text asked for selects its first match').toEqual([
            'c',
            'cats',
        ]);
    });

    it('sends the waiting text before a step', () => {
        session.show('find');
        session.type('c');
        session.type('cat');
        session.step('NEXT');
        session.step('PREVIOUS');
        expect(of('goToMatch').map((s) => [(s.args[0] as FindQuery).text, s.args[1]])).toEqual([
            ['c', { type: 'FROM_SELECTION' }],
            ['cat', { type: 'FROM_SELECTION' }],
            ['cat', { type: 'NEXT' }],
            ['cat', { type: 'PREVIOUS' }],
        ]);
    });

    it('reveals a match that is selected already', async () => {
        session.show('find');
        session.type('cat');
        selection = at(3);
        session.step('NEXT');
        await last('goToMatch').answer(moved(at(3)));
        expect(reveals).toBe(1);
        session.step('NEXT');
        await last('goToMatch').answer(moved(at(8)));
        expect(reveals, 'one that moves the selection is revealed by it').toBe(1);
    });

    it('starts with the selected words, unless something was typed meanwhile', async () => {
        session.open('find');
        expect(session.focusWanted()).toBe(1);
        await last('getFindSeed').answer({ type: 'FIND_SEED', text: 'cat' });
        expect(session.text()).toBe('cat');
        expect(texts('find')).toEqual(['cat']);

        session.open('replace');
        session.type('dog');
        await last('getFindSeed').answer({ type: 'FIND_SEED', text: 'cat' });
        expect(session.text()).toBe('dog');

        session.open('find');
        await last('getFindSeed').answer({ type: 'FIND_SEED' });
        expect(session.text(), 'nothing selected: the last search').toBe('dog');

        const seeds = of('getFindSeed').length;
        session.open('replace', true);
        expect(session.text(), 'from inside the pane: what is in the box').toBe('dog');
        expect(of('getFindSeed')).toHaveLength(seeds);
    });

    it('counts again once typing in the document pauses, and draws at once', async () => {
        session.pageVisible(0, true);
        session.show('find');
        session.type('cat');
        await last('goToMatch').answer(moved());
        await last('find').answer(results(2, 0));
        await last('getFindHighlights').answer({
            type: 'FIND_HIGHLIGHTS',
            pages: [{ page: 0, rects: [{ x: 1, y: 2, w: 3, h: 4 }], current: [] }],
        });
        expect(session.highlights(0, 1)).toHaveLength(1);
        const [searches, drawings] = [of('find').length, of('getFindHighlights').length];
        session.documentChanged();
        expect(of('getFindHighlights')).toHaveLength(drawings + 1);
        vi.advanceTimersByTime(SETTLE_MS - 1);
        session.documentChanged();
        vi.advanceTimersByTime(SETTLE_MS - 1);
        expect(of('find')).toHaveLength(searches);
        vi.advanceTimersByTime(1);
        expect(of('find')).toHaveLength(searches + 1);
    });

    it('draws the matches of a page but the selected one, at the zoom of the page', async () => {
        session.pageVisible(1, true);
        session.show('find');
        session.type('cat');
        await last('getFindHighlights').answer({
            type: 'FIND_HIGHLIGHTS',
            pages: [
                {
                    page: 1,
                    rects: [
                        { x: 10, y: 20, w: 30, h: 16 },
                        { x: 80, y: 20, w: 30, h: 16 },
                    ],
                    current: [],
                },
            ],
        });
        expect(last('getFindHighlights').args.slice(1), 'the pages on screen').toEqual([1, 1]);
        selected = [{ x: 10, y: 1020, w: 30, h: 20 }];
        expect(session.highlights(1, 1)).toEqual([
            { x: 80, y: 20, w: 30, h: 16, current: false },
        ]);
        expect(session.highlights(1, 2), 'two device px to a CSS px').toEqual([
            { x: 40, y: 10, w: 15, h: 8, current: false },
        ]);
        expect(session.highlights(0, 1)).toEqual([]);
        zoom = 2;
        expect(session.highlights(1, 1), 'until they are asked for again').toEqual([
            { x: 160, y: 40, w: 60, h: 32, current: false },
        ]);
    });

    it('points out the current match in a field until the selection is another one', async () => {
        session.pageVisible(0, true);
        session.show('find');
        session.type('cat');
        await last('goToMatch').answer(moved());
        await last('find').answer(results(2, 1));
        await last('getFindHighlights').answer({
            type: 'FIND_HIGHLIGHTS',
            pages: [
                {
                    page: 0,
                    rects: [{ x: 10, y: 20, w: 30, h: 16 }],
                    current: [{ x: 80, y: 20, w: 30, h: 16 }],
                },
            ],
        });
        /* The whole field is selected: neither match is the selection. */
        selected = [{ x: 10, y: 20, w: 100, h: 16 }];
        expect(session.highlights(0, 1)).toEqual([
            { x: 10, y: 20, w: 30, h: 16, current: false },
            { x: 80, y: 20, w: 30, h: 16, current: true },
        ]);
        const drawings = of('getFindHighlights').length;
        session.selectionChanged();
        expect(of('getFindHighlights'), 'at once').toHaveLength(drawings + 1);
    });

    it('its own moves are no news', async () => {
        session.show('find');
        session.type('cat');
        session.selectionChanged();
        await last('goToMatch').answer(moved());
        await last('find').answer(results(2, 0));
        vi.advanceTimersByTime(SETTLE_MS * 2);
        expect(of('find')).toHaveLength(1);
        session.selectionChanged();
        vi.advanceTimersByTime(SETTLE_MS);
        expect(of('find'), 'a click in the document is').toHaveLength(2);
    });

    it('follows the current match to its part of a long list', async () => {
        session.show('find');
        session.type('cat');
        await last('find').answer(results(950, 420));
        expect(last('find').args.slice(1)).toEqual([Math.floor(420 / ROWS) * ROWS, ROWS]);
        await last('find').answer(results(950, 420, 400));
        expect(session.results()?.firstRow).toBe(400);
        const asked = of('find').length;
        session.showRows(500);
        await last('find').answer(results(950, 420, 500));
        expect(of('find'), 'and lets the user look elsewhere').toHaveLength(asked + 1);
        expect(session.results()?.firstRow).toBe(500);
    });

    it('lists the last matches when there are fewer than the list was scrolled past', async () => {
        session.show('find');
        session.type('cat');
        await last('goToMatch').answer(moved());
        await last('find').answer(results(300));
        session.showRows(200);
        await last('find').answer(results(300, undefined, 200));
        session.documentChanged();
        vi.advanceTimersByTime(SETTLE_MS);
        /* The engine answers a first row past the end with the end. */
        await last('find').answer(results(140, undefined, 140));
        expect(last('find').args.slice(1)).toEqual([ROWS, ROWS]);
        const asked = of('find').length;
        await last('find').answer(results(140, undefined, ROWS));
        expect(session.results()).toMatchObject({ count: 140, firstRow: ROWS });
        expect(of('find')).toHaveLength(asked);
    });

    it('lists the rows of the newest answer, and keeps those that say the same', async () => {
        const row = (found: string) => ({
            before: 'see ',
            found,
            after: '',
            direction: 'Ltr',
            reachable: true,
        });
        const again = async (reply: Reply) => {
            session.selectionChanged();
            vi.advanceTimersByTime(SETTLE_MS);
            await last('find').answer(reply);
        };
        session.show('find');
        session.type('page');
        await last('goToMatch').answer(moved());
        await last('find').answer({ ...results(1), rows: [row('page')] });
        const first = session.results()?.rows;
        await again({ ...results(1), rows: [row('page')], document_revision: 2 });
        expect(session.results()?.rows, 'the list keeps its elements').toBe(first);
        /* Alt+F9: the document is the same, its fields show their codes. */
        await again({ ...results(2), rows: [row('page'), row('PAGE')], document_revision: 2 });
        expect(session.results()?.rows.map((r) => r.found)).toEqual(['page', 'PAGE']);
    });

    it('replaces one match and goes to the next', () => {
        session.show('replace');
        session.type('cat');
        session.setReplacement('dog');
        session.replace();
        expect(sent.filter((s) => s.what !== 'find').map((s) => s.what)).toEqual([
            'goToMatch',
            'replaceMatch',
            'goToMatch',
        ]);
        expect(last('replaceMatch').args[1]).toBe('dog');
        expect(last('goToMatch').args[1]).toEqual({ type: 'NEXT' });
    });

    it('says what Replace All did, highlights nothing, and moves on with the next search', async () => {
        session.pageVisible(0, true);
        session.show('replace');
        session.type('cat');
        session.setReplacement('dog');
        await last('goToMatch').answer(moved());
        await last('find').answer(results(3, 0));
        session.replaceAll();
        /* The edit is announced before its reply is read. */
        session.documentChanged();
        await last('replaceAllMatches').answer(
            moved(at(0), { replaced: { replaced: 2, skipped: 1 } }),
        );
        expect(session.outcome()).toEqual({ from: 'cat', to: 'dog', replaced: 2, skipped: 1 });
        for (const drawing of of('getFindHighlights')) {
            await drawing.answer({
                type: 'FIND_HIGHLIGHTS',
                pages: [{ page: 0, rects: [{ x: 1, y: 2, w: 3, h: 4 }], current: [] }],
            });
        }
        session.painted();
        expect(session.highlights(0, 1)).toEqual([]);
        expect(session.results()).toBeUndefined();

        const searches = of('find').length;
        session.documentChanged();
        expect(session.outcome(), 'an undo is news').toBeUndefined();
        vi.advanceTimersByTime(SETTLE_MS);
        expect(of('find')).toHaveLength(searches + 1);
    });

    it('takes a replacement back while it is the last thing done in the pane', async () => {
        const answered = async (what: Sent['what'], document_revision: number, replaced = 0) => {
            session.documentChanged();
            const more = { document_revision, replaced: { replaced, skipped: 0 } };
            await last(what).answer(moved(at(0), more));
        };
        session.show('replace');
        session.type('cat');
        session.setReplacement('dog');
        await last('find').answer(results(3, 0));
        expect(session.history('undo'), 'what was typed is the box\'s').toBe(false);

        for (const revision of [2, 3]) {
            session.replace();
            await answered('replaceMatch', revision, 1);
        }
        session.replace();
        await answered('replaceMatch', 3, 1);
        expect(session.history('redo')).toBe(false);
        for (const revision of [4, 5]) {
            expect(session.history('undo')).toBe(true);
            await answered('undo', revision);
        }
        expect(session.history('undo'), 'the third put the same text again').toBe(false);
        expect(session.history('redo')).toBe(true);
        await answered('redo', 6);
        expect(of('undo')).toHaveLength(2);

        /* Something else is the last thing done now. */
        session.setReplacement('dogs');
        expect(session.history('undo')).toBe(false);
        session.replaceAll();
        await answered('replaceAllMatches', 7, 2);
        for (const settled of of('goToMatch')) await settled.answer(moved());
        session.documentChanged();
        expect(session.history('undo'), 'the document was edited').toBe(false);
    });

    it('stops when it is closed, and survives an engine that stopped', async () => {
        session.show('find');
        session.type('cat');
        await last('goToMatch').fail();
        await last('find').answer(results(3, 0));
        session.close();
        expect(session.tab()).toBeUndefined();
        expect(session.results()).toBeUndefined();
        session.documentChanged();
        session.painted();
        vi.advanceTimersByTime(SETTLE_MS * 2);
        const before = of('find').length;
        session.show('find');
        expect(of('find')).toHaveLength(before + 1);
        await last('find').fail();
        expect(session.results()).toBeUndefined();
        session.documentChanged();
        vi.advanceTimersByTime(SETTLE_MS);
        await last('find').answer(results(4, 0));
        expect(session.results()?.count).toBe(4);
    });
});
