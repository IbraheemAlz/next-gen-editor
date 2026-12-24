/* Issue #445 - the password box: asked twice, one question at a time, and a
 * save waits for the answer. */
import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { Event } from '@nge/core';
import {
    createPasswordFlow,
    passwordText,
    type PasswordBox,
    type PasswordFlow,
} from './filePassword';

const DONE: Event = { type: 'DOCUMENT_PASSWORD', state: 'Set' };

let box: PasswordBox | undefined;
let set: ReturnType<typeof vi.fn<(password: string | undefined) => Promise<Event>>>;
let flow: PasswordFlow;

beforeEach(() => {
    box = undefined;
    set = vi.fn(async () => DONE);
    flow = createPasswordFlow({ set, onBox: (next) => (box = next) });
});

describe('the password box', () => {
    it('takes a password typed twice, and says that it is set', async () => {
        const asked = flow.ask('change');
        expect(box).toEqual({ question: 'change' });
        await flow.answer('one', 'one');
        expect(set.mock.calls).toEqual([['one']]);
        expect(box).toBeUndefined();
        expect(await asked).toBe(true);
    });

    it('sends nothing while the two differ', async () => {
        void flow.ask('change');
        await flow.answer('one', '');
        expect(box?.error).toBe('Type the password a second time.');
        await flow.answer('one', 'One');
        expect(box?.error).toBe('The passwords do not match.');
        flow.typed();
        expect(box).toEqual({ question: 'change' });
        await flow.answer('', '');
        expect(set).not.toHaveBeenCalled();
    });

    it('takes the password off only when that is asked for', async () => {
        const asked = flow.ask('save');
        await flow.remove();
        expect(set.mock.calls).toEqual([[undefined]]);
        expect(await asked).toBe(true);
    });

    it('stays open with the reason when the engine refuses or restarts', async () => {
        void flow.ask('change');
        set.mockResolvedValueOnce({
            type: 'ERROR',
            message: 'SetDocumentPassword: a password has at most 255 characters',
            kind: 'OutOfRange',
        } as Event);
        await flow.answer('x', 'x');
        expect(box?.error).toBe('a password has at most 255 characters');
        set.mockRejectedValueOnce(new Error('abandoned'));
        await flow.answer('x', 'x');
        expect(box?.error).toContain('the editor restarted');
        await flow.answer('x', 'x');
        expect(box).toBeUndefined();
    });

    it('Cancel ends the question, also while an answer is on its way', async () => {
        const first = flow.ask('save');
        flow.cancel();
        expect(await first).toBe(false);

        const second = flow.ask('save');
        const { promise, resolve } = Promise.withResolvers<Event>();
        set.mockReturnValueOnce(promise);
        const answered = flow.answer('one', 'one');
        flow.cancel();
        expect(await second).toBe(false);
        const third = flow.ask('change');
        resolve(DONE);
        await answered;
        /* The late answer is about the box that is gone. */
        expect(box).toEqual({ question: 'change' });
        flow.cancel();
        expect(await third).toBe(false);
    });

    it('a second Ctrl+S waits for the same answer', async () => {
        const saves = [flow.ask('save'), flow.ask('save')];
        await flow.answer('one', 'one');
        expect(await Promise.all(saves)).toEqual([true, true]);
        expect(set).toHaveBeenCalledTimes(1);
    });
});

describe('passwordText', () => {
    it('says which document a forgotten password belongs to', () => {
        expect(passwordText('save', true, 'Plan.docx')).toContain('“Plan.docx” has a password');
        expect(passwordText('save', true, undefined)).toContain('This document has a password');
    });

    it('tells a new password from a change', () => {
        expect(passwordText('change', false, 'Plan.docx')).toContain('without this password');
        expect(passwordText('change', true, 'Plan.docx')).toContain('Type a new one');
    });
});
