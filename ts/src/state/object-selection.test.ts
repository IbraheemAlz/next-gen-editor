/* Issue #1024 - which picture the page shows as selected while commands are on
 * their way and answers to older ones come in. */
import { beforeEach, describe, expect, it } from 'vitest';
import type { Command, Event } from '../engine/types';
import { ObjectSelection, type ShownSelection } from './object-selection';

const path = (idx: number) => ({ steps: [{ kind: 'BLOCK' as const, idx }] });
const select = (idx: number, at = 3): Command => ({ type: 'SELECT_OBJECT', path: path(idx), at });
const type: Command = { type: 'INSERT_TEXT', at: undefined, text: 'x' };
const bold: Command = { type: 'TOGGLE_FORMATTING', flag: 'Bold' } as unknown as Command;
const undo: Command = { type: 'UNDO' };

/** The reply of a command that leaves the picture of block `idx` selected
 *  (none: a caret). */
function selection(idx?: number, more: Record<string, unknown> = {}): Event {
    const at = (offset: number) => ({ path: path(idx ?? 0), offset });
    return {
        type: 'SELECTION_CHANGED',
        range: { start: at(3), end: at(idx === undefined ? 3 : 6) },
        selection_kind: idx === undefined ? { kind: 'LINEAR' } : { kind: 'OBJECT' },
        ...more,
    } as unknown as Event;
}
const object = (idx: number, more: Record<string, unknown> = {}) => ({
    path: path(idx),
    at: 3,
    story: undefined,
    ...more,
});

let shown: ShownSelection | undefined;
let lists: boolean[];
let mirror: ObjectSelection;
beforeEach(() => {
    lists = [];
    mirror = new ObjectSelection((what, listed) => {
        shown = what;
        lists.push(listed);
    });
    shown = undefined;
});

/** The engine answers `cmd`, as the client hands it on. */
function answer(cmd: Command, evt?: Event): void {
    mirror.answered(cmd, evt);
    if (evt) mirror.event(evt);
}

describe('a click on a picture', () => {
    it('shows it before the engine has answered, and what the engine says then', () => {
        const click = select(1);
        mirror.posted(click);
        expect(shown).toEqual(object(1));
        answer(click, selection(1));
        expect(shown).toEqual(object(1));
    });

    it('is not undone by the answer to an older command', () => {
        const click = select(1);
        mirror.posted(type);
        mirror.posted(click);
        answer(type, selection());
        expect(shown).toEqual(object(1));
        answer(click, selection(1));
        expect(shown).toEqual(object(1));
    });

    it('names the story the picture is in', () => {
        const story = { area: 'Header' as const, rid: 'rId7' };
        const click: Command = { type: 'SELECT_OBJECT', path: path(0), at: 3, story_area: 'Header', story_rid: 'rId7' };
        mirror.posted(click);
        expect(shown).toEqual(object(0, { story }));
        answer(click, selection(0, { editing_story: { ...story, page: 2 } }));
        expect(shown).toEqual(object(0, { story }));
    });

    it('that the engine refuses shows what is selected in fact', () => {
        for (const refusal of [{ type: 'ERROR', message: 'gone' } as Event, undefined]) {
            const click = select(4);
            mirror.event(selection(1));
            mirror.posted(click);
            answer(click, refusal);
            expect(shown).toEqual(object(1));
        }
    });
});

describe('leaving a picture', () => {
    beforeEach(() => mirror.event(selection(1)));

    it('takes it away at once; the caret waits for the answer', () => {
        mirror.posted(type);
        expect(shown).toBe('waiting');
        answer(type, selection());
        expect(shown).toBe('text');
    });

    it('needs its own answer: an older one still says the picture is selected', () => {
        const left: Command = { type: 'MOVE_CARET', direction: 'Left', extend: false };
        const click = select(1);
        mirror.posted(click);
        mirror.posted(left);
        answer(click, selection(1));
        expect(shown).toBe('waiting');
        answer(left, selection());
        expect(shown).toBe('text');
    });

    it('typing on does not keep the caret away', () => {
        const more = { ...type };
        mirror.posted(type);
        mirror.posted(more);
        answer(type, selection());
        expect(shown, 'the second letter is still on its way').toBe('text');
        answer(more, selection());
        expect(shown).toBe('text');
    });

    it('a composition, another document and a recovery show no picture', () => {
        const composed = { type: 'COMPOSITION_UPDATED' } as unknown as Event;
        for (const evt of [composed, { type: 'DOCUMENT_LOADED' } as unknown as Event]) {
            mirror.event(selection(1));
            mirror.event(evt);
            expect(shown, evt.type).toBe('text');
        }
        /* Nothing the retired engine was asked is answered any more. */
        mirror.event(selection(1));
        mirror.posted(type);
        mirror.event({ type: 'RECOVERED' } as unknown as Event);
        expect(shown).toBe('text');
        mirror.event(selection(2));
        expect(shown).toEqual(object(2));
    });
});

describe('a picture stays selected', () => {
    beforeEach(() => mirror.event(selection(1)));

    it('while it is formatted, resized, asked about', () => {
        const before = lists.length;
        const ask: Command = { type: 'GET_IMAGE_RECTS' };
        for (const cmd of [bold, ask]) {
            mirror.posted(cmd);
            expect(shown).toEqual(object(1));
        }
        answer(ask, { type: 'IMAGE_RECTS', images: [] });
        expect(lists.length, 'an answer about nothing here draws nothing').toBe(before);
        answer(bold, selection(1));
        expect(shown).toEqual(object(1));
    });

    it('through an Undo until the engine says where that went', () => {
        mirror.posted(undo);
        expect(shown).toEqual(object(1));
        answer(undo, selection(2));
        expect(shown).toEqual(object(2));
        mirror.posted(undo);
        answer(undo, selection());
        expect(shown).toBe('text');
    });

    it('is selected by whatever leaves it selected: an insert, Shift and an arrow (#1388)', () => {
        const over: Command = { type: 'MOVE_CARET', direction: 'Right', extend: true };
        for (const cmd of [{ type: 'INSERT_IMAGE' } as unknown as Command, over]) {
            mirror.posted(cmd);
            expect(shown).toBe('waiting');
            answer(cmd, selection(2));
            expect(shown).toEqual(object(2));
        }
        mirror.posted(over);
        answer(over, selection());
        expect(shown, 'and the letter behind it: text').toBe('text');
    });
});

it('a new list of pictures is drawn when it is the list of what is shown', () => {
    mirror.event(selection(1));
    const click = select(2);
    mirror.posted(click);
    lists = [];
    mirror.listed();
    expect(lists, 'it may be older than the click').toEqual([]);
    answer(click, selection(2));
    mirror.listed();
    expect(lists).toEqual([false, true]);
    expect(shown).toEqual(object(2));
});
