/* Issue #98 - what a crash would take: counted by the worker, kept by the page. */
import { describe, expect, it } from 'vitest';
import type { LoggedCommand, RecoveryLog } from './event-log';
import { recordedAt } from './journal-safe';
import {
    createRowLedger,
    LogTail,
    missingIn,
    typedAstray,
    type LeftTail,
    type SentCommand,
} from './log-tail';
import { renderClock } from './render-clock';
import type { Command } from './types';

const type = (text: string): Command => ({ type: 'INSERT_TEXT', at: undefined, text });
const sent = (text: string): SentCommand => ({ cmd: type(text) });
const click = {
    type: 'PLACE_CARET_AT_POINT',
    page_index: 0,
    x: 1,
    y: 2,
} as unknown as Command;
const went = { type: 'RESTORE_SELECTION', state: 'x' } as unknown as Command;
const query = { type: 'HIT_TEST', page_index: 0, x: 0, y: 0 } as unknown as Command;
const open = {
    type: 'OPEN_DOCUMENT',
    format: 'docx',
    bytes: new Uint8Array(0),
    name: 'a.docx',
    password: 'geheim',
} as unknown as Command;

/** The log as stored: rows 1 to `last`, no snapshot. */
const log = (last: number, cmds: Command[] = []): RecoveryLog => ({
    candidates: [{ seq: 0, snapshot: new Uint8Array(0), tailComplete: true }],
    commands: Array.from({ length: last }, (_, i) => ({ seq: i + 1, cmd: cmds[i] ?? type('.') })),
    lastSeq: last,
    logComplete: true,
    journalGapSeqs: [],
    session: 'mine',
});

/** A page of a new session in which `texts` were typed and answered. */
function typed(...texts: string[]): LogTail {
    const tail = new LogTail();
    tail.reset(true);
    texts.forEach((text, i) => tail.answered(sent(text), i + 1));
    return tail;
}
const texts = (rows: { cmd: Command }[]): string =>
    rows.map(({ cmd }) => (cmd.type === 'INSERT_TEXT' ? cmd.text : `<${cmd.type}>`)).join('');
/** What the pages that stand are given. */
const given = (tail: LogTail): Command[] => tail.give().map(({ cmd }) => cmd);

describe('the base of an engine that was brought back (#1427)', () => {
    it('is named when that engine dies too, until there is another log', () => {
        const tail = typed('a');
        const recoveredFrom = (): number | undefined => {
            tail.died([], undefined);
            const next = tail.handOver(log(1));
            tail.handedOver(next, 7);
            return next.recoveredFrom;
        };
        expect(recoveredFrom()).toBeUndefined();
        expect(recoveredFrom()).toBe(7);
        tail.reset(true);
        expect(recoveredFrom()).toBeUndefined();
    });
});

describe('the ledger of the worker', () => {
    it('says once how far the storage has come, on the next reply', () => {
        const ledger = createRowLedger();
        ledger.start(10);
        for (const seq of [11, 12, 13]) ledger.add({ seq, cmd: type('x') });
        expect(ledger.news()).toEqual({});
        ledger.written(11);
        ledger.written(13);
        expect(ledger.news(), '12 is still on its way').toEqual({ stored: 11 });
        expect(ledger.news()).toEqual({});
        ledger.written(12);
        expect(ledger.news()).toEqual({ stored: 13 });
    });

    it('counts a row as stored when a later snapshot is', () => {
        const ledger = createRowLedger();
        for (const seq of [1, 2, 3]) ledger.add({ seq, cmd: type('x') });
        ledger.covered(2);
        expect(ledger.news()).toEqual({ stored: 2 });
        expect(ledger.everything()).toEqual({ stored: 2, rows: [{ seq: 3, cmd: type('x') }] });
    });

    it('tells once what a click became, unless it is stored by then', () => {
        const ledger = createRowLedger();
        ledger.add({ seq: 1, cmd: went }, true);
        ledger.add({ seq: 2, cmd: went }, true);
        ledger.written(1);
        expect(ledger.news()).toEqual({ stored: 1, rows: [{ seq: 2, cmd: went }] });
        expect(ledger.news()).toEqual({});
    });

    it('stays small when nothing can be stored, and never claims what it dropped', () => {
        const ledger = createRowLedger(3);
        for (let seq = 1; seq <= 8; seq++) ledger.add({ seq, cmd: type('x') });
        const { stored, rows } = ledger.everything();
        expect(rows!.map((r) => r.seq)).toEqual([6, 7, 8]);
        expect(stored).toBe(0);
        for (const seq of [6, 7, 8]) ledger.written(seq);
        expect(ledger.news(), 'rows 1 to 5 are nowhere').toEqual({});
        ledger.covered(4);
        expect(ledger.news()).toEqual({ stored: 4 });
        ledger.covered(8);
        expect(ledger.news()).toEqual({ stored: 8 });
    });
});

