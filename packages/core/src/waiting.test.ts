import { afterEach, beforeEach, expect, test, vi } from 'vitest';
import { Waiting } from './waiting';

const later = (ms: number) => vi.advanceTimersByTime(ms);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

const start = () => {
    const told: boolean[] = [];
    return { told, waiting: new Waiting<object>((working) => told.push(working), 1000) };
};

test('a command answered within the second says nothing, however many there are', () => {
    const { told, waiting } = start();
    for (let i = 0; i < 40; i += 1) {
        const cmd = {};
        waiting.posted(cmd);
        later(900);
        waiting.answered(cmd);
    }
    later(5000);
    expect(told).toEqual([]);
});

test('a second without the answer is told, and so is its end', () => {
    const { told, waiting } = start();
    const cmd = {};
    waiting.posted(cmd);
    later(999);
    expect(told).toEqual([]);
    later(1);
    expect(told).toEqual([true]);
    later(8000);
    waiting.answered(cmd);
    expect(told).toEqual([true, false]);
});

test('letters typed ahead of the engine: what counts is how long the oldest waits', () => {
    const { told, waiting } = start();
    const letters = Array.from({ length: 30 }, () => ({}));
    /* One every 100 ms, each answered 500 ms later: always five on their way. */
    for (const [i, letter] of letters.entries()) {
        waiting.posted(letter);
        later(100);
        if (i >= 5) waiting.answered(letters[i - 5]!);
    }
    expect(told).toEqual([]);
    /* Now the engine rests: the oldest of them has 500 ms left. */
    later(400);
    expect(told).toEqual([]);
    later(200);
    expect(told).toEqual([true]);
});

test('what came behind a long command and waited as long keeps the sign up', () => {
    const { told, waiting } = start();
    const [long, letter] = [{}, {}];
    waiting.posted(long);
    later(100);
    waiting.posted(letter);
    later(5000);
    waiting.answered(long);
    expect(told).toEqual([true]);
    waiting.answered(letter);
    expect(told).toEqual([true, false]);
});

test('an engine that died answers nothing any more', () => {
    const { told, waiting } = start();
    waiting.posted({});
    later(3000);
    waiting.forget();
    expect(told).toEqual([true, false]);
    waiting.answered({});
    later(5000);
    expect(told).toEqual([true, false]);
});
