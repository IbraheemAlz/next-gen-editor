import { beforeEach, describe, expect, it, vi } from 'vitest';
import type { EngineClient } from '../engine/engine-client';
import type { Command } from '../engine/types';
import { attachPointer } from './pointer';

/* Issue #1239 — what the presses of the mouse become where text is selected: the
 * events of a page's canvas go in, the commands come out. What the engine makes
 * of them is in `drop_selection_tests.rs`, the real mouse in
 * `drag-text.spec.ts`. */

const SELECTED = { x: 100, y: 100, w: 80, h: 20 };
/** The content control the selection is in. */
let control: object | undefined;
vi.mock(import('../state/engine-store'), async (original) => ({
    ...(await original()),
    selectionViewForPointer: () =>
        ({ rects: [SELECTED], kind: { kind: 'LINEAR' }, control }) as never,
}));

interface Spot {
    x: number;
    y: number;
}
const ON_IT: Spot = { x: 140, y: 110 };
const BESIDE: Spot = { x: 400, y: 300 };

/** As much of a canvas as a press asks for. */
class Page extends EventTarget {
    classList = { toggle: () => false, add: () => undefined, remove: () => undefined };
    closest = (): null => null;
    matches = (): boolean => true;
    getBoundingClientRect = () => ({ left: 0, top: 0, right: 800, bottom: 1000 });
    setPointerCapture = (): void => undefined;
    hasPointerCapture = (): boolean => false;
    releasePointerCapture = (): void => undefined;
}

/** What only asks. */
const QUESTIONS = ['GET_TABLE_FRAMES', 'HIT_TEST_IN_PAGE'];

let page: Page;
/** What was posted, without the ticks: whatever a click hits, one is sent. */
let sent: Command[];
/** ... and with them. */
let posted: Command[];
const TICK = { type: 'SET_CONTROL_VALUE', value: { type: 'CHECK' } };

const systemIs = (platform: string): void => {
    vi.stubGlobal('navigator', { platform });
    const size = { innerWidth: 1280, innerHeight: 900, devicePixelRatio: 1 };
    vi.stubGlobal('window', Object.assign(new EventTarget(), size));
    vi.stubGlobal('document', new EventTarget());
    vi.stubGlobal('HTMLElement', Page);
    page = new Page();
    sent = [];
    posted = [];
    control = undefined;
    const client = {
        dispatch: (cmd: Command) => {
            if (!QUESTIONS.includes(cmd.type)) posted.push(cmd);
            if (![...QUESTIONS, TICK.type].includes(cmd.type)) sent.push(cmd);
            return Promise.resolve({ type: 'PONG' });
        },
        subscribe: () => () => undefined,
    };
    attachPointer(page as never, client as unknown as EngineClient);
};