/* Issue #446 - only a page that knows the password opens such a document again,
 * and what stood in it is stored so that only this tab can read it. */
describe('a document with a password', () => {
    const clock = renderClock(new Date(2026, 11, 24, 13, 5));
    const sealed = { sealed: true } as const;
    const { password: _, ...stripped } = open as Command & { password: string };
    const rows: LoggedCommand[] = [
        { seq: 1, cmd: clock, sealed: true },
        { seq: 2, cmd: stripped, passwordId: 'p1', sealed: true },
        { seq: 3, cmd: type('a'), sealed: true },
    ];

    it('is spelled by the page as the worker writes it', () => {
        const tail = new LogTail();
        tail.reset(true);
        tail.answered({ cmd: open, clock, passwordId: 'p1' }, 2, sealed);
        tail.answered(sent('a'), 3, sealed);
        /* Another document takes its place. */
        tail.answered(sent('b'), 4);
        tail.died([], undefined);
        const { commands } = tail.handOver(log(0));
        expect(commands).toStrictEqual([...rows, { seq: 4, cmd: type('b') }]);
        expect(JSON.stringify(commands)).not.toContain('geheim');
    });

    it('comes whole with the last words of a dying worker', () => {
        const ledger = createRowLedger();
        for (const row of rows) ledger.add(row);
        const tail = new LogTail();
        tail.heard(ledger.everything());
        expect(tail.handOver(log(0)).commands).toStrictEqual(rows);
    });

    it('a password that was still on its way goes to the next engine by its id', () => {
        const set = { type: 'SET_DOCUMENT_PASSWORD', password: 'geheim' } as unknown as Command;
        const tail = typed('a');
        tail.died([{ cmd: set, passwordId: 'p2' }], undefined);
        expect(tail.handOver(log(1, [type('a')])).commands.at(-1)).toStrictEqual({
            seq: 2,
            cmd: { type: 'SET_DOCUMENT_PASSWORD', withheld: true },
            passwordId: 'p2',
        });
    });
});

