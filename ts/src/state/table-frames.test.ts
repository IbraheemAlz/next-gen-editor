/* Issue #1175 — the tables of a page are asked for once per layout. */
import { describe, expect, it, vi } from 'vitest';
import type { Event, TableFrame } from '@nge/core';
import { TableFrames } from './table-frames';

const table = (left: number): TableFrame => ({
    table_path: { steps: [] },
    rtl: false,
    left,
    right: left + 100,
    rows: [],
});
const painted = { type: 'PAINTED' } as Event;
const selection = (more: object = {}): Event =>
    ({ type: 'SELECTION_CHANGED', zoom: 1, document_revision: 1, ...more }) as Event;
/** On a page that was painted. */
const framesOf = (ask: (page: number) => Promise<readonly TableFrame[]>): TableFrames => {
    const frames = new TableFrames(ask);
    frames.event(painted);
    return frames;
};
const settled = async (): Promise<void> => {
    for (let i = 0; i < 5; i += 1) await Promise.resolve();
};

describe('the tables of a page', () => {
    it('are asked for when the pointer is there, once per layout', async () => {
        const ask = vi.fn(async () => [table(10)]);
        const frames = framesOf(ask);
        const answered = vi.fn();
        expect(frames.on(0, answered)).toEqual([]);
        frames.on(0);
        expect(ask).toHaveBeenCalledTimes(1);
        await settled();
        expect(answered).toHaveBeenCalledExactlyOnceWith([table(10)]);
        expect(frames.on(0)).toEqual([table(10)]);
        expect(ask).toHaveBeenCalledTimes(1);
        /* A paint may have moved them; the old answer serves meanwhile. */
        frames.event(painted);
        expect(ask).toHaveBeenCalledTimes(1);
        expect(frames.on(0)).toEqual([table(10)]);
        expect(ask).toHaveBeenCalledTimes(2);
        await settled();
        frames.on(1);
        expect(ask).toHaveBeenLastCalledWith(1);
    });

    it('have lines that stay where the document may not be changed', () => {
        const frames = framesOf(async () => []);
        const fixed = (more: object): boolean => {
            frames.event(selection(more));
            return frames.fixed;
        };
        expect(fixed({})).toBe(false);
        expect(fixed({ protection: 'readOnly' })).toBe(true);
        expect(fixed({ protection: 'trackedChanges' })).toBe(false);
        expect(fixed({ markup_view: 'ORIGINAL' })).toBe(true);
        expect(fixed({ markup_view: 'ALL_MARKUP' })).toBe(false);
    });

    it('are not asked for before there is a page', () => {
        const ask = vi.fn(async () => [table(10)]);
        expect(new TableFrames(ask).on(0)).toEqual([]);
        expect(ask).not.toHaveBeenCalled();
    });

    it('that were asked for in front of a paint are asked for again', async () => {
        const ask = vi.fn(async () => [table(10)]);
        const frames = framesOf(ask);
        frames.on(0);
        frames.event(painted);
        await settled();
        frames.on(0);
        expect(ask).toHaveBeenCalledTimes(2);
    });

    it('of another text or size are forgotten, a moved caret changes nothing', async () => {
        const ask = vi.fn(async () => [table(10)]);
        const frames = framesOf(ask);
        frames.event(selection());
        frames.on(0);
        await settled();
        frames.event(selection());
        expect(frames.on(0)).toHaveLength(1);
        expect(ask).toHaveBeenCalledTimes(1);
        frames.event(selection({ zoom: 2 }));
        expect(frames.on(0)).toEqual([]);
        await settled();
        frames.event(selection({ zoom: 2, editing_story: { area: 'Header', rid: 'a', page: 0 } }));
        expect(frames.on(0)).toEqual([]);
    });

    it('that an edit changed are named in no command', async () => {
        const answered = vi.fn();
        const frames = framesOf(async () => [table(10)]);
        frames.event(selection());
        frames.on(0, answered);
        /* The answer is one about the document before this edit. */
        frames.event(selection({ document_revision: 2 }));
        await settled();
        expect(answered).not.toHaveBeenCalled();
        expect(frames.on(0, answered)).toEqual([]);
        await settled();
        expect(answered).toHaveBeenCalledTimes(1);
        frames.event(painted);
        expect(frames.on(0)).toEqual([table(10)]);
        await settled();
        frames.event({ type: 'DOCUMENT_LOADED' } as Event);
        expect(frames.on(0)).toEqual([]);
    });

    it('are asked for again after a refusal', async () => {
        const quiet = vi.spyOn(console, 'error').mockImplementation(() => undefined);
        const ask = vi.fn().mockRejectedValueOnce(new Error('gone')).mockResolvedValue([table(3)]);
        const frames = framesOf(ask);
        frames.on(0);
        await settled();
        frames.on(0);
        await settled();
        expect(frames.on(0)).toEqual([table(3)]);
        expect(quiet).toHaveBeenCalledTimes(1);
        quiet.mockRestore();
    });
});
