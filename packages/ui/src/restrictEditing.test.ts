/* Issues #447 / #1343 - the Restrict Editing box: a password is asked for only
 * where there is one, a new one twice, and a refusal stays in the box. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event, ProtectionMode } from '@nge/core';
import { createRestrictFlow, type RestrictBox, type RestrictFlow } from './restrictEditing';

const DONE = { type: 'SELECTION_CHANGED' } as Event;
const WRONG = {
    type: 'ERROR',
    kind: 'WrongPassword',
    message: 'StopProtection: the password is incorrect',
} as Event;

let box: RestrictBox | undefined;
let stop: ReturnType<typeof vi.fn<(password: string | undefined) => Promise<Event>>>;
let protect: ReturnType<
    typeof vi.fn<(mode: ProtectionMode, password: string | undefined) => Promise<Event>>
>;
let flow: RestrictFlow;

beforeEach(() => {
    box = undefined;
    stop = vi.fn(async () => DONE);
    protect = vi.fn(async () => DONE);
    flow = createRestrictFlow({ stop, protect, onBox: (next) => (box = next) });
    flow.open();
});

describe('stopping a protection', () => {
    it('without a password takes one click', async () => {
        await flow.stop('');
        expect(stop.mock.calls).toEqual([[undefined]]);
        expect(box).toBeUndefined();
    });

    it('asks for the password there is, and says when it is wrong', async () => {
        stop.mockImplementation(async (password) => (password === 'right' ? DONE : WRONG));
        await flow.stop('');
        expect(box).toEqual({ asksPassword: true });
        await flow.stop('');
        expect(box?.error).toBe('Type the password.');
        expect(stop).toHaveBeenCalledTimes(1);
        await flow.stop('guess');
        expect(box).toEqual({ asksPassword: true, error: 'the password is incorrect' });
        flow.typed();
        expect(box).toEqual({ asksPassword: true });
        await flow.stop('right');
        expect(box).toBeUndefined();
    });

    it('asks from the start again when the box is opened again', async () => {
        stop.mockResolvedValue(WRONG);
        await flow.stop('');
        flow.close();
        flow.open();
        expect(box).toEqual({ asksPassword: false });
    });
});

describe('protecting a document', () => {
    it('takes a password typed twice, or none', async () => {
        await flow.protect('forms', '', '');
        flow.open();
        await flow.protect('comments', 'one', 'one');
        expect(protect.mock.calls).toEqual([
            ['forms', undefined],
            ['comments', 'one'],
        ]);
        expect(box).toBeUndefined();
    });

    it('sends nothing while the two differ', async () => {
        await flow.protect('forms', 'one', '');
        expect(box?.error).toBe('Type the password a second time.');
        await flow.protect('forms', 'one', 'One');
        expect(box?.error).toBe('The passwords do not match.');
        await flow.protect('forms', '', 'one');
        expect(box?.error).toBe('The passwords do not match.');
        expect(protect).not.toHaveBeenCalled();
    });

    it('stays open with the reason when the engine refuses or restarts', async () => {
        protect.mockResolvedValueOnce({
            type: 'ERROR',
            kind: 'OutOfRange',
            message: 'ProtectDocument: a password has at most 255 characters',
        } as Event);
        await flow.protect('forms', 'x', 'x');
        expect(box?.error).toBe('a password has at most 255 characters');
        protect.mockRejectedValueOnce(new Error('abandoned'));
        await flow.protect('forms', 'x', 'x');
        expect(box?.error).toContain('the editor restarted');
        await flow.protect('forms', 'x', 'x');
        expect(box).toBeUndefined();
    });
});

it('an answer nobody waits for changes nothing, and one question runs at a time', async () => {
    const { promise, resolve } = Promise.withResolvers<Event>();
    stop.mockReturnValueOnce(promise);
    const first = flow.stop('');
    await flow.stop('');
    expect(stop).toHaveBeenCalledTimes(1);
    flow.close();
    flow.open();
    resolve(WRONG);
    await first;
    expect(box).toEqual({ asksPassword: false });
    await flow.stop('');
    expect(box).toBeUndefined();
});
