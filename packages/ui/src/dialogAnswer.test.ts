import { describe, expect, it, vi } from 'vitest';
import type { Event } from '@nge/core';
import { createAnswer } from './dialogAnswer';

const done = { type: 'NOOP' } as unknown as Event;
const refused = { type: 'ERROR', kind: 'InvalidArgument', message: 'SortTable: no such row' };

describe('the OK of a dialog', () => {
    it('closes when it is done, and when there was nothing to change', async () => {
        const close = vi.fn();
        const answer = createAnswer(close);
        await answer.send(() => Promise.resolve(done));
        await answer.send(() => undefined);
        expect(close).toHaveBeenCalledTimes(2);
        expect(answer.problem()).toBe('');
    });

    it('stays and says why it was refused, or that the editor restarted', async () => {
        const close = vi.fn();
        const answer = createAnswer(close);
        await answer.send(() => Promise.resolve(refused as Event));
        expect(answer.problem()).not.toBe('');
        await answer.send(() => Promise.reject(new Error('engine worker trapped')));
        expect(answer.problem()).toContain('the editor restarted');
        expect(answer.busy()).toBe(false);
        expect(close).not.toHaveBeenCalled();
    });

    it('waits for a press of its own when a box just refused its entry', async () => {
        const close = vi.fn();
        const answer = createAnswer(close);
        const ask = vi.fn(() => Promise.resolve(done));
        answer.refuse('Enter a width from 2 to 96.');
        await answer.send(ask);
        expect(ask).not.toHaveBeenCalled();
        expect(answer.problem()).toBe('Enter a width from 2 to 96.');
        answer.newPress();
        await answer.send(ask);
        expect(close).toHaveBeenCalledOnce();
    });

    it('is given once, however often Enter is pressed', async () => {
        const answer = createAnswer(() => undefined);
        const ask = vi.fn(() => Promise.resolve(done));
        await Promise.all([answer.send(ask), answer.send(ask)]);
        expect(ask).toHaveBeenCalledTimes(1);
    });
});