describe('the tail the page keeps', () => {
    it('hands over what was answered and never stored', () => {
        const tail = typed('a', 'b', 'c', 'd');
        tail.heard({ stored: 1 });
        tail.died([], undefined);
        const next = tail.handOver(log(2, [type('a'), type('b')]));
        expect(texts(next.commands)).toBe('abcd');
        expect(next).toMatchObject({ lastSeq: 4, unstored: [3, 4], lost: 0, unsaved: false });
    });

    it('lets go of a row once it is stored', () => {
        const tail = typed('a', 'b', 'c');
        expect(tail.held).toHaveLength(3);
        tail.heard({ stored: 2 });
        expect(tail.held).toEqual([{ seq: 3, cmd: type('c') }]);
    });

    it('runs again what the engine never came to, but not the key it died in', () => {
        const tail = typed('a', 'b');
        tail.died([sent('d'), sent('e')], sent('c'));
        const next = tail.handOver(log(2, [type('a'), type('b')]));
        expect(texts(next.commands)).toBe('abde');
        expect(next).toMatchObject({ lastSeq: 4, unstored: [3, 4], lost: 1, unsaved: true });
    });

    it('takes the first one waiting for it when nobody could say', () => {
        const tail = typed('a', 'b');
        tail.died([sent('c'), sent('d')], 'first');
        const next = tail.handOver(log(2, [type('a'), type('b')]));
        expect(texts(next.commands)).toBe('abd');
        expect(next.lost).toBe(1);
    });

    it('loses nothing to an engine that died in a question', () => {
        const tail = typed('a');
        tail.died([{ cmd: query }, sent('b')], 'first');
        const next = tail.handOver(log(1, [type('a')]));
        expect(texts(next.commands)).toBe('ab');
        expect(next.lost).toBe(0);
    });

    it('does not run twice what ran without an answer', () => {
        const tail = typed('a');
        tail.died([sent('b'), { cmd: query }, sent('c'), sent('d'), sent('e')], 'first');
        const next = tail.handOver(log(3, [type('a'), type('b'), type('c')]));
        expect(texts(next.commands)).toBe('abce');
        expect(next).toMatchObject({ lost: 1, unsaved: true, unstored: [4] });
    });

    it('does not stop at a font: it needs no layout, by its id or by its name (#430)', () => {
        const bold = { type: 'APPLY_FORMATTING', range: undefined, attrs: {} } as unknown as Command;
        const tail = typed('a');
        tail.died([{ cmd: bold }, sent('b')], undefined);
        const next = tail.handOver(log(1, [type('a')]));
        expect(texts(next.commands)).toBe('a<APPLY_FORMATTING>b');
        expect(next.lost).toBe(0);
    });

    it('nor at a step of the history (#1428)', () => {
        const tail = typed();
        const queue = [sent('a'), { cmd: { type: 'UNDO' } as Command }, sent('b')];
        tail.died(queue, undefined);
        expect(texts(tail.handOver(log(0)).commands)).toBe('a<UNDO>b');
    });

    it('tries what was waiting once: a replay that dies of it goes without', () => {
        const tail = typed('a');
        tail.died([sent('b')], undefined);
        expect(texts(tail.handOver(log(0)).commands)).toBe('ab');
        /* The new worker died in its recovery. */
        tail.died([], undefined);
        const again = tail.handOver(log(0));
        expect(texts(again.commands)).toBe('a');
        expect(again.lost).toBe(1);
    });

    it('keeps the rows until the NEXT worker has stored them', () => {
        const tail = typed('a', 'b');
        tail.died([sent('d')], sent('c'));
        const next = tail.handOver(log(0));
        tail.handedOver(next);
        tail.answered(sent('e'), 4);
        tail.died([], undefined);
        const again = tail.handOver(log(0));
        expect(texts(again.commands)).toBe('abde');
        expect(again).toMatchObject({ lastSeq: 4, lost: 0 });
    });

    it('spells a click once the worker has said what it became', () => {
        const tail = new LogTail();
        tail.answered({ cmd: click }, 1);
        expect(tail.held).toEqual([{ seq: 1, cmd: click }]);
        tail.heard({ rows: [{ seq: 1, cmd: went }] });
        expect(tail.held).toEqual([{ seq: 1, cmd: went }]);
    });

    it('puts the clock in front of a command that read it', () => {
        const clock = renderClock(new Date(2026, 11, 24, 13, 5));
        const f9 = { type: 'UPDATE_FIELDS' } as unknown as Command;
        const tail = typed('a');
        tail.answered({ cmd: f9, clock }, 3);
        expect(tail.held.slice(1)).toEqual([
            { seq: 2, cmd: clock },
            { seq: 3, cmd: f9 },
        ]);
        /* The engine refused this one's clock: it has one row. */
        tail.answered({ cmd: f9, clock }, 4);
        expect(tail.held.slice(3)).toEqual([{ seq: 4, cmd: f9 }]);
    });

    it('knows when a change was recorded, in the one row of its command (#831)', () => {
        const at = '2026-12-24T09:00:00Z';
        const tail = new LogTail();
        tail.answered(sent('a'), 1, {}, at);
        tail.answered(sent('b'), 2);
        expect(tail.held).toEqual([
            { seq: 1, cmd: recordedAt(type('a'), at) },
            { seq: 2, cmd: type('b') },
        ]);
    });

    it('never holds a password, and drops what was typed into a lost document', () => {
        const tail = typed('a');
        tail.answered({ cmd: open }, 2);
        expect(JSON.stringify(tail.held)).not.toContain('geheim');
        tail.reset(true);
        tail.answered(sent('a'), 1);
        tail.answered({ cmd: open, moved: true }, 2);
        tail.answered(sent('b'), 3);
        tail.died([sent('c')], undefined);
        const next = tail.handOver(log(0));
        expect(texts(next.commands), 'b and c belong into the document that is gone').toBe('a');
        expect(next).toMatchObject({ lost: 2, whole: false });
        /* The dying worker had it. */
        tail.heard({ rows: [{ seq: 2, cmd: open }] });
        expect(texts(tail.handOver(log(0)).commands)).toBe('a<OPEN_DOCUMENT>b');
    });

    /* Issue #837 - the log gets the steps of the worker, with the pictures. */
    it('hands over again what went to a worker that never ran (#1135)', () => {
        const tail = typed('a');
        tail.died([sent('b'), sent('c'), sent('d')], 'first');
        /* 'b' was run and stored, its answer never came: the engine died in 'c'. */
        const stored = log(2, [type('a'), type('b')]);
        const first = tail.handOver(stored);
        expect(texts(first.commands)).toBe('abd');
        expect(first.lost).toBe(1);
        /* Its files do not come; somebody asks for the next one. */
        tail.died([sent('e')], undefined, false);
        tail.died([], undefined, false);
        const second = tail.handOver(stored);
        expect(texts(second.commands)).toBe('abde');
        expect(second.lost).toBe(1);
        expect(tail.leave([]).tries, 'the first one has tried nothing').toBe(1);
        expect(tail.leave([], [], false).tries, 'and this one, if it is not up').toBe(0);
        /* One that ran and died has had its try. */
        tail.died([], undefined);
        const third = tail.handOver(stored);
        expect(texts(third.commands)).toBe('ab');
        expect(third.lost).toBe(3);
    });

    it('cannot repeat a paste whose pictures only the worker had', () => {
        const paste = {
            type: 'PASTE_HTML',
            html: '<img src="" data-rel-id="r1" data-nge-media="too-large">',
        } as unknown as Command;
        const tail = typed('a');
        tail.answered({ cmd: paste }, 5);
        tail.answered(sent('b'), 6);
        tail.died([], undefined);
        const steps = [type('a'), ...Array<Command>(4).fill(type('.'))];
        expect(texts(tail.handOver(log(5, steps)).commands), 'they are stored').toBe('a....b');
        const next = tail.handOver(log(0), false);
        expect(texts(next.commands), 'what follows belongs behind it').toBe('a');
        expect(next).toMatchObject({ lost: 2, lastSeq: 6, whole: true });
        /* The next engine goes on without them. */
        tail.handedOver(next);
        tail.answered(sent('c'), 7);
        const again = tail.handOver(log(0), false);
        expect(texts(again.commands)).toBe('ac');
        expect(again.lost).toBe(0);

        /* The browser may still have them, for an engine that can ask (#1386). */
        const waiting = typed('a');
        waiting.died([sent('b'), { cmd: paste }, sent('c')], undefined);
        const resumed = waiting.handOver(log(0));
        expect(texts(resumed.commands)).toBe('ab');
        expect(resumed.lost).toBe(0);
        waiting.handedOver(resumed);
        expect(given(waiting)).toEqual([paste, type('c')]);
    });

    it('is the whole document where nothing can be stored', () => {
        const tail = typed('a', 'b');
        tail.died([sent('c')], undefined);
        const empty = { ...log(0), lastSeq: 1_800_000_000_000, logComplete: false };
        const next = tail.handOver(empty, false);
        expect(next.whole).toBe(true);
        expect(texts(next.commands)).toBe('abc');
        expect(next.lastSeq).toBe(1_800_000_000_001);
        tail.handedOver(next);
        tail.answered(sent('d'), 1_800_000_000_002);
        expect(tail.handOver(empty, false).whole).toBe(true);
        tail.heard({ stored: 1 });
        expect(tail.handOver(empty, false).whole).toBe(false);
        expect(new LogTail().handOver(empty, false).whole).toBe(false);
    });

    it('is bounded: by rows, and by what they weigh', () => {
        const few = new LogTail(3);
        few.reset(true);
        for (let row = 1; row <= 9; row++) few.answered(sent('x'), row);
        expect(few.held.map((r) => r.seq)).toEqual([7, 8, 9]);
        expect(few.handOver(log(0), false).whole).toBe(false);
        const light = new LogTail(100, 1000);
        const picture = {
            type: 'INSERT_IMAGE',
            image: { bytes: new Uint8Array(600), mime: 'image/png' },
        } as unknown as Command;
        for (let row = 1; row <= 3; row++) light.answered({ cmd: picture }, row);
        expect(light.held.map((r) => r.seq)).toEqual([3]);
    });
});

