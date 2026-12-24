/**
 * changeHere — is there a tracked change at the caret or in the selection, and
 * which records does a decision about it take (issue #1185)? The rule is the
 * engine's own (`crates/engine/src/change_steps.rs`: `change_at`,
 * `resolve_changes_in`); this asks it of the list the review pane has, so the
 * page's menu offers Accept and Reject only where they do something.
 */
import type {
    BlockPath,
    LogicalPos,
    LogicalRange,
    PathStep,
    RevisionSnapshot,
    SelectionKind,
} from '@nge/core';

export interface ChangePlace {
    readonly range: LogicalRange;
    readonly kind: SelectionKind;
    /** `editingStory().rid`; absent in the body. */
    readonly story?: string | undefined;
}

export interface ChangeHere {
    /** The records of the change at the caret. Absent with a selection: the
     *  engine takes what is in it, and of a change that sticks out the part
     *  inside. */
    readonly ids?: number[];
}

const sameStep = (a: PathStep, b: PathStep): boolean => stepOrder(a, b) === 0;

function stepOrder(a: PathStep, b: PathStep): number {
    if (a.kind === 'BLOCK' && b.kind === 'BLOCK') return a.idx - b.idx;
    if (a.kind === 'CELL' && b.kind === 'CELL') return a.row - b.row || a.col - b.col;
    return a.kind === 'BLOCK' ? -1 : 1;
}

/** Which of two places the text comes to first. */
function order(a: LogicalPos, b: LogicalPos): number {
    const [p, q] = [a.path.steps, b.path.steps];
    for (let i = 0; i < Math.min(p.length, q.length); i++) {
        const by = stepOrder(p[i]!, q[i]!);
        if (by !== 0) return by;
    }
    return p.length - q.length || a.offset - b.offset;
}

const samePath = (a: BlockPath, b: BlockPath): boolean =>
    a.steps.length === b.steps.length && startsWith(a, b);

const startsWith = (path: BlockPath, head: BlockPath): boolean =>
    path.steps.length >= head.steps.length &&
    head.steps.every((step, i) => sameStep(step, path.steps[i]!));

const pathOf = (r: RevisionSnapshot): BlockPath =>
    r.path ?? { steps: [{ kind: 'BLOCK', idx: r.block }] };

/** How close the record is to a caret: inside changed text, beside it, the
 *  formatting of the caret's paragraph, the caret's table row or its table. */
function closeness(r: RevisionSnapshot, caret: LogicalPos): 4 | 3 | 2 | 1 | undefined {
    const path = pathOf(r);
    if (r.row !== undefined) return cellRow(caret.path, path) === r.row ? 1 : undefined;
    /* How a table is set (issue #660): the record names the table. */
    if (r.formatted === 'table') return cellRow(caret.path, path) === undefined ? undefined : 1;
    if (r.formatted === 'section' || !samePath(caret.path, path)) return undefined;
    if (r.para_props) return 2;
    if (caret.offset < r.start || caret.offset > r.end) return undefined;
    return r.start < caret.offset && caret.offset < r.end ? 4 : 3;
}

function atCaret(rows: readonly RevisionSnapshot[], caret: LogicalPos): ChangeHere | undefined {
    let best: { near: number; row: RevisionSnapshot } | undefined;
    for (const row of rows) {
        const near = closeness(row, caret);
        if (near !== undefined && (best === undefined || near >= best.near)) best = { near, row };
    }
    if (best === undefined) return undefined;
    const { row } = best;
    const one = row.change === undefined ? [row] : rows.filter((r) => r.change === row.change);
    return { ids: one.flatMap((r) => (r.revision_id === undefined ? [] : [r.revision_id])) };
}

/** Whether a selection from `start` to `end` holds something of the record. */
function reaches(r: RevisionSnapshot, start: LogicalPos, end: LogicalPos): boolean {
    const path = pathOf(r);
    const [from, to] = [r.start, r.end].map((offset) => ({ path, offset }));
    if (r.row !== undefined) {
        /* A selection that goes into a table from outside has whole rows. */
        const [starts, ends] = [start, end].map((p) => cellRow(p.path, path));
        if (starts === r.row && ends === r.row) return false;
        const first = { path: { steps: [...path.steps, cellStep(r.row)] }, offset: 0 };
        return (
            (starts === r.row || order(start, first) < 0) &&
            (ends === r.row || order(first, end) < 0)
        );
    }
    if (r.mark || r.formatted === 'section') {
        return order(start, to!) <= 0 && order(to!, end) < 0;
    }
    if (r.para_props) return order(start, from!) <= 0 && order(to!, end) <= 0 && r.end > r.start;
    return order(from!, end) < 0 && order(start, to!) < 0;
}

const cellStep = (row: number): PathStep => ({ kind: 'CELL', row, col: 0 });

/** The row of the table at `table` that `path` is in. */
function cellRow(path: BlockPath, table: BlockPath): number | undefined {
    const step = path.steps[table.steps.length];
    return step?.kind === 'CELL' && startsWith(path, table) ? step.row : undefined;
}

/** The same for a rectangle of cells: what stands in one of its rows. Its
 *  columns are the grid's and the record's the row's, so they are not told
 *  apart here. */
function inCells(
    r: RevisionSnapshot,
    cells: Extract<SelectionKind, { kind: 'TABLE_CELLS' }>,
): boolean {
    const path = pathOf(r);
    /* A row's record names the table itself. */
    const own = r.row !== undefined && samePath(path, cells.table_path) ? r.row : undefined;
    const row = own ?? cellRow(path, cells.table_path);
    return row !== undefined && row >= cells.from_row && row <= cells.to_row;
}

/** What Accept and Reject mean at `place`; `undefined`: nothing. */
export function changeHere(
    rows: readonly RevisionSnapshot[],
    place: ChangePlace,
): ChangeHere | undefined {
    const here = rows.filter((r) => r.story?.rid === place.story);
    const { kind } = place;
    if (kind.kind === 'TABLE_CELLS') return here.some((r) => inCells(r, kind)) ? {} : undefined;
    const { start, end } = place.range;
    if (order(start, end) === 0) return atCaret(here, start);
    const [first, last] = order(start, end) < 0 ? [start, end] : [end, start];
    return here.some((r) => reaches(r, first, last)) ? {} : undefined;
}
