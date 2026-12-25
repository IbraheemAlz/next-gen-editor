/* Issue #675 — a paste keeps its place in front of what is typed behind it,
 * however long its data takes, and gives the keyboard back when it never comes. */
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import {
    createPostOrder,
    LONGEST_READ_MS,
    LONGEST_WAIT_MS,
    type PostOrder,
} from './post-order';
import type { Command } from '../engine/types';

let order: PostOrder;
let posted: string[];
const send = (name: string) => () => {
    posted.push(name);
    return Promise.resolve(name);
};

beforeEach(() => {
    vi.useFakeTimers();
    order = createPostOrder();
    posted = [];
});
afterEach(() => vi.useRealTimers());

describe('createPostOrder', () => {
    it('posts at once while nothing is awaited', () => {
        void order.run(send('a'));
        expect(posted).toEqual(['a']);
        expect(order.waiting).toBe(false);
    });

    it('a place at the front posts at once too, and the keys behind it go when it is left', async () => {
        const paste = order.place();
        const key = order.run(send('Enter'));
        void order.run(send('x'));
        expect(posted).toEqual([]);
        expect(order.waiting).toBe(true);

        void paste.run(send('select'));
        void paste.run(send('paste'));
        expect(posted, 'the paste itself waits for nobody').toEqual(['select', 'paste']);
        paste.leave();
        expect(posted).toEqual(['select', 'paste', 'Enter', 'x']);
        expect(order.waiting).toBe(false);
        await expect(key, 'the key gets its own reply').resolves.toBe('Enter');
    });

    it('two pastes land in the order they were asked for, whichever is read first', () => {
        const first = order.place();
        void order.run(send('between'));
        const second = order.place();
        void order.run(send('after'));
        void second.run(send('second'));
        second.leave();
        expect(posted).toEqual([]);
        void first.run(send('first'));
        first.leave();
        expect(posted).toEqual(['first', 'between', 'second', 'after']);
    });

    it('a paste that brings nothing lets the keys through', () => {
        const paste = order.place();
        void order.run(send('x'));
        paste.leave();
        paste.leave();
        expect(posted).toEqual(['x']);
    });

    it('nobody answers the browser: the keys go after a moment, the paste when it comes', () => {
        const paste = order.place();
        void order.run(send('x'));
        vi.advanceTimersByTime(LONGEST_WAIT_MS - 1);
        expect(posted).toEqual([]);
        vi.advanceTimersByTime(1);
        expect(posted).toEqual(['x']);
        void order.run(send('y'));
        void paste.run(send('paste'));
        paste.leave();
        expect(posted).toEqual(['x', 'y', 'paste']);
        expect(order.waiting).toBe(false);
    });

    it('a paste that is on its way is waited for: nobody is asked anything', () => {
        const paste = order.place();
        void order.run(send('x'));
        vi.advanceTimersByTime(LONGEST_WAIT_MS - 1);
        paste.coming();
        vi.advanceTimersByTime(LONGEST_READ_MS - 1);
        void order.run(send('Enter'));
        expect(posted).toEqual([]);
        void paste.run(send('paste'));
        paste.leave();
        expect(posted).toEqual(['paste', 'x', 'Enter']);
        expect(vi.getTimerCount()).toBe(0);
    });

    it('but not for ever, and one that comes too late holds nothing up', () => {
        const paste = order.place();
        paste.coming();
        void order.run(send('x'));
        vi.advanceTimersByTime(LONGEST_READ_MS);
        expect(posted).toEqual(['x']);
        paste.coming();
        expect(vi.getTimerCount()).toBe(0);
        void order.run(send('y'));
        void paste.run(send('paste'));
        paste.leave();
        expect(posted).toEqual(['x', 'y', 'paste']);
    });

    it('what was typed behind a dialog that has to stay is for nobody (#1493)', () => {
        const dialog = order.place();
        dialog.coming();
        void order.run(send('x'));
        const paste = order.place();
        void order.run(send('y'));
        dialog.drop();
        void paste.run(send('paste'));
        paste.leave();
        expect(posted).toEqual(['paste']);
        expect(order.waiting).toBe(false);
        void order.run(send('z'));
        dialog.drop();
        expect(posted).toEqual(['paste', 'z']);
        expect(vi.getTimerCount()).toBe(0);
    });

    it('a patient place is waited for however long it takes (#259)', () => {
        void order.run(send('for the old document'));
        const document = order.patientPlace();
        const paste = order.place();
        void order.run(send('x'));
        vi.advanceTimersByTime(10 * LONGEST_WAIT_MS);
        void paste.run(send('paste'));
        expect(posted).toEqual(['for the old document']);
        document.leave();
        document.leave();
        expect(posted, 'the paste was given up meanwhile').toEqual([
            'for the old document',
            'paste',
            'x',
        ]);
        expect(order.waiting).toBe(false);
    });

    it('without an engine everything waits, and goes in its order when there is one (#98)', async () => {
        const paste = order.place();
        order.hold();
        void order.run(send('x'));
        void paste.run(send('paste'));
        paste.leave();
        const key = order.run(send('Enter'));
        expect(order.waiting).toBe(true);
        /* However long it takes. */
        vi.advanceTimersByTime(10 * LONGEST_WAIT_MS);
        expect(posted).toEqual([]);
        order.release();
        expect(posted).toEqual(['paste', 'x', 'Enter']);
        await expect(key).resolves.toBe('Enter');
        expect(order.waiting).toBe(false);
    });

    it('says what waits that only this page has (#98, #1273)', () => {
        const key = (text: string) => ({ type: 'INSERT_TEXT', text }) as Command;
        order.hold();
        expect(order.ahead, 'nothing was typed').toEqual([]);
        void order.run(send('x'), key('x'));
        void order.run(send('cut'));
        const paste = order.place();
        void paste.run(send('text'), key('text'));
        expect(order.ahead).toEqual([key('x'), undefined, key('text')]);
        paste.leave();
        order.release();
        expect(order.ahead).toEqual([]);

        for (const kind of ['place', 'patientPlace'] as const) {
            const awaited = order[kind]();
            expect(order.ahead, 'a paste that is read is no text yet').toEqual([]);
            void order.run(send('y'), key('y'));
            expect(order.ahead, 'where it goes is not certain yet').toEqual([undefined]);
            order.hold();
            awaited.leave();
            expect(order.ahead).toEqual([key('y')]);
            order.release();
        }
    });

    it('says how much of it is for the document that comes (#1436)', () => {
        const paste = order.place();
        void order.run(send('behind the paste'));
        expect(order.forNext, 'a paste is for this one').toBe(0);
        const document = order.patientPlace();
        expect(order.forNext).toBe(0);
        void order.run(send('x'));
        void order.place().run(send('y'));
        expect([order.ahead.length, order.forNext]).toEqual([3, 2]);
        document.leave();
        expect(order.forNext, 'it is there, or does not come').toBe(0);
        paste.leave();
        expect(posted).toEqual(['behind the paste', 'x', 'y']);
    });

    it('a paste that is still reading when the engine is back keeps its place (#98)', () => {
        order.hold();
        const paste = order.place();
        void order.run(send('x'));
        order.release();
        expect(posted).toEqual([]);
        void paste.run(send('paste'));
        paste.leave();
        expect(posted).toEqual(['paste', 'x']);
    });

    it('nor does a paste that comes too late go ahead of the engine (#98)', () => {
        const paste = order.place();
        vi.advanceTimersByTime(LONGEST_WAIT_MS);
        order.hold();
        void order.run(send('x'));
        void paste.run(send('paste'));
        expect(posted).toEqual([]);
        order.release();
        expect(posted).toEqual(['x', 'paste']);
        expect(order.waiting).toBe(false);
    });

    it('a post that fails tells its own caller and stops nobody', async () => {
        const paste = order.place();
        const key = order.run(() => Promise.reject(new Error('trap')));
        void order.run(send('x'));
        const failed = expect(key).rejects.toThrow('trap');
        paste.leave();
        await failed;
        expect(posted).toEqual(['x']);
    });
});

/* A key that asks the client itself overtakes a paste that is still read, and no
 * test of that key would notice. So the source is read. */
it('no key of the text input goes past the order', () => {
    const file = new URL('../components/HiddenInput.tsx', import.meta.url);
    const source = readFileSync(fileURLToPath(file), 'utf8');
    const from = source.indexOf('const onCompositionStart');
    const keys = source.slice(from, source.indexOf('const prefetch = ', from));
    expect(keys).toContain('const onKeyDown');
    expect(keys).not.toContain('.dispatch(');
});