/* Issue #1386 - a replay has no pages, and what is typed behind a click belongs where
 * the click went. */
describe('what was typed behind a click', () => {
    const as = (cmd: object): Command => cmd as Command;
    const elsewhere = as({ ...click, y: 9 });
    const arrow = as({ type: 'MOVE_CARET', direction: 'Left' });
    const composition = [
        as({ type: 'BEGIN_COMPOSITION' }),
        as({ type: 'UPDATE_COMPOSITION', text: 'n' }),
        as({ type: 'UPDATE_COMPOSITION', text: 'ni' }),
        as({ type: 'END_COMPOSITION', commit: true }),
    ];
    /** A page in which "a" is stored, and what the next engine is given of `waiting`
     *  when the last one died in `fatal`. */
    const next = (fatal: SentCommand | 'first' | undefined, ...waiting: Command[]) => {
        const tail = typed('a');
        tail.died(waiting.map((cmd) => ({ cmd })), fatal);
        const over = tail.handOver(log(1, [type('a')]));
        tail.handedOver(over);
        return { tail, over, first: texts(over.commands), then: given(tail), lost: over.lost };
    };

    it('waits for the pages, and is done then in its order', () => {
        const tail = typed('a');
        tail.died([sent('b'), { cmd: click }, sent('c'), { cmd: query }, sent('d')], undefined);
        const over = tail.handOver(log(1, [type('a')]));
        expect(texts(over.commands)).toBe('ab');
        expect(over).toMatchObject({ lost: 0, unsaved: true });
        expect(tail.waits, 'the next engine is not up yet').toBe(false);
        tail.handedOver(over);
        expect(tail.waits).toBe(true);
        expect(given(tail)).toEqual([click, type('c'), type('d')]);
        expect(tail.waits, 'once').toBe(false);
    });

    it('is lost with the click the engine died in, up to the next one', () => {
        const waiting = [type('b'), type('c'), elsewhere, type('d')];
        for (const { first, then, lost } of [
            next({ cmd: click }, ...waiting),
            next('first', click, ...waiting),
        ]) {
            expect(first, 'not where the caret stood before').toBe('a');
            expect(then).toEqual([elsewhere, type('d')]);
            expect(lost).toBe(2);
        }
    });

    it('is lost with an arrow key: who knows from where the next one went', () => {
        expect(next({ cmd: arrow }, type('b'), arrow, type('c'), click, type('d'))).toMatchObject({
            first: 'a',
            then: [click, type('d')],
            lost: 2,
        });
    });

    it('takes a drag along, which would select from another place', () => {
        const drag = as({ type: 'EXTEND_SELECTION_TO_POINT', page: 0, at: { x: 5, y: 2 } });
        const zoom = as({ type: 'SET_ZOOM', scale: 2 });
        expect(next({ cmd: click }, drag, zoom, type('b'), drag)).toMatchObject({
            first: 'a<SET_ZOOM>',
            then: [],
            lost: 1,
        });
    });

    it('takes a composition along, and nothing of it stays open', () => {
        expect(next({ cmd: click }, ...composition, elsewhere, type('b'))).toMatchObject({
            first: 'a',
            then: [elsewhere, type('b')],
            lost: 1,
        });
    });

    it('is lost up to the end where a header may have been opened', () => {
        const header = as({ type: 'ENTER_HEADER_FOOTER', page: 0, area: 'Header' });
        for (const [gone, ...behind] of [
            [header, type('b'), click, type('c')],
            [click, type('b'), header, click, type('c')],
        ]) {
            expect(next({ cmd: gone! }, ...behind)).toMatchObject({ then: [], lost: 2 });
        }
    });

    it('is not lost with a letter in front of the click, or a composed one', () => {
        expect(next(sent('x'), click, type('b'))).toMatchObject({
            then: [click, type('b')],
            lost: 1,
        });
        const [, composing, ...rest] = composition;
        expect(next({ cmd: composing! }, ...rest)).toMatchObject({
            first: 'a<UPDATE_COMPOSITION><END_COMPOSITION>',
            lost: 0,
        });
    });

    it('never goes into another document than the one it was typed for', () => {
        expect(next(undefined, click, type('b'), open, click, type('c'))).toMatchObject({
            then: [click, type('b')],
            lost: 2,
        });
        expect(next({ cmd: open }, type('b'), click, type('c'))).toMatchObject({
            first: 'a',
            then: [],
            lost: 3,
        });
        expect(next({ cmd: click }, type('b'), open, click, type('c'))).toMatchObject({
            first: 'a',
            then: [],
            lost: 3,
        });
    });

    it('goes on to the next engine, or the next page, that comes before the pages', () => {
        const tail = typed('a');
        tail.died([{ cmd: click }, sent('b')], undefined);
        tail.handedOver(tail.handOver(log(1, [type('a')])));
        const left = tail.leave([sent('x')], [sent('c')]);
        expect(left.unrun).toEqual([type('x'), click, type('b'), type('c')].map((cmd) => ({ cmd })));
        expect(left.tries, 'nobody has tried it').toBe(0);
        expect(missingIn(left)).toBe(0);
        tail.died([sent('x')], undefined);
        const over = tail.handOver(log(1, [type('a')]));
        expect(texts(over.commands)).toBe('ax');
        tail.handedOver(over);
        expect(given(tail)).toEqual([click, type('b')]);
    });

    it('is given up where the pages are others', () => {
        const tail = typed('a');
        tail.died([{ cmd: click }, sent('b'), sent('c')], undefined);
        tail.handedOver(tail.handOver(log(1, [type('a')])));
        expect(tail.giveUp()).toBe(2);
        expect([tail.waits, tail.give(), tail.giveUp()]).toEqual([false, [], 0]);
    });

    it('is tried twice when the engine hangs in the click, not for ever', () => {
        const page = new LogTail();
        let left = { newest: 1, rows: [], unrun: [{ cmd: click }, sent('b')], lost: 0, tries: 0 };
        const rounds: Command[][] = [];
        for (let round = 0; round < 3; round++) {
            page.takeUp(left);
            page.handedOver(page.handOver(log(1, [type('a')])));
            rounds.push(given(page));
            left = page.leave(rounds.at(-1)!.map((cmd) => ({ cmd }))) as typeof left;
            expect(missingIn(left)).toBe(round === 1 ? 1 : 0);
        }
        expect(rounds).toEqual([[click, type('b')], [click, type('b')], []]);

        /* One that answers the click has done nothing wrong. */
        page.takeUp({ ...left, unrun: [{ cmd: click }, sent('b')], tries: 1 });
        page.handedOver(page.handOver(log(1, [type('a')])));
        const [first, second] = given(page);
        page.answered({ cmd: first! }, 2);
        expect(page.leave([{ cmd: second! }])).toMatchObject({ tries: 0, unrun: [sent('b')] });
    });
});

