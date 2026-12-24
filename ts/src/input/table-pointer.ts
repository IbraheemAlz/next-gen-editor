/* Issue #1175 — the pointer at the lines of a table, and beside it.
 *
 * A press on a line decides nothing: moved across the line it drags it, moved
 * along the line it marks text from where it came down, and let go it is the
 * press it would have been without the line. So the canvas keeps its press
 * (`pointer.ts`) until this module says whose it is. What a drag changes is
 * one command when the button comes up: one undo step.
 *
 * A press beside the table picks a column, a row or all of it, and a drag from
 * there goes on over more. */
import { createSignal } from 'solid-js';
import type { TableFrame } from '@nge/core';
import type { EngineClient } from '../engine/engine-client';
import type { Point } from '../engine/types';
import { deviceRatio, paintScale } from '../state/engine-store';
import { tableFramesOf } from '../state/table-frames';
import {
    dragTwips,
    handleBox,
    lineRange,
    pickBar,
    pickOnTo,
    tableLineAt,
    tableNear,
    tablePickAt,
    type Box,
    type LineHit,
    type Pick,
} from '../state/table-lines';

/** What a page shows of all this, in CSS px. */
export interface TableMarks {
    page: number;
    /** The line on its way: a box without a width, or without a height. */
    guide?: Box;
    /** Beside what a press here picks. */
    bar?: Box;
    /** The square that picks the table. */
    handle?: Box;
}

const [marks, setMarks] = createSignal<TableMarks | undefined>(undefined, {
    equals: (a, b) => JSON.stringify(a) === JSON.stringify(b),
});
export const tableMarks = (page: number): TableMarks | undefined => {
    const shown = marks();
    return shown?.page === page ? shown : undefined;
};

const UPRIGHT = 'editor-canvas--column-line';
const LEVEL = 'editor-canvas--row-line';
const PICKS = 'editor-canvas--pick';

/** A press that is kept. */
type Hold = { press: PointerEvent } & (
    | {
          hit: LineHit;
          from: Point;
          /** Where the line is by now; `undefined` while the press may still
           *  be one for the text. */
          at?: number;
      }
    | { start: Pick; now: Pick }
);

export interface TablePointer {
    /** The pointer moves over the page with no button down. */
    hover(e: PointerEvent): void;
    leave(): void;
    /** A new press, wherever it is: the last one is over. */
    begin(): void;
    /** Whether the press is kept: on a line until it is known what for, or
     *  beside a table. */
    press(e: PointerEvent): boolean;
    /** The pointer that pressed moves: the press, once it is one for the text. */
    move(e: PointerEvent): PointerEvent | undefined;
    /** It comes up: the press, if it is one for the text after all. */
    up(e: PointerEvent): PointerEvent | undefined;
    /** Whether the press of this pointer is kept here. */
    holds(e: PointerEvent): boolean;
    /** The last press was the table's: the click behind it is no click. */
    took(): boolean;
    /** Nothing more comes of it (Escape, a pointer that is taken away). */
    cancel(): void;
    /** The page has no canvas any more. */
    detach(): void;
}

