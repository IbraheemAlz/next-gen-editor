/* Issue #1370 - what a page leaves to the next one when it goes. */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import type { LoggedCommand, RecoveryLog } from './event-log';
import { LogTail, missingIn, type LeftTail, type SentCommand } from './log-tail';
import { dropPageNote, hasChanges, leavePageNote, openTail, readPageNote } from './page-note';
import { readyToSealNow, setRowKey } from './sealed-rows';
import type { Command } from './types';

const type = (text: string): Command => ({ type: 'INSERT_TEXT', at: undefined, text });
const sent = (text: string): SentCommand => ({ cmd: type(text) });
const as = (cmd: object): SentCommand => ({ cmd: cmd as Command });
const click = as({ type: 'PLACE_CARET_AT_POINT', page_index: 0, x: 1, y: 2 });
const picture = (size: number): SentCommand =>
    as({ type: 'INSERT_IMAGE', bytes: new Uint8Array(size).fill(7) });

/** The log as the stopped worker left it: `cmds`, then nothing. */
const log = (...cmds: Command[]): RecoveryLog => ({
    candidates: [{ seq: 0, snapshot: new Uint8Array(0), tailComplete: true }],
    commands: cmds.map((cmd, i): LoggedCommand => ({ seq: i + 1, cmd })),
    lastSeq: cmds.length,
    logComplete: true,
    journalGapSeqs: [],
    session: 'mine',
});

const spelled = (rows: { cmd: Command }[]): string =>
    rows.map(({ cmd }) => (cmd.type === 'INSERT_TEXT' ? cmd.text : `<${cmd.type}>`)).join('');

/** A page in which `answered` was typed and answered, and nothing known to be
 *  stored. */
function page(...answered: string[]): LogTail {
    const tail = new LogTail();
    tail.reset(true);
    answered.forEach((text, i) => tail.answered(sent(text), i + 1));
    return tail;
}

/** What the next page makes of it. */
function next(left: LeftTail, stored: RecoveryLog) {
    const tail = new LogTail();
    tail.takeUp(left);
    const handover = tail.handOver(stored);
    return { tail, handover, text: spelled(handover.commands), lost: tail['lost'] };
}

let store: Map<string, string>;
let room: number;
beforeEach(() => {
    dropPageNote('db');
    store = new Map();
    room = Infinity;
    vi.stubGlobal('localStorage', {
        getItem: (k: string) => store.get(k) ?? null,
        removeItem: (k: string) => void store.delete(k),
        setItem: (k: string, v: string) => {
            if (v.length > room) throw new DOMException('full', 'QuotaExceededError');
            store.set(k, v);
        },
    });
});
afterEach(() => vi.unstubAllGlobals());

/** `left`, through the storage. */
async function written(left: LeftTail, sealed = false): Promise<LeftTail> {
    leavePageNote('db', 'mine', left, sealed);
    return openTail(readPageNote('db')!);
}