/* Issue #1464 - the keys that waited in the page are typed, whatever became of the click in
 * front of them. Where they stand then has to be said. */
describe('what waited in the page behind a click that is lost', () => {
    const as = (cmd: object): Command => cmd as Command;
    const move = (direction: string, extend = false): Command =>
        as({ type: 'MOVE_CARET', direction, extend });
    /** The page whose engine died in `fatal`, and what became of `waiting`; the pages of
     *  the next one stand, or (`others`) are not the same. */
    const page = (fatal: SentCommand, waiting: Command[] = [], others = false): LogTail => {
        const tail = typed('a');
        tail.died(waiting.map((cmd) => ({ cmd })), fatal);
        tail.handedOver(tail.handOver(log(1, [type('a')])));
        if (others) tail.giveUp();
        else while (tail.waits) tail.give();
        return tail;
    };

    it('stands where the cursor was, and that is said once', () => {
        const tail = page({ cmd: click });
        expect(tail.keysGo([type('b')])).toBe('click');
        expect(tail.keysGo([type('c')]), 'by now the cursor is where one sees it').toBeUndefined();
        expect(page({ cmd: move('Left') }).keysGo([type('b')])).toBe('move');
    });

    it.each<[string, SentCommand, Command[]]>([
        ['died in a letter', sent('x'), []],
        ['died in a question', { cmd: query }, []],
        ['came to the next click', { cmd: click }, [type('b'), click]],
    ])('is where it was meant to be when the engine %s', (_, fatal, waiting) => {
        expect(page(fatal, waiting).keysGo([type('c')])).toBeUndefined();
    });

    it('is elsewhere, too, when the pages are others and nobody can click there', () => {
        expect(page(sent('x'), [click], true).keysGo([type('b')])).toBe('click');
        expect(page(sent('x'), [click, move('Down')], true).keysGo([type('b')])).toBe('move');
    });

    it.each([
        ['nothing', [], undefined],
        ['only a step', [move('Right')], undefined],
        ['a step and a letter', [move('Right'), type('b')], 'click'],
        ['the start of the document', [move('DocHome'), type('b')], undefined],
        ['a selection up to there', [move('DocHome', true), type('b')], 'click'],
        ['all of it', [as({ type: 'SELECT_ALL' }), type('b')], undefined],
        ['Undo', [as({ type: 'UNDO' }), type('b')], undefined],
        ['a letter, then the end', [type('b'), move('DocEnd'), type('c')], 'click'],
        ['what nobody can name', [undefined], 'click'],
    ] as const)('%s', (_, cmds, expected) => {
        expect(typedAstray('click', cmds).astray).toBe(expected);
    });

    it('is forgotten with the document', () => {
        const other = page({ cmd: click });
        other.answered({ cmd: open }, 2);
        expect(other.keysGo([type('b')])).toBeUndefined();
        const another = page({ cmd: click });
        another.reset(true);
        expect(another.keysGo([type('b')])).toBeUndefined();
    });

    it('is known to the next page, and none of it is left out there', () => {
        const held = { ...sent('b'), held: true as const };
        const died = page({ cmd: click });
        const hung = typed('a');
        for (const left of [
            died.leave([], [held]),
            { ...hung.leave([{ cmd: click }, sent('x')], [held]), firstIsFatal: true as const },
        ] satisfies LeftTail[]) {
            const next = new LogTail();
            next.takeUp(left);
            const over = next.handOver(log(1, [type('a')]));
            expect(texts(over.commands), 'the replay types it').toBe('ab');
            next.handedOver(over);
            expect(next.keysGo([])).toBe('click');
        }
    });

    it('is known to the engine after next when the first one never ran', () => {
        const tail = typed('a');
        tail.died([], { cmd: click });
        tail.handOver(log(1, [type('a')]));
        tail.died([], undefined, false);
        tail.handedOver(tail.handOver(log(1, [type('a')])));
        expect(tail.keysGo([type('b')])).toBe('click');
    });
});