const mouse = (type: string, at: Spot, more: object): void => {
    const keys = { ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
    const pointer = { pointerId: 1, pointerType: 'mouse', clientX: at.x, clientY: at.y, detail: 1 };
    const button = { button: 0, buttons: type.endsWith('up') ? 0 : 1 };
    page.dispatchEvent(Object.assign(new Event(type), keys, pointer, button, more));
};
const press = (at: Spot, more: object = {}): void => {
    for (const type of ['pointerdown', 'mousedown']) mouse(type, at, more);
};
const release = (at: Spot, more: object = {}): void => {
    for (const type of ['pointerup', 'mouseup', 'click']) mouse(type, at, { buttons: 0, ...more });
};
/** That of a press for the menu: no click comes behind it. */
const releaseMenu = (at: Spot, more: object): void => mouse('pointerup', at, more);
const types = (): string[] => sent.map((cmd) => cmd.type);

describe('a press on the selected text (issue #1239)', () => {
    beforeEach(() => systemIs('Linux x86_64'));

    it('puts the caret there once the button is up, elsewhere at once', () => {
        press(ON_IT);
        expect(types()).toEqual([]);
        release(ON_IT);
        expect(sent).toEqual([{ type: 'PLACE_CARET_AT_POINT', page: 0, at: ON_IT }]);
        press(BESIDE);
        release(BESIDE);
        expect(sent[1]).toEqual({ type: 'PLACE_CARET_AT_POINT', page: 0, at: BESIDE });
        expect(sent).toHaveLength(2);
    });

    /* Which one it hit the engine knows: whoever types on does not wait for it to say. */
    it('ticks a box right behind the press that hit it (#1490)', () => {
        for (const at of [ON_IT, BESIDE]) {
            press(at);
            release(at);
        }
        expect(posted).toEqual([sent[0], TICK, sent[1], TICK]);
    });

    it('ticks none where it comes up elsewhere, for the menu, or once it hit none', async () => {
        press(BESIDE);
        mouse('pointermove', ON_IT, { button: -1 });
        release(ON_IT);
        press(BESIDE, { button: 2, buttons: 2 });
        releaseMenu(BESIDE, { button: 2 });
        press(BESIDE);
        await new Promise((answered) => setTimeout(answered));
        release(BESIDE);
        expect(posted).toEqual(sent);
    });

    it('takes the text along when it moves', () => {
        press(ON_IT);
        mouse('pointermove', BESIDE, { button: -1 });
        expect(types()).toEqual([]);
        release(BESIDE, { ctrlKey: true });
        expect(sent).toEqual([{ type: 'DROP_SELECTION', page: 0, at: BESIDE, copy: true }]);
    });

    it('leaves it selected when it asks for the menu', () => {
        press(ON_IT, { button: 2, buttons: 2 });
        releaseMenu(ON_IT, { button: 2 });
        expect(types()).toEqual([]);
        press(BESIDE, { button: 2, buttons: 2 });
        releaseMenu(BESIDE, { button: 2 });
        expect(types()).toEqual(['PLACE_CARET_AT_POINT']);
    });

    /* The engine moves neither: the page would show a drag that ends in
       nothing, where text used to be marked from there. */
    it('marks text from the first words and from the box of a content control', () => {
        const prompt = { placeholder: true, kind: { type: 'PLAIN_TEXT' } };
        const box = { placeholder: false, kind: { type: 'CHECK_BOX', checked: false } };
        for (control of [prompt, box]) {
            sent = [];
            press(ON_IT);
            expect(types()).toEqual(['PLACE_CARET_AT_POINT']);
            mouse('pointermove', BESIDE, { button: -1 });
            expect(types()).toEqual(['PLACE_CARET_AT_POINT', 'EXTEND_SELECTION_TO_POINT']);
            release(BESIDE);
            expect(sent).toHaveLength(2);
        }
        /* What was typed into it goes along like any text. */
        control = { placeholder: false, kind: { type: 'PLAIN_TEXT' } };
        press(ON_IT);
        expect(sent).toHaveLength(2);
        release(ON_IT);
    });

    it('is no click on a link any more once it has moved, wherever it ends', () => {
        const copy = { ctrlKey: true };
        press(ON_IT, copy);
        release(ON_IT, copy);
        expect(types()).toEqual(['PLACE_CARET_AT_POINT', 'RESOLVE_LINK_AT_POINT']);
        sent = [];
        press(ON_IT, copy);
        mouse('pointermove', BESIDE, { button: -1, ...copy });
        mouse('pointermove', ON_IT, { button: -1, ...copy });
        release(ON_IT, copy);
        expect(types()).toEqual([]);
    });
});

/* Control and the only button of a Mac's mouse are its right button: the menu
 * opens at the press, and Cut and Copy in it are about the selected text. */
describe('Control and a click on a Mac', () => {
    beforeEach(() => systemIs('MacIntel'));

    it('is a press for the menu, before and after the button comes up', () => {
        press(ON_IT, { ctrlKey: true });
        releaseMenu(ON_IT, { ctrlKey: true });
        expect(types()).toEqual([]);
        press(BESIDE, { ctrlKey: true });
        expect(types()).toEqual(['PLACE_CARET_AT_POINT']);
        releaseMenu(BESIDE, { ctrlKey: true });
        expect(sent).toHaveLength(1);
    });

    it('is an ordinary one on every other system', () => {
        systemIs('Win32');
        press(ON_IT, { ctrlKey: true });
        releaseMenu(ON_IT, { ctrlKey: true });
        expect(types()).toEqual(['PLACE_CARET_AT_POINT']);
    });
});
