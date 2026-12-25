/* Issues #554 / #506 / #789 / #1024 / #1388 - the keyboard with a picture
 * selected. */
import { describe, expect, it } from 'vitest';
import {
    adjacentPicture,
    pictureHittable,
    planImageKey,
    runImageKey,
    storyMatches,
    storyOfImage,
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

const IN_THE_LINE = { floating: false };
const FLOATING = { floating: true };
const ARROWS = ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown'];

describe('planImageKey (#554)', () => {
    it('the arrows move a floating picture, with Ctrl by one pixel (#853)', () => {
        const moved = (k: string, mods: Partial<KeyInfo> = {}) =>
            planImageKey(key(k, mods), FLOATING);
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
        /* Shift extends the text selection, Alt is not the picture's. */
        expect(moved('ArrowRight', { shiftKey: true })).toEqual({ kind: 'pass' });
        expect(moved('ArrowRight', { altKey: true })).toEqual({ kind: 'pass' });
        /* Every other key is what it is for a picture in the line. */
        expect(moved('Delete')).toEqual({ kind: 'pass' });
        expect(moved('Tab')).toEqual({ kind: 'step', forward: true });
    });

    /* Issues #1024 / #1388 - the engine knows the picture: a letter goes in
     * behind it, Delete removes it, an arrow leaves it from its place in the
     * text, with Shift it takes more than it - without a word from here. */
    it('every key of the text is an ordinary key', () => {
        const chord = { ctrlKey: true };
        const shift = { shiftKey: true };
        const pass = [
            ...['a', 'A', 'ي', '7', ' ', '\u{1F600}', 'Enter'].map((k) => key(k)),
            /* What an input method reports. */
            ...['Process', 'Dead', 'Unidentified'].map((k) => key(k)),
            key('Enter', shift),
            key('Delete'),
            key('Backspace', chord),
            ...['c', 'x', 'v', 'z', 'b'].flatMap((k) => [key(k, chord), key(k, { metaKey: true })]),
            /* AltGr reaches the page as Ctrl+Alt and types (issue #678). */
            key('@', { ctrlKey: true, altKey: true }),
            ...['F9', 'Insert', 'ContextMenu', 'Escape'].map((k) => key(k)),
            ...['Shift', 'Control', 'Alt', 'Meta', 'AltGraph'].map((k) => key(k)),
            ...[...ARROWS, 'Home', 'End'].flatMap((k) => [
                key(k),
                key(k, shift),
                key(k, chord),
                key(k, { ...shift, ...chord }),
            ]),
            ...['PageUp', 'PageDown'].map((k) => key(k, shift)),
            /* The browser's own chords with the keys that move. */
            key('ArrowLeft', { altKey: true }),
            key('Tab', chord),
            key('PageDown', chord),
        ];
        for (const k of pass) {
            expect(planImageKey(k, IN_THE_LINE), JSON.stringify(k)).toEqual({ kind: 'pass' });
        }
    });

    it('Tab / Shift+Tab go to another picture, PageUp / PageDown scroll (#789, Word for the web)', () => {
        for (const img of [IN_THE_LINE, FLOATING]) {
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

    const beside = (all: KeyedImage[], from: KeyedImage, forward: boolean) =>
        adjacentPicture(all, from, storyOfImage(from), forward);

    it('walks every picture of the story in document order, both ways', () => {
        for (const [i, from] of order.entries()) {
            expect(beside(listed, from, true), `next of ${i}`).toBe(order[i + 1]);
            expect(beside(listed, from, false), `previous of ${i}`).toBe(order[i - 1]);
        }
    });

    it('stays inside the story: a box or a header has its own walk', () => {
        const second = { ...boxed, at: 20 };
        const all = [...listed, second, inHeader];
        expect(beside(all, boxed, true)).toBe(second);
        expect(beside(all, second, true)).toBeUndefined();
        expect(beside(all, inHeader, true)).toBeUndefined();
        expect(beside(all, inHeader, false)).toBeUndefined();
        expect(beside(all, order[6]!, true), 'the body ends there').toBeUndefined();
    });

    it('the only picture has no neighbour', () => {
        expect(beside([order[0]!], order[0]!, true)).toBeUndefined();
        expect(beside([order[0]!], order[0]!, false)).toBeUndefined();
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

describe('runImageKey (#554)', () => {
    it('Tab, PageUp / PageDown and a nudge act on the page, every other key goes on (#789, #853)', () => {
        const calls: string[] = [];
        const view = {
            step: (forward: boolean) => calls.push(`step ${forward}`),
            scrollPage: (forward: boolean) => calls.push(`scroll ${forward}`),
            nudge: (dx: number, dy: number, fine: boolean) => calls.push(`nudge ${dx} ${dy} ${fine}`),
        };
        const press = (k: KeyInfo, img = FLOATING) => runImageKey(planImageKey(k, img), view);
        for (const k of [
            key('Tab'),
            key('Tab', { shiftKey: true }),
            key('PageUp'),
            key('PageDown'),
            key('ArrowUp'),
            key('ArrowRight', { ctrlKey: true }),
        ]) {
            expect(press(k), k.key).toBe('consumed');
        }
        expect(calls).toEqual([
            'step true',
            'step false',
            'scroll false',
            'scroll true',
            'nudge 0 -1 false',
            'nudge 1 0 true',
        ]);
        for (const k of [key('x'), key('Delete'), key('Escape'), key('ArrowUp')]) {
            expect(press(k, IN_THE_LINE), k.key).toBe('continue');
        }
        expect(calls).toHaveLength(6);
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
});
