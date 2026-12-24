/* Issue #1239 — the selected text goes along with the mouse, as in Word: a
 * press on it, moved, takes it to where the button comes up; with Ctrl (Option
 * on a Mac) it stays where it was too.
 *
 * What a press is says `text-drag.ts`. The move is ONE command, sent when the
 * button comes up (`DROP_SELECTION`: one undo step, or a refusal that changed
 * nothing); until then the engine is only asked where a caret would stand. Held
 * at the edge of the view, the text scrolls it (`edge-scroll.ts`). */
import { createSignal } from 'solid-js';
import { onApple } from '@nge/core';
import type { EngineClient } from '../engine/engine-client';
import type { Point, Rect } from '../engine/types';
import { deviceRatio } from '../state/engine-store';
import { createEdgeScroll, viewOf } from './edge-scroll';
import { copies, createTextDrag, type TextDrag } from './text-drag';

const [dropCaret, setDropCaret] = createSignal<Rect | undefined>(undefined, {
    equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
});
/** Where dragged text would go in, in document CSS px. */
export { dropCaret };

const MOVES = 'editor-canvas--moves-text';
const COPIES = 'editor-canvas--copies-text';
const NOWHERE = 'editor-canvas--no-drop';

/** A place of a page, in its device px. */
interface PagePlace {
    page: number;
    at: Point;
}

export interface TextDragPointer {
    /** `e`, a press on the selected text, holds it. */
    press(e: PointerEvent): void;
    /** Whether the press of this pointer holds the text. */
    holds(e: PointerEvent): boolean;
    move(e: PointerEvent): void;
    /** It comes up: the press, if it was a click after all. */
    up(e: PointerEvent): PointerEvent | undefined;
    /** The press was one of several in quick succession: it is given back. */
    giveBack(): PointerEvent | undefined;
    /** Nothing comes of it. */
    cancel(): void;
}

export function createTextDragPointer(
    canvas: HTMLCanvasElement,
    client: EngineClient,
    /** The page under a captured pointer. */
    dragPlace: (e: MouseEvent) => PagePlace,
    /** Whether a place is on what is selected. */
    selectedAt: (place: PagePlace) => boolean,
    slop: number,
): TextDragPointer {
    let hold: { press: PointerEvent; drag: TextDrag } | undefined;
    let last: PointerEvent | undefined;
    /* As the last event told of them, the pointer's or the key's own. */
    let keys: { ctrlKey: boolean; altKey: boolean } = { ctrlKey: false, altKey: false };
    let asking = false;
    /* The place the line was last asked for. */
    let asked: string | undefined;

    /** Where the text would go: nowhere beside the pages' own area, nor on the
     *  selection itself. */
    const target = (e: PointerEvent): PagePlace | undefined => {
        const area = (canvas.closest('.editor-viewport') ?? canvas).getBoundingClientRect();
        const inside =
            e.clientX >= area.left &&
            e.clientX < area.right &&
            e.clientY >= area.top &&
            e.clientY < area.bottom;
        const place = dragPlace(e);
        return inside && !selectedAt(place) ? place : undefined;
    };

    /** What letting go would do here; answers when the line stands there. */
    const show = (): Promise<void> | undefined => {
        const to = last && target(last);
        const copy = copies(keys, onApple());
        canvas.classList.toggle(MOVES, to !== undefined && !copy);
        canvas.classList.toggle(COPIES, to !== undefined && copy);
        canvas.classList.toggle(NOWHERE, to === undefined);
        if (to) return ask();
        asked = undefined;
        setDropCaret(undefined);
        return undefined;
    };
    /* One question at a time. Behind its answer another place may lie under the
       pointer: it moved, or the page did. */
    const ask = async (): Promise<void> => {
        const to = last && target(last);
        const place = JSON.stringify(to);
        if (asking || !to || place === asked) return;
        asking = true;
        asked = place;
        const evt = await client
            .dispatch({ type: 'HIT_TEST_IN_PAGE', ...to })
            .catch(() => undefined);
        asking = false;
        if (hold?.drag.state() !== 'dragged' || !last || !target(last)) return;
        const caret = evt?.type === 'HIT_RESULT' ? evt.caret : undefined;
        const dpr = deviceRatio();
        setDropCaret(
            caret && {
                x: caret.x / dpr,
                y: caret.y / dpr,
                w: caret.w / dpr,
                h: caret.h / dpr,
            },
        );
        void ask();
    };
    const edge = createEdgeScroll(viewOf(canvas), show);

    const drop = (): PointerEvent | undefined => {
        const press = hold?.press;
        hold = undefined;
        last = undefined;
        asked = undefined;
        edge.stop();
        setDropCaret(undefined);
        canvas.classList.remove(MOVES, COPIES, NOWHERE);
        document.removeEventListener('keydown', onKey, true);
        document.removeEventListener('keyup', onKey, true);
        window.removeEventListener('blur', cancel);
        return press;
    };
    const cancel = (): void => {
        hold?.drag.cancel();
        drop();
    };
    /* While the text is on its way a key means nothing to it: Escape puts it
       back, Ctrl says that it stays too. */
    const onKey = (e: KeyboardEvent): void => {
        if (hold?.drag.state() !== 'dragged') return;
        e.preventDefault();
        e.stopImmediatePropagation();
        if (e.type === 'keydown' && e.key === 'Escape') return cancel();
        keys = e;
        void show();
    };

    return {
        press: (e) => {
            drop();
            hold = { press: e, drag: createTextDrag({ x: e.clientX, y: e.clientY }, slop) };
            document.addEventListener('keydown', onKey, true);
            document.addEventListener('keyup', onKey, true);
            window.addEventListener('blur', cancel);
        },
        holds: (e) => hold?.press.pointerId === e.pointerId,
        move: (e) => {
            const state = hold?.drag.move({ x: e.clientX, y: e.clientY }, e.buttons);
            const gone =
                e.clientX < 0 ||
                e.clientY < 0 ||
                e.clientX >= window.innerWidth ||
                e.clientY >= window.innerHeight;
            if (state === 'over' || (state === 'dragged' && gone)) return cancel();
            if (!hold || state !== 'dragged') return;
            last = e;
            keys = e;
            void show();
            edge.follow(e, hold.press.clientY);
        },
        up: (e) => {
            const dragged = hold?.drag.state() === 'dragged';
            const press = drop();
            if (!dragged) return press;
            const to = target(e);
            if (to) {
                client
                    .dispatch({ type: 'DROP_SELECTION', ...to, copy: copies(e, onApple()) })
                    .catch((err: unknown) => console.error('dropSelection failed', err));
            }
            return undefined;
        },
        giveBack: drop,
        cancel,
    };
}
