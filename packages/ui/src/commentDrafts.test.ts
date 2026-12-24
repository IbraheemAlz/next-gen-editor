import { createEffect, createRoot } from 'solid-js';
import { describe, expect, it } from 'vitest';
import type { EngineHandle, Event, LogicalRange, RecoveryReport } from '@nge/core';
import {
    NEW_COMMENT,
    answerOf,
    answerTo,
    commentDraftsFor,
    correctionOf,
    placeAgain,
} from './commentDrafts';

/* Issue #1164 - what somebody writes in a comment box is theirs until the
 * document has it. */

function rig() {
    let emit: (evt: Event) => void = () => {};
    let recovered: (report: RecoveryReport) => void = () => {};
    const engine = {
        subscribe: (fn: (evt: Event) => void) => ((emit = fn), () => {}),
        onRecovery: (fn: (report: RecoveryReport) => void) => ((recovered = fn), () => {}),
    } as unknown as EngineHandle;
    return {
        engine,
        drafts: commentDraftsFor(engine),
        event: (type: string) => emit({ type } as Event),
        recovery: (cause: string) => recovered({ cause } as RecoveryReport),
    };
}

const range = (from: number, to: number): LogicalRange => {
    const at = (offset: number) => ({
        path: { steps: [{ kind: 'BLOCK' as const, idx: 0 }] },
        offset,
    });
    return { start: at(from), end: at(to) };
};

const first = { id: 1, date: '2026-12-24T10:00:00Z', author: 'A', text: 'First' };
const second = { ...first, id: 2, text: 'Second' };

describe('commentDraftsFor', () => {
    it('is one store per engine, so every box of it shows the same words', () => {
        const { engine, drafts } = rig();
        const seen: (string | undefined)[] = [];
        createRoot(() => createEffect(() => seen.push(commentDraftsFor(engine).words(NEW_COMMENT))));
        drafts.write(NEW_COMMENT, 'half');
        drafts.drop(NEW_COMMENT);
        expect(seen).toEqual([undefined, 'half', undefined]);
    });

    it('keeps an answer to each comment apart', () => {
        const { drafts } = rig();
        drafts.write(answerTo(first), 'one');
        drafts.write(answerTo(second), 'two');
        drafts.drop(answerTo(first));
        expect(drafts.words(answerTo(first))).toBeUndefined();
        expect(drafts.words(answerTo(second))).toBe('two');
    });

    /* Issue #1420 - a correction was lost with a crash, and stood in the box of
     * the next comment once the one it was about had been undone. */
    describe.each([
        ['an answer', answerTo],
        ['a correction', correctionOf],
    ])('%s', (_, box) => {
        const later = '2026-12-24T10:00:07Z';
        const begun = (...lists: (typeof first)[][]) => {
            const { drafts } = rig();
            drafts.listed([first, second]);
            drafts.write(box(first), 'one');
            for (const list of lists) drafts.listed(list);
            return drafts.words(box(first));
        };

        it('waits for a comment that was undone', () => {
            expect(begun([second], [first, second])).toBe('one');
        });

        it('stays with a comment that was edited, or written again by a recovery', () => {
            const edited = { ...first, text: 'First, edited' };
            expect(begun([edited], [{ ...edited, date: later }])).toBe('one');
        });

        it('goes when the number names another comment', () => {
            expect(begun([second], [{ ...first, date: later, text: 'New' }])).toBeUndefined();
            expect(begun([{ ...first, author: 'B' }])).toBeUndefined();
        });
    });

    it.each(['DOCUMENT_LOADED', 'DOCUMENT_CLOSED'])('forgets all of it with %s', (type) => {
        const { drafts, event } = rig();
        drafts.write(NEW_COMMENT, 'half');
        drafts.write(answerTo(first), 'one');
        drafts.write(correctionOf(first), 'First, corr');
        drafts.place = { range: range(0, 5), revision: 1 };
        event(type);
        expect(drafts.words(NEW_COMMENT)).toBeUndefined();
        expect(drafts.words(answerTo(first))).toBeUndefined();
        expect(drafts.words(correctionOf(first))).toBeUndefined();
        expect(drafts.place).toBeUndefined();
    });

    it('outlives a crash, not a session that was restored in its place', () => {
        const { drafts, event, recovery } = rig();
        drafts.write(answerTo(first), 'one');
        drafts.write(correctionOf(first), 'First, corr');
        event('RECOVERED');
        recovery('trap');
        expect(drafts.words(answerTo(first))).toBe('one');
        expect(drafts.words(correctionOf(first))).toBe('First, corr');
        recovery('session-restore');
        expect(drafts.words(answerTo(first))).toBeUndefined();
        expect(drafts.words(correctionOf(first))).toBeUndefined();
    });
});

describe('placeAgain', () => {
    const begun = { range: range(6, 10), revision: 3 };

    it('goes back to the words the comment was begun on', () => {
        expect(placeAgain(begun, range(16, 16), 3)).toEqual(range(6, 10));
        expect(placeAgain(begun, undefined, 3)).toEqual(range(6, 10));
    });

    it('takes the text that is selected now', () => {
        expect(placeAgain(begun, range(11, 16), 3)).toBeUndefined();
    });

    it('does not go to a place in a text that was edited since', () => {
        expect(placeAgain(begun, range(16, 16), 4)).toBeUndefined();
        expect(placeAgain(undefined, range(16, 16), 4)).toBeUndefined();
    });
});

it('answerOf: an engine that stopped gave no answer', async () => {
    const evt = { type: 'SELECTION_CHANGED' } as Event;
    expect(await answerOf(Promise.resolve(evt))).toBe(evt);
    expect(await answerOf(Promise.reject(new Error('trapped')))).toBeUndefined();
});