export function createTablePointer(
    canvas: HTMLCanvasElement,
    client: EngineClient,
    page: number,
    /** The place on this page, and the page under a captured pointer. */
    places: {
        toLocal: (e: MouseEvent) => Point;
        dragPlace: (e: MouseEvent) => { page: number; at: Point };
    },
    slop: number,
): TablePointer {
    const { toLocal, dragPlace } = places;
    const frames = tableFramesOf(client);
    let hold: Hold | undefined;
    let taken = false;
    /* A line was let go and the page does not show it there yet. */
    let landing = false;
    /* Where the pointer rests, for an answer that comes later. */
    let resting: Point | undefined;

    const css = (box: Box | undefined): Box | undefined => {
        const ratio = deviceRatio();
        return (
            box && {
                left: box.left / ratio,
                top: box.top / ratio,
                width: box.width / ratio,
                height: box.height / ratio,
            }
        );
    };
    const lineAt = (tables: readonly TableFrame[], at: Point): LineHit | undefined =>
        frames.fixed ? undefined : tableLineAt(tables, at, deviceRatio());
    const show = (tables: readonly TableFrame[]): void => {
        const ratio = deviceRatio();
        const at = resting;
        const hit = at && lineAt(tables, at);
        const pick = at && !hit ? tablePickAt(tables, at, ratio) : undefined;
        const near = at && tableNear(tables, at, ratio);
        canvas.classList.toggle(UPRIGHT, hit?.line.kind === 'BEHIND_COLUMN');
        canvas.classList.toggle(LEVEL, hit?.line.kind === 'UNDER_ROW');
        canvas.classList.toggle(PICKS, pick !== undefined);
        const [bar, handle] = [
            css(pick && pickBar(pick, ratio)),
            css(near && handleBox(near, ratio)),
        ];
        if (bar || handle) setMarks({ page, ...(bar && { bar }), ...(handle && { handle }) });
        else setMarks((was) => (was?.page === page ? undefined : was));
    };
    const look = (tables: readonly TableFrame[]): void => {
        if (!hold && !landing) show(tables);
    };
    const lookAgain = (): void => look(resting ? frames.on(page, look) : []);
    /* What shows beside a table goes when the table may be elsewhere, as while
       somebody types; the next move of the pointer brings it back. */
    const detach = client.subscribe((ev) => {
        if (ev.type !== 'PAINTED' || hold || landing) return;
        setMarks((was) => (was?.page === page ? undefined : was));
    });

    const drop = (): void => {
        hold = undefined;
        document.removeEventListener('keydown', onKey, true);
        lookAgain();
    };
    const cancel = (): void => {
        if (hold) drop();
    };
    /* Escape gives the drag of a line up, before it means anything to the
       text. */
    const onKey = (e: KeyboardEvent): void => {
        if (e.key !== 'Escape' || !hold || !('hit' in hold) || hold.at === undefined) return;
        e.preventDefault();
        e.stopImmediatePropagation();
        cancel();
    };

    const drawGuide = ({ frame, line }: LineHit, at: number): void => {
        const upright = line.kind === 'BEHIND_COLUMN';
        const [top, bottom] = [frame.rows[0]?.top ?? 0, frame.rows.at(-1)?.bottom ?? 0];
        const guide = css(
            upright
                ? { left: at, top, width: 0, height: bottom - top }
                : { left: frame.left, top: at, width: frame.right - frame.left, height: 0 },
        );
        setMarks({ page, ...(guide && { guide }) });
    };
    const select = (pick: Pick): void => {
        const bar = css(pickBar(pick, deviceRatio()));
        setMarks({ page, ...(bar && { bar }) });
        client
            .dispatch({
                type: 'SELECT_TABLE_LINES',
                table_path: pick.frame.table_path,
                axis: pick.axis,
                from: pick.from,
                to: pick.to,
            })
            .catch((err: unknown) => console.error('selectTableLines failed', err));
    };

    /* A drag from beside the table goes on over more of it, on the page the
       pointer is over. */
    const extend = (e: PointerEvent): void => {
        if (!hold || !('start' in hold)) return;
        const { page: over, at } = dragPlace(e);
        const now = pickOnTo(hold.start, frames.on(over, () => extend(e)), at);
        if (!now || (now.from === hold.now.from && now.to === hold.now.to)) return;
        hold.now = now;
        select(now);
    };

    return {
        hover: (e) => {
            resting = toLocal(e);
            lookAgain();
        },
        leave: () => {
            resting = undefined;
            lookAgain();
        },
        begin: () => {
            cancel();
            taken = false;
        },
        press: (e) => {
            if (e.shiftKey || e.ctrlKey || e.metaKey || e.altKey) return false;
            const from = toLocal(e);
            const tables = frames.on(page, look);
            const hit = lineAt(tables, from);
            if (hit) {
                resting = from;
                show(tables);
                hold = { press: e, from, hit };
                document.addEventListener('keydown', onKey, true);
                return true;
            }
            const start = tablePickAt(tables, from, deviceRatio());
            if (!start) return false;
            taken = true;
            hold = { press: e, start, now: start };
            select(start);
            return true;
        },
        move: (e) => {
            if (!hold) return undefined;
            if ('start' in hold) {
                extend(e);
                return undefined;
            }
            const { press, from, hit } = hold;
            const to = toLocal(e);
            const upright = hit.line.kind === 'BEHIND_COLUMN';
            const [across, along] = upright
                ? [to.x - from.x, to.y - from.y]
                : [to.y - from.y, to.x - from.x];
            if (hold.at === undefined) {
                if (Math.hypot(across, along) <= slop * deviceRatio()) return undefined;
                if (Math.abs(across) < Math.abs(along)) {
                    drop();
                    return press;
                }
                taken = true;
            }
            const [least, most] = lineRange(hit, paintScale());
            hold.at = Math.min(Math.max(hit.at + across, least), most);
            drawGuide(hit, hold.at);
            return undefined;
        },
        up: (e) => {
            const held = hold;
            resting = toLocal(e);
            if (!held || 'start' in held) {
                drop();
                return undefined;
            }
            const { press, hit, at } = held;
            const by = at === undefined ? 0 : dragTwips(hit, at, paintScale());
            if (by === 0) {
                drop();
                return at === undefined ? press : undefined;
            }
            /* The line stands where it was let go until the page shows it. The
               pointer is still on it: the next press may take it again. */
            landing = true;
            drop();
            client
                .dispatch({
                    type: 'MOVE_TABLE_LINE',
                    table_path: hit.frame.table_path,
                    line: hit.line,
                    by,
                })
                .catch((err: unknown) => console.error('moveTableLine failed', err))
                .finally(() => {
                    landing = false;
                    lookAgain();
                });
            return undefined;
        },
        holds: (e) => hold?.press.pointerId === e.pointerId,
        took: () => taken,
        cancel,
        detach: () => {
            detach();
            resting = undefined;
            cancel();
            show([]);
        },
    };
}
