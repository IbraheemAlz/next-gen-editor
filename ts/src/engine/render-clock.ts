/* The clock DATE / TIME fields resolve against (issues #43, #77, #793, #751).
 *
 * The engine core never reads a wall clock: the shell injects one with
 * `SET_RENDER_DATE`. It used to do so at boot and after a recovery only, so
 * F9, a save or a PDF export an hour later still wrote the boot time (#793),
 * and a replayed F9 had no clock at all: the injection is the worker's own
 * dispatch, never journalled (#751).
 *
 * Now a command that evaluates fields (`CommandMeta.reads_clock`, ONE
 * classification in `bridge::meta`) carries the time it was ISSUED on its
 * request envelope (`{ id, cmd, clock }`, stamped by `EngineClient`). The
 * worker installs it right before the command, inside the same queue task,
 * and journals it right before the command's own row (`journalRows`). One
 * task means that no snapshot can fall between the two rows, so a replay
 * always evaluates the command against the clock the live one saw.
 *
 * A pure module (no wasm, no DOM), covered by vitest. */
import { commandMeta } from '@nge/core/command-meta';
import type { Command } from '../../../crates/engine-wasm/pkg/engine_wasm.js';

export type RenderClock = Extract<Command, { type: 'SET_RENDER_DATE' }>;

/** `now` as the engine takes it: local calendar date + clock, with seconds,
 *  and how many minutes that clock is ahead of UTC (issue #127: a file says in
 *  UTC when it was made and saved). */
export function renderClock(now: Date): RenderClock {
    return {
        type: 'SET_RENDER_DATE',
        year: now.getFullYear(),
        month: now.getMonth() + 1,
        day: now.getDate(),
        hour: now.getHours(),
        minute: now.getMinutes(),
        second: now.getSeconds(),
        utc_offset: 0 - now.getTimezoneOffset(),
    };
}

/** The clock `cmd` must be posted with, or `undefined` when it evaluates no
 *  fields. `now` is only read for a command that needs it. */
export function clockFor(cmd: Command, now: () => Date = () => new Date()): RenderClock | undefined {
    return commandMeta(cmd.type).reads_clock ? renderClock(now()) : undefined;
}

/** What becomes of the clock a command brought, once the command has run. */
export type ClockAfter = 'restore' | 'repaint' | 'keep';

/** DATE / TIME are painted live, with the clock in force, and the caret, the
 *  selection and a click are measured against a layout made with it: the
 *  clock must not move on without a paint.
 *
 *  - A save or an export only reads the document, and a refused command (its
 *    `reply` is an `ERROR`) did nothing: the clock before it is put back, and
 *    the pages stay as they were painted. Only the date of the save itself
 *    (SAVEDATE, #1068) is new on them: the engine paints it with that clock.
 *  - A command that changed the document has repainted it.
 *  - One that did not (an F9 that finds every stored result up to date) still
 *    has the new time to show: repaint. */
export function clockAfter(cmd: Command, reply: string, documentChanged: boolean): ClockAfter {
    if (reply === 'ERROR' || commandMeta(cmd.type).read_only) return 'restore';
    return documentChanged ? 'keep' : 'repaint';
}

/** The event-log rows of a command, in replay order: the clock the engine
 *  accepted for it first (`undefined`: it carried none, or an unusable one),
 *  then what ran for it (one command, for a large paste several: #837). */
export function journalRows(ran: readonly Command[], clock: Command | undefined): Command[] {
    return clock === undefined ? [...ran] : [clock, ...ran];
}
