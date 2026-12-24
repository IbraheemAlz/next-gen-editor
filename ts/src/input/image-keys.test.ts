/* Issues #554 / #506 / #789 / #1024 - the keyboard with a picture selected. */
import { describe, expect, it, vi } from 'vitest';
import type { Command, Event } from '../engine/types';
import {
    adjacentPicture,
    caretAtEdge,
    pictureHittable,
    pictureSelection,
    planImageKey,
    runImageKey,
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

describe('planImageKey (#554)', () => {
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
        expect(moved('ArrowRight', { altKey: true })).toEqual({ kind: 'pass' });
        /* Every other key is what it is for a picture in the line. */
        expect(moved('Delete')).toEqual({ kind: 'pass' });
        expect(moved('Tab')).toEqual({ kind: 'step', forward: true });
    });

    it('Escape leaves the selection with the caret before the picture and stops there', () => {
        expect(planImageKey(key('Escape'), LTR)).toEqual({
            kind: 'caret',
            edge: 'before',
            consume: true,
        });
    });

    /* Issue #1024 - the engine knows the picture: a letter goes in behind it,
     * Delete removes it, a chord is about it, all without a word from here. */
    it('every key that does not move is an ordinary key', () => {
        const chord = { ctrlKey: true };
        const pass = [
            ...['a', 'A', 'ي', '7', ' ', '\u{1F600}', 'Enter'].map((k) => key(k)),
            /* What an input method reports. */
            ...['Process', 'Dead', 'Unidentified'].map((k) => key(k)),
            key('Enter', { shiftKey: true }),
            key('Delete'),
            key('Backspace', chord),
            ...['c', 'x', 'v', 'z', 'b'].flatMap((k) => [key(k, chord), key(k, { metaKey: true })]),
            /* AltGr reaches the page as Ctrl+Alt and types (issue #678). */
            key('@', { ctrlKey: true, altKey: true }),
            ...['F9', 'Insert', 'ContextMenu'].map((k) => key(k)),
            ...['Shift', 'Control', 'Alt', 'Meta', 'AltGraph'].map((k) => key(k)),
            /* The browser's own chords with the keys that move. */
            key('ArrowLeft', { altKey: true }),
            key('Tab', chord),
            key('PageDown', chord),
        ];
        for (const k of pass) {
            for (const img of [LTR, RTL]) {
                expect(planImageKey(k, img), k.key).toEqual({ kind: 'pass' });
            }
        }
    });

    it('Home / End put the caret BEFORE the picture and go on', () => {
        const before = { kind: 'caret', edge: 'before', consume: false };
        for (const k of ['Home', 'End']) {
            expect(planImageKey(key(k), LTR), k).toEqual(before);
            expect(planImageKey(key(k, { ctrlKey: true }), LTR), k).toEqual(before);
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

describe('pictureSelection (#789)', () => {
    it('selects exactly the sentinel as text, caret after it', () => {
        const start = { path: body().path, offset: 5 };
        const end = { path: body().path, offset: 8 };
        expect(pictureSelection(body())).toEqual({ type: 'SET_SELECTION', range: { start, end }, caret: end });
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

function fakeClient(): ImageKeyClient & { sent: Command[] } {
    const sent: Command[] = [];
    return {
        sent,
        dispatch: vi.fn(async (cmd: Command) => {
            sent.push(cmd);
            return { type: 'PONG' } as Event;
        }),
    };
}

describe('runImageKey (#554)', () => {
    it('Left posts only the caret placement; Up posts the placement THEN the motion', () => {
        const left = fakeClient();
        expect(runImageKey(planImageKey(key('ArrowLeft'), LTR), body(), left, undefined)).toBe('consumed');
        expect(left.sent).toEqual([caretAtEdge(body(), 'before')]);

        const up = fakeClient();
        expect(runImageKey(planImageKey(key('ArrowUp'), LTR), body(), up, undefined)).toBe('consumed');
        expect(up.sent).toEqual([
            caretAtEdge(body(), 'before'),
            { type: 'MOVE_CARET', direction: 'Up', extend: false },
        ]);
    });

    it('Home places the caret before the picture and lets the key go on', () => {
        const c = fakeClient();
        expect(runImageKey(planImageKey(key('Home'), LTR), body(), c, undefined)).toBe('continue');
        expect(c.sent).toEqual([caretAtEdge(body(), 'before')]);
        expect(c.sent[0]).toMatchObject({ caret: { offset: 5 } });
    });

    it('Tab, PageUp / PageDown and a nudge act on the page: no caret, key consumed (#789, #853)', () => {
        const c = fakeClient();
        const calls: string[] = [];
        const view = {
            step: (forward: boolean) => calls.push(`step ${forward}`),
            scrollPage: (forward: boolean) => calls.push(`scroll ${forward}`),
            nudge: (dx: number, dy: number, fine: boolean) => calls.push(`nudge ${dx} ${dy} ${fine}`),
        };
        const img = body({ floating: true });
        for (const k of [
            key('Tab'),
            key('Tab', { shiftKey: true }),
            key('PageUp'),
            key('PageDown'),
            key('ArrowUp'),
            key('ArrowRight', { ctrlKey: true }),
        ]) {
            expect(runImageKey(planImageKey(k, img), img, c, undefined, undefined, view)).toBe('consumed');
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

    it('a key that types, deletes or formats goes on, with nothing said about the picture (#1024)', () => {
        const c = fakeClient();
        for (const k of [key('x'), key('Enter'), key('Delete'), key('b', { ctrlKey: true })]) {
            expect(runImageKey(planImageKey(k, LTR), body(), c, undefined), k.key).toBe('continue');
        }
        expect(c.sent).toEqual([]);
    });

    it('nothing is posted into a story that is not the picture\'s', () => {
        const c = fakeClient();
        const left = planImageKey(key('ArrowLeft'), LTR);
        expect(runImageKey(left, boxed, c, undefined)).toBe('continue');
        expect(c.sent).toEqual([]);
        runImageKey(left, boxed, c, { area: 'TextBox', rid: '1@0' });
        expect(c.sent).toEqual([caretAtEdge(boxed, 'before')]);
    });

    it('a rejected dispatch is reported, not thrown', async () => {
        const err = vi.fn();
        const c: ImageKeyClient = { dispatch: () => Promise.reject(new Error('boom')) };
        runImageKey(planImageKey(key('Escape'), LTR), body(), c, undefined, err);
        await vi.waitFor(() => expect(err).toHaveBeenCalledWith('place caret at image', expect.any(Error)));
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

    /* Issue #162 - the text boxes of a header are part of it. */
    it('a text box of the edited header, and what stands in it, are the header\'s', () => {
        const BOX = { area: 'TextBox', rid: 'rId7:0@0', band: 'Header' };
        const inBox = body({
            story: boxed.story,
            storyRid: 'rId7:0@0',
            storyArea: 'TextBox',
            band: 'Header',
        });
        expect(storyOfImage(inBox)).toEqual(BOX);
        expect(storyMatches(inBox, BOX)).toBe(true);
        expect(storyMatches(inBox, HEADER), 'the click enters the box first').toBe(false);
        expect(pictureHittable(inBox, HEADER)).toBe(true);
        expect(pictureHittable(inHeader, BOX), 'from the text of the box').toBe(true);
        expect(pictureHittable(inBox, { ...BOX, rid: 'rId7:3@12/0@5' })).toBe(true);
        for (const other of [
            undefined,
            { area: 'TextBox', rid: '0@0' },
            { area: 'Header', rid: 'rId9' },
            { area: 'TextBox', rid: 'rId9:0@0', band: 'Header' },
            { area: 'TextBox', rid: 'rId7:0@0', band: 'Footer' },
        ]) {
            expect(pictureHittable(inBox, other), JSON.stringify(other)).toBe(false);
        }
        expect(pictureHittable(boxed, BOX), 'a box of the body').toBe(false);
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

    it('the first Escape only drops the object selection: the caret goes before the picture IN the part', () => {
        const c = fakeClient();
        const outcome = runImageKey(planImageKey(key('Escape'), LTR), inHeader, c, HEADER);
        expect(outcome, 'the header is not left').toBe('consumed');
        expect(c.sent).toEqual([caretAtEdge(inHeader, 'before')]);
    });
});
