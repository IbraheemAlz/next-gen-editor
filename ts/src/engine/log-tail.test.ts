/* Issue #98 - what a crash would take: counted by the worker, kept by the page. */
import { describe, expect, it } from 'vitest';
import type { LoggedCommand, RecoveryLog } from './event-log';
import { recordedAt } from './journal-safe';
import { createRowLedger, LogTail, type SentCommand } from './log-tail';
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

    it('stops at a click: what follows belongs where the click went', () => {
        const tail = typed('a');
        tail.died([sent('b'), { cmd: click }, sent('c'), sent('d')], undefined);
        const next = tail.handOver(log(1, [type('a')]));
        expect(texts(next.commands)).toBe('ab');
        expect(next.lost).toBe(2);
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

        const waiting = typed('a');
        waiting.died([sent('b'), { cmd: paste }, sent('c')], undefined);
        const resumed = waiting.handOver(log(0));
        expect(texts(resumed.commands)).toBe('ab');
        expect(resumed.lost).toBe(2);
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
