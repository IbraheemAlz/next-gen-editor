/* Issue #1175 — the lines of a table under the pointer.
 *
 * A press on a line decides nothing: moved across the line it drags it, moved
 * along the line it marks text from where it came down, and let go it is the
 * press it would have been without the line. So the canvas keeps its press
 * (`pointer.ts`) until this module says whose it is. What a drag changes is
 * one command when the button comes up: one undo step. */
import { createSignal } from 'solid-js';
import type { TableFrame } from '@nge/core';
import type { EngineClient } from '../engine/engine-client';
import type { Point } from '../engine/types';
import { deviceRatio, paintScale } from '../state/engine-store';
import { tableFramesOf } from '../state/table-frames';
import { dragTwips, lineRange, tableLineAt, type LineHit } from '../state/table-lines';

/** Where a dragged line stands, in CSS px of its page. */
export interface TableGuide {
    page: number;
    upright: boolean;
    at: number;
    from: number;
    to: number;
}

const [guide, setGuide] = createSignal<TableGuide>();
/** The line that is being dragged on `page`. */
export const tableGuide = (page: number): TableGuide | undefined => {
    const g = guide();
    return g?.page === page ? g : undefined;
};

const UPRIGHT = 'editor-canvas--column-line';
const LEVEL = 'editor-canvas--row-line';

interface Hold {
    press: PointerEvent;
    from: Point;
    hit: LineHit;
    /** Where the line is by now; `undefined` while the press may still be one
     *  for the text. */
    at?: number;
}

export interface TablePointer {
    /** The pointer moves over the page with no button down. */
    hover(e: PointerEvent): void;
    leave(): void;
    /** A new press, wherever it is: the last one is over. */
    begin(): void;
    /** Whether the press is on a line, and kept until it is known what for. */
    press(e: PointerEvent): boolean;
    /** The pointer that pressed moves: the press, once it is one for the text. */
    move(e: PointerEvent): PointerEvent | undefined;
    /** It comes up: the press, if it moved no line. */
    up(e: PointerEvent): PointerEvent | undefined;
    /** Whether the press of this pointer is kept here. */
    holds(e: PointerEvent): boolean;
    /** The last press moved a line: the click behind it is no click. */
    dragged(): boolean;
    /** Nothing of it happened (Escape, a pointer that is taken away). */
    cancel(): void;
}

export function createTablePointer(
    canvas: HTMLCanvasElement,
    client: EngineClient,
    page: number,
    toLocal: (e: MouseEvent) => Point,
    slop: number,
): TablePointer {
    const frames = tableFramesOf(client);
    let hold: Hold | undefined;
    let moved = false;
    /* Where the pointer rests, for an answer that comes later. */
    let resting: Point | undefined;

    const show = (hit: LineHit | undefined): void => {
        const kind = hit?.line.kind;
        canvas.classList.toggle(UPRIGHT, kind === 'BEHIND_COLUMN');
        canvas.classList.toggle(LEVEL, kind === 'UNDER_ROW');
    };
    const under = (at: Point, tables: readonly TableFrame[]): LineHit | undefined =>
        tableLineAt(tables, at, deviceRatio());
    const look = (tables: readonly TableFrame[]): void => {
        if (resting && !hold) show(under(resting, tables));
    };
    const drop = (): void => {
        hold = undefined;
        document.removeEventListener('keydown', onKey, true);
        look(frames.on(page, look));
    };
    const cancel = (): void => {
        if (!hold) return;
        if (hold.at !== undefined) setGuide(undefined);
        drop();
    };
    /* Escape gives a drag up, before it means anything to the text. */
    const onKey = (e: KeyboardEvent): void => {
        if (e.key !== 'Escape' || hold?.at === undefined) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        moved = true;
        cancel();
    };
    const draw = ({ hit }: Hold, at: number): void => {
        const { frame, line } = hit;
        const ratio = deviceRatio();
        const upright = line.kind === 'BEHIND_COLUMN';
        const [from, to] = upright
            ? [frame.rows[0]?.top ?? 0, frame.rows.at(-1)?.bottom ?? 0]
            : [frame.left, frame.right];
        setGuide({ page, upright, at: at / ratio, from: from / ratio, to: to / ratio });
    };

    return {
        hover: (e) => {
            resting = toLocal(e);
            look(frames.on(page, look));
        },
        leave: () => {
            resting = undefined;
            if (!hold) show(undefined);
        },
        begin: () => {
            cancel();
            moved = false;
        },
        press: (e) => {
            if (e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return false;
            const from = toLocal(e);
            const hit = under(from, frames.on(page, look));
            if (!hit) return false;
            hold = { press: e, from, hit };
            show(hit);
            document.addEventListener('keydown', onKey, true);
            return true;
        },
        move: (e) => {
            if (!hold) return undefined;
            const { press, from, hit } = hold;
            const now = toLocal(e);
            const upright = hit.line.kind === 'BEHIND_COLUMN';
            const [across, along] = upright
                ? [now.x - from.x, now.y - from.y]
                : [now.y - from.y, now.x - from.x];
            if (hold.at === undefined) {
                const ratio = deviceRatio();
                if (Math.hypot(across, along) <= slop * ratio) return undefined;
                if (Math.abs(across) < Math.abs(along)) {
                    drop();
                    return press;
                }
                moved = true;
            }
            const [least, most] = lineRange(hit, paintScale());
            const at = Math.min(Math.max(hit.at + across, least), most);
            hold.at = at;
            draw(hold, at);
            return undefined;
        },
        up: (e) => {
            if (!hold) return undefined;
            const { press, hit, at } = hold;
            resting = toLocal(e);
            drop();
            if (at === undefined) return press;
            const by = dragTwips(hit, at, paintScale());
            const done = (): void => void setGuide(undefined);
            if (by === 0) {
                done();
                return undefined;
            }
            /* The line stands where it was let go until the page shows it. The
               pointer is still on it: the next press may take it again. */
            client
                .dispatch({
                    type: 'MOVE_TABLE_LINE',
                    table_path: hit.frame.table_path,
                    line: hit.line,
                    by,
                })
                .catch((err: unknown) => console.error('moveTableLine failed', err))
                .finally(() => {
                    done();
                    look(frames.on(page, look));
                });
            return undefined;
        },
        holds: (e) => hold?.press.pointerId === e.pointerId,
        dragged: () => moved,
        cancel,
    };
}