describe('the tail of a page that goes', () => {
    it('brings what was answered and what was not, in the order it was typed', () => {
        const left = page('a', 'b').leave([sent('c'), sent('d')]);
        expect(next(left, log()).text).toBe('abcd');
        expect(next(left, log(type('a'))).text).toBe('abcd');
    });

    it('runs nothing twice that the old engine still came to', () => {
        const left = page('a', 'b').leave([sent('c'), sent('d'), sent('e')]);
        const later = next(left, log(...['a', 'b', 'c', 'd'].map(type)));
        expect(later.text).toBe('abcde');
        expect(later.handover.resumed.map((r) => spelled([r]))).toEqual(['e']);
        expect(next(left, log(...['a', 'b', 'c', 'd', 'e'].map(type))).handover.resumed).toEqual([]);
    });

    it('changes nothing for the page, which may stay', () => {
        const tail = page('a');
        const first = tail.leave([sent('b')]);
        expect(tail.leave([sent('b')])).toEqual(first);
        tail.answered(sent('b'), 2);
        expect(tail.leave([]).unrun).toEqual([]);
        expect(tail.leave([]).rows.map((r) => r.seq)).toEqual([1, 2]);
    });

    it('brings what is typed behind a click for the pages of the next one (#1386)', () => {
        const left = page('a').leave([sent('b'), click, sent('c'), sent('d')]);
        expect(missingIn(left)).toBe(0);
        const { text, handover } = next(left, log(type('a')));
        expect(text).toBe('ab');
        expect(handover).toMatchObject({ lost: 0, later: [click, sent('c'), sent('d')] });
        /* Unless the old engine came to the click after all. */
        const went = { type: 'RESTORE_SELECTION', state: 'x' } as unknown as Command;
        const ran = next(left, log(type('a'), type('b'), went));
        expect(ran.text).toBe('ab<RESTORE_SELECTION>cd');
        expect(ran.handover).toMatchObject({ lost: 0, later: [] });
    });

    it('gives a command that hangs the engine up after the second try', () => {
        let left = page('a').leave([sent('b')]);
        for (const tries of [1, 0]) {
            const { tail, text } = next(left, log(type('a')));
            expect(text).toBe('ab');
            left = tail.leave([]);
            expect(left.tries).toBe(tries);
        }
        const { text, handover } = next(left, log(type('a')));
        expect(text, 'the document opens without it').toBe('a');
        expect(handover.lost).toBe(1);
    });

    it('starts the count anew once an engine came to the end', () => {
        const { tail, handover } = next(page('a').leave([sent('b')]), log(type('a')));
        tail.handedOver(handover);
        expect(tail.leave([sent('c')])).toMatchObject({ tries: 0, lost: 0 });
    });

    it('names no password, and no bytes that went to the worker', () => {
        const locks = ['SET_DOCUMENT_PASSWORD', 'STOP_PROTECTION', 'PROTECT_DOCUMENT'].map((type) =>
            as({ type, password: 'geheim' }),
        );
        const { unrun } = page().leave([{ ...picture(5), moved: true }, ...locks]);
        expect(unrun[0]).toEqual({ cmd: { type: 'INSERT_IMAGE' }, moved: true });
        expect(unrun).toHaveLength(4);
        expect(JSON.stringify(unrun)).not.toContain('geheim');
    });

    it('counts what is typed for another document, and does not say what it is', () => {
        const open = as({ type: 'OPEN_DOCUMENT', bytes: new Uint8Array(9), password: 'geheim' });
        const left = page('a').leave([sent('b'), open, sent('secret')]);
        expect(JSON.stringify(left)).not.toMatch(/geheim|secret/);
        expect(next(left, log(type('a')))).toMatchObject({ text: 'ab', handover: { lost: 2 } });
    });

    it('counts what is typed behind an open that the old engine still came to', () => {
        const date = { year: 2026, month: 12, day: 25, hour: 0, minute: 0, second: 0 };
        const clock = { type: 'SET_RENDER_DATE' as const, ...date, utc_offset: 180 };
        const open = { type: 'OPEN_DOCUMENT', bytes: new Uint8Array(9) } as unknown as Command;
        const left = page('a').leave([{ cmd: open, clock, moved: true }, sent('b'), sent('c')]);
        /* An open has two rows, its clock and itself: "c" is not among these. */
        const { handover } = next(left, log(type('a'), clock, open, type('b')));
        expect(handover).toMatchObject({ resumed: [], lost: 1 });
    });

    it('a row nobody can spell is no gap when a snapshot has it', () => {
        const left = { ...page().leave([sent('c')]), newest: 2, rows: [{ seq: 2 }] };
        const base = { seq: 2, snapshot: new Uint8Array(1), tailComplete: true };
        const stored = { ...log(), candidates: [base, ...log().candidates], lastSeq: 2 };
        expect(next(left, stored)).toMatchObject({ text: 'c', handover: { lost: 0 } });
        expect(next(left, log())).toMatchObject({ text: '', handover: { lost: 1 } });
    });
});

