/* Issues #554 / #506 / #789 - the keyboard with a picture object-selected. */
import { describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../engine/types';
import {
    adjacentPicture,
    caretAtEdge,
    isModifierOnly,
    isTextKey,
    leavesPicture,
    pasteOver,
    pictureHittable,
    pictureSelection,
    planImageKey,
    runImageKey,
    selectsPicture,
    storyMatches,
    storyOfImage,
    type ImageKeyClient,
    type KeyedImage,
    type KeyInfo,
} from './image-keys';

const key = (k: string, mods: Partial<KeyInfo> = {}): KeyInfo => ({
    key: k,
    shiftKey: false,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    ...mods,
});

const LTR = { rtl: false };
const RTL = { rtl: true };

describe('leavesPicture', () => {
    const path = (idx: number) => ({ steps: [{ kind: 'BLOCK' as const, idx }] });
    const range = (idx: number, from: number, to = from) => ({
        start: { path: path(idx), offset: from },
        end: { path: path(idx), offset: to },
    });
    const img = { path: path(4), at: 7 };
    const before = range(0, 5);
    const answered = (cmd: Command, to = before, type = 'SELECTION_CHANGED'): boolean =>
        leavesPicture(cmd, { type, range: to } as unknown as Event, img, before);

    it('going to a page, a place or a match does, also where the caret is already', () => {
        const page: Command = { type: 'GO_TO_PAGE', page: 3 };
        expect(answered(page, range(9, 0))).toBe(true);
        expect(answered(page)).toBe(true);
        expect(answered({ type: 'GO_TO_PLACE', place: { type: 'HEADING', path: path(2) } })).toBe(true);
        expect(answered(page, before, 'ERROR'), 'there is no such page').toBe(false);
    });

    it('a value chosen for a content control does: the control is selected', () => {
        const choose: Command = {
            type: 'SET_CONTROL_VALUE',
            at: range(1, 4).start,
            value: { type: 'ITEM', index: 1 },
        };
        expect(answered(choose, range(1, 4, 9))).toBe(true);
        expect(answered(choose, before, 'ERROR'), 'its content is locked').toBe(false);
    });

    it('a comment that is selected does; its own selection and a key that left it do not', () => {
        const comment = range(1, 2, 8);
        const select = (r: typeof comment): Command => ({
            type: 'SET_SELECTION',
            range: r,
            caret: r.end,
        });
        expect(answered(select(comment), comment)).toBe(true);
        expect(answered(select(range(1, 7, 10))), 'the same bytes elsewhere').toBe(true);
        expect(answered(pictureSelection(img))).toBe(false);
        expect(answered(caretAtEdge({ path: path(2), at: 1 }, 'after'))).toBe(false);
    });

    it('an undone step elsewhere does; one that moves no caret was its own', () => {
        expect(answered({ type: 'UNDO' }, range(2, 1))).toBe(true);
        expect(answered({ type: 'REDO' }, range(2, 1))).toBe(true);
        expect(answered({ type: 'UNDO' })).toBe(false);
        expect(answered({ type: 'REQUEST_STATS' })).toBe(false);
    });
});

describe('planImageKey (#554)', () => {
    it('Delete and Backspace remove the picture', () => {
        expect(planImageKey(key('Delete'), LTR)).toEqual({ kind: 'delete' });
        expect(planImageKey(key('Backspace'), LTR)).toEqual({ kind: 'delete' });
        expect(planImageKey(key('Backspace', { ctrlKey: true }), LTR)).toEqual({ kind: 'delete' });
        expect(planImageKey(key('Delete', { altKey: true }), LTR)).toEqual({ kind: 'keep' });
    });

    it('Left / Right collapse to the visual edge in the direction of travel, no further motion', () => {
        expect(planImageKey(key('ArrowLeft'), LTR)).toEqual({
            kind: 'caret',
            edge: 'before',
            consume: true,
        });
        expect(planImageKey(key('ArrowRight'), LTR)).toEqual({
            kind: 'caret',
            edge: 'after',
            consume: true,
        });
    });

    it('in an RTL paragraph the visual left edge is the byte AFTER the picture', () => {
        expect(planImageKey(key('ArrowLeft'), RTL)).toEqual({
            kind: 'caret',
            edge: 'after',
            consume: true,
        });
        expect(planImageKey(key('ArrowRight'), RTL)).toEqual({
            kind: 'caret',
            edge: 'before',
            consume: true,
        });
    });

    it('Up goes from before the picture, Down from after it, then the motion applies', () => {
        for (const rtl of [false, true]) {
            expect(planImageKey(key('ArrowUp'), { rtl })).toEqual({
                kind: 'caret',
                edge: 'before',
                motion: { direction: 'Up', extend: false },
                consume: true,
            });
            expect(planImageKey(key('ArrowDown'), { rtl })).toEqual({
                kind: 'caret',
                edge: 'after',
                motion: { direction: 'Down', extend: false },
                consume: true,
            });
        }
    });

    it('Shift extends across the picture from the edge behind the travel', () => {
        expect(planImageKey(key('ArrowRight', { shiftKey: true }), LTR)).toEqual({
            kind: 'caret',
            edge: 'before',
            motion: { direction: 'Right', extend: true },
            consume: true,
        });
        expect(planImageKey(key('ArrowLeft', { shiftKey: true }), LTR)).toEqual({
            kind: 'caret',
            edge: 'after',
            motion: { direction: 'Left', extend: true },
            consume: true,
        });
        /* RTL swaps the edges but not the motion. */
        expect(planImageKey(key('ArrowRight', { shiftKey: true }), RTL)).toEqual({
            kind: 'caret',
            edge: 'after',
            motion: { direction: 'Right', extend: true },
            consume: true,
        });
        expect(planImageKey(key('ArrowDown', { shiftKey: true }), LTR)).toMatchObject({
            motion: { direction: 'Down', extend: true },
        });
    });

    it('Ctrl+Left / Ctrl+Right jump a word away from the picture', () => {
        expect(planImageKey(key('ArrowLeft', { ctrlKey: true }), LTR)).toEqual({
            kind: 'caret',
            edge: 'before',
            motion: { direction: 'WordLeft', extend: false },
            consume: true,
        });
        expect(planImageKey(key('ArrowRight', { metaKey: true }), LTR)).toEqual({
            kind: 'caret',
            edge: 'after',
            motion: { direction: 'WordRight', extend: false },
            consume: true,
        });
    });

    it('the arrows move a floating picture, with Ctrl by one pixel (#853)', () => {
        const FLOATING = { rtl: false, floating: true };
        const moved = (k: string, mods: Partial<KeyInfo> = {}, img = FLOATING) =>
            planImageKey(key(k, mods), img);
        expect(moved('ArrowLeft')).toEqual({ kind: 'nudge', dx: -1, dy: 0, fine: false });
        expect(moved('ArrowRight')).toEqual({ kind: 'nudge', dx: 1, dy: 0, fine: false });
        expect(moved('ArrowUp')).toEqual({ kind: 'nudge', dx: 0, dy: -1, fine: false });
        expect(moved('ArrowDown', { ctrlKey: true })).toEqual({
            kind: 'nudge',
            dx: 0,
            dy: 1,
            fine: true,
        });
        expect(moved('ArrowLeft', { metaKey: true })).toMatchObject({ dx: -1, fine: true });
        /* On the page left is left, whichever way the text runs. */
        expect(moved('ArrowLeft', {}, { rtl: true, floating: true })).toMatchObject({ dx: -1 });
        /* Shift extends the text selection, Alt is not the picture's. */
        expect(moved('ArrowRight', { shiftKey: true })).toMatchObject({
            kind: 'caret',
            motion: { direction: 'Right', extend: true },
        });
        expect(moved('ArrowRight', { altKey: true })).toEqual({ kind: 'keep' });
        /* Every other key is what it is for a picture in the line. */
        expect(moved('Delete')).toEqual({ kind: 'delete' });
        expect(moved('Tab')).toEqual({ kind: 'step', forward: true });
    });

    it('Escape leaves the selection with the caret before the picture and stops there', () => {
        expect(planImageKey(key('Escape'), LTR)).toEqual({
            kind: 'caret',
            edge: 'before',
            consume: true,
        });
    });

    it('typing, Enter and IME keys put the caret AFTER the picture and go on (#780: Word acts behind it)', () => {
        /* A letter, a capital, an Arabic letter, a digit, a space, a
           supplementary-plane character (one scalar, two UTF-16 units), the
           Enter key, and the placeholders an input method reports. */
        for (const k of ['a', 'A', 'ي', '7', ' ', '\u{1F600}', 'Enter', 'Process', 'Dead', 'Unidentified']) {
            for (const img of [LTR, RTL]) {
                /* LOGICAL end whatever the direction: the character is
                   inserted behind the picture's sentinel. */
                expect(planImageKey(key(k, { shiftKey: k === 'A' }), img), k).toEqual({
                    kind: 'caret',
                    edge: 'after',
                    consume: false,
                });
            }
        }
        /* Shift+Enter (a line break) is still Enter. */
        expect(planImageKey(key('Enter', { shiftKey: true }), LTR)).toEqual({
            kind: 'caret',
            edge: 'after',
            consume: false,
        });
    });

    it('Home / End and the other named keys put the caret BEFORE the picture and go on', () => {
        const before = { kind: 'caret', edge: 'before', consume: false };
        for (const k of ['Home', 'End', 'Insert', 'ContextMenu']) {
            expect(planImageKey(key(k), LTR), k).toEqual(before);
        }
        /* Shift+PageUp / PageDown extend a text selection from there. */
        for (const k of ['PageUp', 'PageDown']) {
            expect(planImageKey(key(k, { shiftKey: true }), LTR), k).toEqual(before);
        }
    });

    it('Tab / Shift+Tab go to another picture, PageUp / PageDown scroll (#789, Word for the web)', () => {
        for (const img of [LTR, RTL]) {
            expect(planImageKey(key('Tab'), img)).toEqual({ kind: 'step', forward: true });
            expect(planImageKey(key('Tab', { shiftKey: true }), img)).toEqual({
                kind: 'step',
                forward: false,
            });
            expect(planImageKey(key('PageDown'), img)).toEqual({ kind: 'scroll', forward: true });
            expect(planImageKey(key('PageUp'), img)).toEqual({ kind: 'scroll', forward: false });
        }
        /* The browser's and the editor's other chords stay what they are. */
        expect(planImageKey(key('Tab', { ctrlKey: true }), LTR)).toEqual({ kind: 'keep' });
        expect(planImageKey(key('PageDown', { ctrlKey: true }), LTR)).toEqual({ kind: 'keep' });
    });

    it('isTextKey: one scalar or an input-method placeholder, never a named key', () => {
        for (const k of ['a', 'Z', 'ي', '1', ' ', '@', '\u{1F600}', 'Process', 'Dead', 'Unidentified']) {
            expect(isTextKey(k), k).toBe(true);
        }
        for (const k of ['Enter', 'Tab', 'Home', 'F1', 'ArrowLeft', 'Escape', 'Delete', '']) {
            expect(isTextKey(k), k).toBe(false);
        }
    });

    it('AltGr (Ctrl+Alt) types a character, so it is typing: after the picture', () => {
        const typing = { kind: 'caret', edge: 'after', consume: false };
        expect(planImageKey(key('@', { ctrlKey: true, altKey: true }), LTR)).toEqual(typing);
        /* Issue #678 - by the browser's AltGraph state too, whichever of
           Ctrl / Alt it reports beside it: AltGr+V (`@` on a Czech layout)
           pastes nothing, AltGr+C (`&`) copies nothing. */
        const altGraph = { getModifierState: (k: string) => k === 'AltGraph' };
        for (const mods of [{}, { ctrlKey: true }, { ctrlKey: true, altKey: true }]) {
            expect(planImageKey(key('@', { code: 'KeyV', ...mods, ...altGraph }), LTR)).toEqual(typing);
            expect(planImageKey(key('&', { code: 'KeyC', ...mods, ...altGraph }), LTR)).toEqual(typing);
        }
    });

    it('Ctrl/Cmd+V and Ctrl/Cmd+Shift+V keep the picture selected: the paste replaces it (#789)', () => {
        for (const mods of [{ ctrlKey: true }, { metaKey: true }]) {
            expect(planImageKey({ ...key('v', mods), code: 'KeyV' }, LTR)).toEqual({ kind: 'clipboard' });
            expect(
                planImageKey({ ...key('V', { ...mods, shiftKey: true }), code: 'KeyV' }, RTL),
            ).toEqual({ kind: 'clipboard' });
        }
    });

    it('Ctrl/Cmd+C and Ctrl/Cmd+X act on the picture itself (#506)', () => {
        expect(planImageKey({ ...key('c', { ctrlKey: true }), code: 'KeyC' }, LTR)).toEqual({
            kind: 'clipboard',
        });
        expect(planImageKey({ ...key('x', { metaKey: true }), code: 'KeyX' }, RTL)).toEqual({
            kind: 'clipboard',
        });
        /* Layout-independent: an Arabic layout reports another `key` at the
           C position. */
        /* Issue #971 - Dvorak has C where US has I. */
        expect(planImageKey({ ...key('c', { ctrlKey: true }), code: 'KeyI' }, LTR)).toEqual({
            kind: 'clipboard',
        });
        expect(planImageKey({ ...key('ؤ', { ctrlKey: true }), code: 'KeyC' }, LTR)).toEqual({
            kind: 'clipboard',
        });
        /* Ctrl+Shift+C is not copy. */
        expect(
            planImageKey({ ...key('C', { ctrlKey: true, shiftKey: true }), code: 'KeyC' }, LTR),
        ).toEqual({ kind: 'keep' });
    });

    it('other chords and function keys are not the picture\'s: the selection just drops', () => {
        expect(planImageKey({ ...key('f', { ctrlKey: true }), code: 'KeyF' }, LTR)).toEqual({ kind: 'keep' });
        expect(planImageKey(key('b', { metaKey: true }), LTR)).toEqual({ kind: 'keep' });
        expect(planImageKey(key('F9'), LTR)).toEqual({ kind: 'keep' });
        expect(planImageKey(key('ArrowLeft', { altKey: true }), LTR)).toEqual({ kind: 'keep' });
    });

    it('a bare modifier press changes nothing (it must not drop the selection)', () => {
        for (const k of ['Shift', 'Control', 'Alt', 'Meta', 'AltGraph']) {
            expect(isModifierOnly(k)).toBe(true);
            expect(planImageKey(key(k), LTR)).toEqual({ kind: 'ignore' });
        }
        expect(isModifierOnly('a')).toBe(false);
    });
});

const body = (extra: Partial<KeyedImage> = {}): KeyedImage => ({
    path: { steps: [{ kind: 'BLOCK', idx: 2 }] },
    at: 5,
    story: [],
    storyRid: '',
    rtl: false,
    ...extra,
});

const boxed = body({
    path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
    story: [{ path: { steps: [{ kind: 'BLOCK', idx: 1 }] }, at: 0 }],
    storyRid: '1@0',
});

/** A picture of the header being edited (#573, below). */
const inHeader = body({
    path: { steps: [{ kind: 'BLOCK', idx: 0 }] },
    at: 7,
    storyRid: 'rId7',
    storyArea: 'Header',
});

describe('caretAtEdge', () => {
    it('before = the sentinel offset, after = past its 3 bytes', () => {
        const pos = (offset: number) => ({ path: body().path, offset });
        expect(caretAtEdge(body(), 'before')).toEqual({
            type: 'SET_SELECTION',
            range: { start: pos(5), end: pos(5) },
            caret: pos(5),
        });
        expect(caretAtEdge(body(), 'after')).toMatchObject({ caret: pos(8) });
    });
});

describe('pictureSelection / selectsPicture (#506)', () => {
    const start = { path: body().path, offset: 5 };
    const end = { path: body().path, offset: 8 };

    it('selects exactly the sentinel, caret after it', () => {
        expect(pictureSelection(body())).toEqual({ type: 'SET_SELECTION', range: { start, end }, caret: end });
    });

    const reply = (s: number, e: number, story?: { area: string; rid: string }): Event =>
        ({
            type: 'SELECTION_CHANGED',
            ...(story ? { editing_story: story } : {}),
            range: { start: { ...start, offset: s }, end: { ...end, offset: e } },
        }) as unknown as Event;

    it('accepts only the engine selecting that very picture, in its own story', () => {
        expect(selectsPicture(reply(5, 8), body())).toBe(true);
        expect(selectsPicture(reply(5, 5), body()), 'clamped elsewhere').toBe(false);
        expect(selectsPicture(reply(5, 8, { area: 'TextBox', rid: '1@0' }), body()), 'in a box').toBe(false);
        expect(selectsPicture(reply(5, 8, { area: 'TextBox', rid: '1@0' }), boxed)).toBe(true);
        expect(selectsPicture(reply(5, 8, { area: 'TextBox', rid: '2@0' }), boxed)).toBe(false);
        expect(selectsPicture(reply(5, 8), boxed), 'still in the body').toBe(false);
        expect(selectsPicture({ type: 'PONG' } as Event, body())).toBe(false);
    });
});

describe('pasteOver (#789)', () => {
    it('replaces a picture the user selected: its sentinel, from where it starts', () => {
        expect(pasteOver(body(), false)).toEqual({
            select: pictureSelection(body()),
            at: { path: body().path, offset: 5 },
        });
    });

    it('keeps a picture that was only just put in: the paste goes to the caret behind it', () => {
        expect(pasteOver(body(), true)).toBeUndefined();
    });
});

/* Issue #789 - Tab / Shift+Tab: the next / previous picture of the same
 * story in document order, whatever order the engine lists them in. */
describe('adjacentPicture (#789)', () => {
    const block = (idx: number) => ({ kind: 'BLOCK', idx }) as const;
    const cell = (row: number, col: number) => ({ kind: 'CELL', row, col }) as const;
    const at = (steps: KeyedImage['path']['steps'], offset: number): KeyedImage =>
        body({ path: { steps }, at: offset });
    /* A paragraph with two pictures, a table with pictures in three cells
       (one of them in a nested table), a last paragraph. */
    const order = [
        at([block(2)], 5),
        at([block(2)], 8),
        at([block(3), cell(0, 1), block(0)], 4),
        at([block(3), cell(1, 0), block(0)], 0),
        at([block(3), cell(1, 0), block(1), cell(0, 0), block(0)], 0),
        at([block(3), cell(1, 0), block(2)], 0),
        at([block(10)], 0),
    ];
    /* The painter's order: floats after the text, pages mixed. */
    const listed = [order[5]!, order[1]!, order[6]!, order[0]!, order[3]!, order[2]!, order[4]!, boxed];

    it('walks every picture of the story in document order, both ways', () => {
        for (const [i, from] of order.entries()) {
            expect(adjacentPicture(listed, from, true), `next of ${i}`).toBe(order[i + 1]);
            expect(adjacentPicture(listed, from, false), `previous of ${i}`).toBe(order[i - 1]);
        }
    });

    it('stays inside the story: a box or a header has its own walk', () => {
        const second = { ...boxed, at: 20 };
        const all = [...listed, second, inHeader];
        expect(adjacentPicture(all, boxed, true)).toBe(second);
        expect(adjacentPicture(all, second, true)).toBeUndefined();
        expect(adjacentPicture(all, inHeader, true)).toBeUndefined();
        expect(adjacentPicture(all, inHeader, false)).toBeUndefined();
        expect(adjacentPicture(all, order[6]!, true), 'the body ends there').toBeUndefined();
    });

    it('the only picture has no neighbour', () => {
        expect(adjacentPicture([order[0]!], order[0]!, true)).toBeUndefined();
        expect(adjacentPicture([order[0]!], order[0]!, false)).toBeUndefined();
    });
});

describe('storyMatches', () => {
    it('a body picture needs the body, a box picture needs ITS box', () => {
        expect(storyMatches(body(), undefined)).toBe(true);
        expect(storyMatches(body(), { area: 'TextBox', rid: '1@0' })).toBe(false);
        expect(storyMatches(boxed, { area: 'TextBox', rid: '1@0' })).toBe(true);
        expect(storyMatches(boxed, { area: 'TextBox', rid: '2@0' })).toBe(false);
        expect(storyMatches(boxed, undefined)).toBe(false);
        expect(storyMatches(boxed, { area: 'Header', rid: '1@0' })).toBe(false);
    });
});

function fakeClient(replies: Event[] = []): ImageKeyClient & { sent: Command[] } {
    const sent: Command[] = [];
    return {
        sent,
        dispatch: vi.fn(async (cmd: Command) => {
            sent.push(cmd);
            return replies.shift() ?? ({ type: 'PONG' } as Event);
        }),
    };
}

describe('runImageKey (#554)', () => {
    it('Delete on a body picture is ONE DELETE_RANGE over its sentinel, and the key is consumed', () => {
        const c = fakeClient();
        const plan = planImageKey(key('Delete'), LTR);
        const res = runImageKey(plan, body(), c, undefined);
        expect(res.outcome).toBe('consumed');
        expect(res.keepObject).toBe(false);
        /* The caret stays hidden until the delete's reply placed it. */
        expect(res.settled).toBeInstanceOf(Promise);
        expect(c.sent).toEqual([
            {
                type: 'DELETE_RANGE',
                range: {
                    start: { path: body().path, offset: 5 },
                    end: { path: body().path, offset: 8 },
                },
            },
        ]);
    });

    it('Left posts only the caret placement; Up posts the placement THEN the motion', () => {
        const left = fakeClient();
        expect(runImageKey(planImageKey(key('ArrowLeft'), LTR), body(), left, undefined).outcome).toBe(
            'consumed',
        );
        expect(left.sent.map((c) => c.type)).toEqual(['SET_SELECTION']);

        const up = fakeClient();
        expect(runImageKey(planImageKey(key('ArrowUp'), LTR), body(), up, undefined).outcome).toBe(
            'consumed',
        );
        expect(up.sent.map((c) => c.type)).toEqual(['SET_SELECTION', 'MOVE_CARET']);
        expect(up.sent[1]).toEqual({ type: 'MOVE_CARET', direction: 'Up', extend: false });
    });

    it('the caret hold waits for the LAST command the key posted (#506)', async () => {
        let release!: (e: Event) => void;
        const order: string[] = [];
        const c: ImageKeyClient = {
            dispatch: (cmd: Command) => {
                order.push(cmd.type);
                return cmd.type === 'MOVE_CARET'
                    ? new Promise<Event>((r) => (release = r))
                    : Promise.resolve({ type: 'PONG' } as Event);
            },
        };
        const res = runImageKey(planImageKey(key('ArrowDown'), LTR), body(), c, undefined);
        let settled = false;
        void res.settled!.then(() => (settled = true));
        await new Promise((r) => setTimeout(r, 0));
        expect(order).toEqual(['SET_SELECTION', 'MOVE_CARET']);
        expect(settled, 'not before the motion answered').toBe(false);
        release({ type: 'PONG' } as Event);
        await vi.waitFor(() => expect(settled).toBe(true));
    });

    it('typing and Enter place the caret AFTER the sentinel (at + 3) and let the key go on (#780)', () => {
        for (const k of ['x', 'Enter']) {
            const c = fakeClient();
            const res = runImageKey(planImageKey(key(k), LTR), body(), c, undefined);
            expect(res.outcome, k).toBe('continue');
            expect(res.keepObject, k).toBe(false);
            expect(c.sent, k).toEqual([caretAtEdge(body(), 'after')]);
            /* The sentinel is at 5..8: the caret is past it, at 8. */
            expect(c.sent[0], k).toMatchObject({ caret: { offset: 8 } });
        }
    });

    it('Home places the caret before the picture and lets the key go on', () => {
        const c = fakeClient();
        const res = runImageKey(planImageKey(key('Home'), LTR), body(), c, undefined);
        expect(res.outcome).toBe('continue');
        expect(c.sent).toEqual([caretAtEdge(body(), 'before')]);
        expect(c.sent[0]).toMatchObject({ caret: { offset: 5 } });
    });

    it('Tab, PageUp / PageDown and a nudge act on the page: no caret, still selected, key consumed (#789, #853)', () => {
        const c = fakeClient();
        const calls: string[] = [];
        const view = {
            step: (forward: boolean) => calls.push(`step ${forward}`),
            scrollPage: (forward: boolean) => calls.push(`scroll ${forward}`),
            nudge: (dx: number, dy: number, fine: boolean) => calls.push(`nudge ${dx} ${dy} ${fine}`),
        };
        const img = body({ floating: true });
        const press = (k: string, mods: Partial<KeyInfo> = {}) =>
            runImageKey(planImageKey(key(k, mods), img), img, c, undefined, undefined, view);
        for (const res of [
            press('Tab'),
            press('Tab', { shiftKey: true }),
            press('PageUp'),
            press('PageDown'),
            press('ArrowUp'),
            press('ArrowRight', { ctrlKey: true }),
        ]) {
            expect(res).toEqual({ outcome: 'consumed', keepObject: true });
        }
        expect(calls).toEqual([
            'step true',
            'step false',
            'scroll false',
            'scroll true',
            'nudge 0 -1 false',
            'nudge 1 0 true',
        ]);
        expect(c.sent).toEqual([]);
    });

    it('typing in a story the engine is not editing posts nothing (the key goes on at the engine caret)', () => {
        const c = fakeClient();
        expect(runImageKey(planImageKey(key('x'), LTR), boxed, c, undefined).outcome).toBe('continue');
        expect(c.sent).toEqual([]);
    });

    it('typing in a box the engine IS editing places the caret after the sentinel in that box', () => {
        const c = fakeClient();
        runImageKey(planImageKey(key('x'), LTR), boxed, c, { area: 'TextBox', rid: '1@0' });
        expect(c.sent).toEqual([caretAtEdge(boxed, 'after')]);
        expect(c.sent[0]).toMatchObject({ caret: { path: boxed.path, offset: 8 } });
    });

    it('a chord the picture does not own posts nothing and holds no caret', () => {
        const c = fakeClient();
        const plan = planImageKey({ ...key('f', { ctrlKey: true }), code: 'KeyF' }, LTR);
        expect(runImageKey(plan, body(), c, undefined)).toEqual({ outcome: 'continue', keepObject: false });
        expect(c.sent).toEqual([]);
    });

    it('Ctrl+C / Ctrl+X / Ctrl+V keep the object selection and let the clipboard event run; the handler posts the selection (#506, #789)', () => {
        for (const code of ['KeyC', 'KeyX', 'KeyV']) {
            const c = fakeClient();
            const plan = planImageKey({ ...key(code.slice(3).toLowerCase(), { ctrlKey: true }), code }, LTR);
            expect(runImageKey(plan, body(), c, undefined)).toEqual({ outcome: 'continue', keepObject: true });
            expect(c.sent).toEqual([]);
        }
    });

    it('a box picture selected from outside its box cannot be addressed: Delete is swallowed, never continued', () => {
        const c = fakeClient();
        expect(runImageKey(planImageKey(key('Delete'), LTR), boxed, c, undefined).outcome).toBe('consumed');
        expect(c.sent).toEqual([]);
    });

    it('a box picture\'s arrows fall through when its box is not the active story', () => {
        const c = fakeClient();
        expect(runImageKey(planImageKey(key('ArrowLeft'), LTR), boxed, c, undefined).outcome).toBe(
            'continue',
        );
        expect(c.sent).toEqual([]);
    });

    const boxSel = (offsets: [number, number], rid = '1@0'): Event =>
        ({
            type: 'SELECTION_CHANGED',
            editing_story: { area: 'TextBox', rid },
            range: {
                start: { path: boxed.path, offset: offsets[0] },
                end: { path: boxed.path, offset: offsets[1] },
            },
        }) as unknown as Event;

    it('Delete on a box picture selects the sentinel in its story, then deletes the selection', async () => {
        const c = fakeClient([boxSel([5, 8])]);
        const active = { area: 'TextBox', rid: '1@0' };
        expect(runImageKey(planImageKey(key('Delete'), LTR), boxed, c, active).outcome).toBe('consumed');
        await vi.waitFor(() => expect(c.sent.map((x) => x.type)).toEqual(['SET_SELECTION', 'DELETE_AT_CARET']));
    });

    it('nothing is deleted when the engine selected the offsets in ANOTHER story (#506: a click that did not enter the box)', async () => {
        const c = fakeClient([boxSel([5, 8], '2@0')]);
        const res = runImageKey(planImageKey(key('Delete'), LTR), boxed, c, { area: 'TextBox', rid: '1@0' });
        await res.settled;
        expect(c.sent.map((x) => x.type)).toEqual(['SET_SELECTION']);
    });

    it('never deletes at a stale caret: if the engine did not select exactly the picture, nothing is deleted', async () => {
        const c = fakeClient([boxSel([0, 0])]);
        runImageKey(planImageKey(key('Backspace'), LTR), boxed, c, { area: 'TextBox', rid: '1@0' });
        await new Promise((r) => setTimeout(r, 10));
        expect(c.sent.map((x) => x.type)).toEqual(['SET_SELECTION']);
    });

    it('a rejected dispatch is reported, not thrown', async () => {
        const err = vi.fn();
        const c: ImageKeyClient = { dispatch: () => Promise.reject(new Error('boom')) };
        runImageKey(planImageKey(key('Delete'), LTR), body(), c, undefined, err);
        await vi.waitFor(() => expect(err).toHaveBeenCalledWith('delete image', expect.any(Error)));
    });
});

/* Issue #573 - a picture of the header / footer being edited is an object
 * of THAT story (clean-room memo §2: only the active story's drawing layer
 * is hit-testable). Its path is rooted in the part, its `story` chain is
 * empty, `storyArea` / `storyRid` name the part. */
const HEADER = { area: 'Header', rid: 'rId7' };

describe('header / footer pictures (#573)', () => {
    it('belong to their part; body and box pictures keep their stories', () => {
        expect(storyOfImage(inHeader)).toEqual(HEADER);
        expect(storyOfImage(body({ storyArea: 'Footer', storyRid: 'rId8' }))).toEqual({
            area: 'Footer',
            rid: 'rId8',
        });
        expect(storyOfImage(body())).toBeUndefined();
        expect(storyOfImage(boxed)).toEqual({ area: 'TextBox', rid: '1@0' });
        expect(storyOfImage({ ...boxed, storyArea: 'TextBox' })).toEqual({ area: 'TextBox', rid: '1@0' });
    });

    it('are addressable only while their own part is edited', () => {
        expect(storyMatches(inHeader, HEADER)).toBe(true);
        expect(storyMatches(inHeader, undefined), 'the body').toBe(false);
        expect(storyMatches(inHeader, { area: 'Header', rid: 'rId9' }), 'another part').toBe(false);
        expect(storyMatches(inHeader, { area: 'Footer', rid: 'rId7' })).toBe(false);
        expect(storyMatches(body(), HEADER), 'a body picture from the header').toBe(false);
    });

    it('a click hits only the active story\'s drawings when a part is edited, and a part\'s never from elsewhere', () => {
        /* Editing the header: its pictures only. */
        expect(pictureHittable(inHeader, HEADER)).toBe(true);
        expect(pictureHittable(body(), HEADER)).toBe(false);
        expect(pictureHittable(boxed, HEADER)).toBe(false);
        expect(pictureHittable(inHeader, { area: 'Header', rid: 'rId9' })).toBe(false);
        /* Editing the body or a box: never a header picture (a stale rect
           list after the exit), body and box pictures as before (#506). */
        expect(pictureHittable(inHeader, undefined)).toBe(false);
        expect(pictureHittable(inHeader, { area: 'TextBox', rid: '1@0' })).toBe(false);
        expect(pictureHittable(body(), undefined)).toBe(true);
        expect(pictureHittable(boxed, undefined)).toBe(true);
        expect(pictureHittable(body(), { area: 'TextBox', rid: '1@0' })).toBe(true);
    });

    it('a note\'s pictures are its own, and from a note one click gets to a body picture (#853)', () => {
        const NOTE = { area: 'Footnote', rid: '3' };
        const inNote = body({ storyArea: 'Footnote', storyRid: '3' });
        expect(storyOfImage(inNote)).toEqual(NOTE);
        expect(storyMatches(inNote, NOTE)).toBe(true);
        expect(storyMatches(inNote, { area: 'Endnote', rid: '3' })).toBe(false);
        expect(storyMatches(inNote, undefined)).toBe(false);
        expect(pictureHittable(inNote, NOTE)).toBe(true);
        expect(pictureHittable(body(), NOTE)).toBe(true);
        expect(pictureHittable(inHeader, NOTE)).toBe(false);
    });

    it('selectsPicture accepts the sentinel only in the part', () => {
        const sel = (story?: { area: string; rid: string }): Event =>
            ({
                type: 'SELECTION_CHANGED',
                ...(story ? { editing_story: story } : {}),
                range: {
                    start: { path: inHeader.path, offset: 7 },
                    end: { path: inHeader.path, offset: 10 },
                },
            }) as unknown as Event;
        expect(selectsPicture(sel(HEADER), inHeader)).toBe(true);
        expect(selectsPicture(sel(), inHeader), 'the body').toBe(false);
        expect(selectsPicture(sel({ area: 'Header', rid: 'rId9' }), inHeader)).toBe(false);
    });

    it('Delete selects the sentinel IN the part, then deletes the selection - never a body DELETE_RANGE', async () => {
        const reply = {
            type: 'SELECTION_CHANGED',
            editing_story: HEADER,
            range: {
                start: { path: inHeader.path, offset: 7 },
                end: { path: inHeader.path, offset: 10 },
            },
        } as unknown as Event;
        const c = fakeClient([reply]);
        const res = runImageKey(planImageKey(key('Delete'), LTR), inHeader, c, HEADER);
        expect(res.outcome).toBe('consumed');
        await res.settled;
        expect(c.sent.map((x) => x.type)).toEqual(['SET_SELECTION', 'DELETE_AT_CARET']);
        expect(c.sent[0]).toEqual(pictureSelection(inHeader));
    });

    it('from outside its part (the body) Delete is swallowed and nothing is posted', () => {
        const c = fakeClient();
        expect(runImageKey(planImageKey(key('Delete'), LTR), inHeader, c, undefined).outcome).toBe('consumed');
        expect(c.sent).toEqual([]);
    });

    it('typing with a header picture selected places the caret after the sentinel in the part', () => {
        const c = fakeClient();
        runImageKey(planImageKey(key('x'), LTR), inHeader, c, HEADER);
        expect(c.sent).toEqual([caretAtEdge(inHeader, 'after')]);
        expect(c.sent[0]).toMatchObject({ caret: { offset: 10 } });
    });

    it('the first Escape only drops the object selection: the caret goes before the picture IN the part', () => {
        const c = fakeClient();
        const res = runImageKey(planImageKey(key('Escape'), LTR), inHeader, c, HEADER);
        expect(res.outcome, 'consumed: the header is not left').toBe('consumed');
        expect(res.keepObject).toBe(false);
        expect(c.sent).toEqual([caretAtEdge(inHeader, 'before')]);
    });
});