/* Issue #1465 - somebody waits for the answer to a click, and does what it says before
 * anything that came behind it. */
describe('a click that is run again', () => {
    const box: SentCommand = { cmd: { ...click, y: 7 } as unknown as Command, click: true };
    /** The page whose engine died before it came to `waiting`. */
    const page = (...waiting: SentCommand[]): LogTail => {
        const tail = typed('a');
        tail.died(waiting, undefined);
        tail.handedOver(tail.handOver(log(1, [type('a')])));
        return tail;
    };

    it('is the last that is given until its answer is there', () => {
        const tail = page(box, { cmd: click }, sent('b'), { ...box }, sent('c'));
        expect(tail.give()).toEqual([box]);
        expect(given(tail)).toEqual([click, type('b'), box.cmd]);
        expect(tail.waits).toBe(true);
        expect(given(tail)).toEqual([type('c')]);
        expect(tail.waits).toBe(false);
    });

    it('is asked again when the page had gone before it heard what was hit', () => {
        const left = (...unrun: SentCommand[]): LeftTail => ({
            newest: 1,
            rows: [],
            unrun,
            lost: 0,
            tries: 0,
        });
        /** The engine had come to the first two of `unrun`: their rows are in the log. */
        const next = (...unrun: SentCommand[]): LogTail => {
            const tail = new LogTail();
            tail.takeUp(left(...unrun));
            tail.handedOver(tail.handOver(log(3, [type('a'), type('b'), went])));
            return tail;
        };
        expect(given(next(sent('b'), box))).toEqual([box.cmd]);
        expect(given(next(sent('b'), box, { cmd: click }, sent('c')))).toEqual([box.cmd]);
        /* What the page asks on its own, as the mouse moves, is nothing typed. */
        const asks: SentCommand = { cmd: { type: 'HIT_TEST', at: { x: 1, y: 1 } } };
        expect(given(next(sent('b'), box, asks))).toEqual([box.cmd]);
        expect(next(sent('b'), box, sent('c')).waits, 'typed where one clicked').toBe(false);
        expect(next(sent('b'), { cmd: click }).waits, 'no click').toBe(false);
        /* It was followed: nobody types anywhere else. */
        const others = next(sent('b'), box);
        expect(others.giveUp()).toBe(0);
        expect(others.keysGo([type('c')])).toBeUndefined();
    });

    it('is still one for the next page, and what waits behind it is not used up', () => {
        const left = page(box, sent('b')).leave([]);
        expect(left.unrun).toEqual([box, sent('b')]);
        const tail = new LogTail();
        for (let round = 0; round < 2; round++) {
            tail.takeUp(left);
            tail.handedOver(tail.handOver(log(1, [type('a')])));
            const [first] = tail.give();
            expect(first).toEqual(box);
            Object.assign(left, tail.leave([first!]));
        }
        expect(left.firstIsFatal, 'two engines hung in it').toBe(true);
    });
});