describe('the note', () => {
    it('comes back as it was, bytes and all, until it is dropped', async () => {
        const left = page('a').leave([sent('سلام'), picture(300)]);
        expect(await written(left)).toEqual(left);
        expect(readPageNote('db')).toMatchObject({ session: 'mine', changes: 2 });
        expect(readPageNote('another')).toBeUndefined();
        dropPageNote('db', 'another session');
        expect(readPageNote('db'), 'not theirs to drop').toBeDefined();
        dropPageNote('db', 'mine');
        expect(readPageNote('db')).toBeUndefined();
    });

    it('is written once for the several steps in which a page goes', async () => {
        const writes = vi.spyOn(localStorage, 'setItem');
        const tail = page('a');
        for (let step = 0; step < 3; step++) await written(tail.leave([sent('b')]));
        expect(writes).toHaveBeenCalledTimes(1);
        await written(tail.leave([sent('b'), sent('c')]));
        expect(writes).toHaveBeenCalledTimes(2);
        dropPageNote('db', 'mine');
        expect(await written(tail.leave([sent('b')]))).toEqual(tail.leave([sent('b')]));
    });

    it('leaves out a picture that is too large, and says that it is gone', async () => {
        const left = await written(page().leave([sent('a'), picture(300_000), sent('b')]));
        expect(missingIn(left)).toBe(1);
        expect(next(left, log())).toMatchObject({ text: 'ab', handover: { lost: 1 } });
    });

    it('leaves out a pasted page that is too large, and goes on behind it', async () => {
        const paste = as({ type: 'PASTE_HTML', html: `<p>${'word '.repeat(60_000)}</p>` });
        const left = await written(page().leave([sent('a'), paste, sent('b')]));
        expect(missingIn(left)).toBe(1);
        expect(next(left, log())).toMatchObject({ text: 'ab', handover: { lost: 1 } });
    });

    it('stays small, however much is waiting', async () => {
        const many = Array.from({ length: 12 }, () => picture(200_000));
        expect(missingIn(await written(page().leave(many)))).toBe(12 - 5);
        expect(JSON.stringify(readPageNote('db')).length).toBeLessThan(1_600_000);
    });

    it('is a number where the storage has no room for more', async () => {
        room = 200;
        const left = await written(page('a').leave([sent('b'), sent('c')]));
        expect(left).toMatchObject({ rows: [], unrun: [], lost: 2 });
        room = 0;
        dropPageNote('db');
        leavePageNote('db', 'mine', left, false);
        expect(readPageNote('db')).toBeUndefined();
    });

    it('is left for a change only', () => {
        expect(hasChanges(page().leave([click]))).toBe(false);
        expect(hasChanges(page().leave([click, sent('a')]))).toBe(true);
        expect(hasChanges(page('a').leave([]))).toBe(true);
    });
});

describe('the note about a document with a password', () => {
    const key = async (id: string) => ({
        id,
        key: await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, true, [
            'encrypt',
            'decrypt',
        ]),
    });
    const left = page('secret').leave([sent('words')]);
    const storage = () => JSON.stringify([...store]) + atob(tailOf().box);
    const tailOf = () => readPageNote('db')!.tail as { iv: string; from: number; box: string };

    it('is readable by its tab only, and has nothing readable in it', async () => {
        const mine = await key('mine');
        setRowKey(mine);
        await readyToSealNow();
        expect(await written(left, true)).toEqual(left);
        expect(storage()).not.toMatch(/secret|words|INSERT/);
        setRowKey(await key('another'));
        expect(await openTail(readPageNote('db')!)).toMatchObject({ unrun: [], lost: 1 });
        setRowKey(mine);
        expect(await openTail(readPageNote('db')!)).toEqual(left);
    });

    it('uses no byte of the key stream twice', async () => {
        setRowKey(await key('mine'));
        await readyToSealNow();
        await written(left, true);
        const first = tailOf();
        dropPageNote('db');
        await written(left, true);
        const second = tailOf();
        expect(second.iv).toBe(first.iv);
        expect(second.from).toBeGreaterThanOrEqual(first.from + atob(first.box).length);
        expect(await openTail(readPageNote('db')!)).toEqual(left);
    });

    it('is a number while nothing is ready to encrypt it', async () => {
        setRowKey(await key('fresh'));
        expect(await written(left, true)).toMatchObject({ rows: [], unrun: [], lost: 1 });
        expect(JSON.stringify([...store])).not.toMatch(/secret|words|INSERT/);
    });
});
