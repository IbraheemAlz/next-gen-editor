/**
 * ChartDataDialog — the numbers of the selected chart in a sheet (issue #947):
 * a row per category, a column per series, and above it the kind of chart, its
 * title, its legend and its data labels. OK is ONE `Command::SetChart`, one
 * undo step, none when nothing was changed; the workbook in the document says
 * the same afterwards.
 *
 * The sheet is an ARIA grid: one tab stop, arrows and Enter move in it. Cells
 * copied from a spreadsheet go in from the current cell on. Only the rows in
 * view are in the page, so a chart of four thousand rows opens like one of
 * four.
 */
import {
    For,
    Index,
    Show,
    batch,
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    on,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    type ChartData,
    type ChartKind,
    type ChartLegendPlace,
    type PictureAddress,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import {
    MAX_ROWS,
    MAX_SERIES,
    cellNumber,
    cellText,
    fromSheet,
    rowsShown,
    toSheet,
    withCell,
    withPasted,
    withRow,
    withSeries,
    withoutRow,
    withoutSeries,
    type Sheet,
} from './chartData';
import { focusEditorInput } from './focus';
import { pictureToolsFor } from './pictureToolsState';
import './OptionsForm.css';
import './ChartDataDialog.css';

/* Every word a reader sees, in one place for the translation. */
const WORDS = {
    dialog: 'Edit Chart Data',
    kind: 'Chart type',
    kinds: {
        column: 'Column',
        bar: 'Bar',
        line: 'Line',
        area: 'Area',
        pie: 'Pie',
        doughnut: 'Doughnut',
    } satisfies Record<ChartKind, string>,
    several: 'Combination (as it is)',
    title: 'Title',
    legend: 'Legend',
    legends: {
        bottom: 'Bottom',
        top: 'Top',
        left: 'Left',
        right: 'Right',
        top_right: 'Top right',
    } satisfies Record<ChartLegendPlace, string>,
    noLegend: 'None',
    labels: 'Show the numbers on the chart',
    sheet: 'Numbers of the chart',
    categories: 'Categories',
    category: (row: number) => `Category ${row}`,
    series: (n: number) => `Series ${n}`,
    nameOf: (n: number) => `Name of series ${n}`,
    cell: (series: string, category: string) => `${series}, ${category}`,
    addRow: 'Insert row below',
    addSeries: 'Insert series after',
    deleteRow: 'Delete row',
    deleteSeries: 'Delete series',
    locked: 'The numbers of this chart come from cells that cannot be changed here. Its type, title, legend and labels can be.',
    unknown: 'The numbers of this kind of chart cannot be changed here.',
    gone: 'This chart is no longer in the document.',
    noNumber: (text: string) => `“${text}” is no number.`,
    restarted: 'Nothing was changed because the editor restarted. Try again.',
    cancel: 'Cancel',
    ok: 'OK',
};

/** The height of a row, the same in `ChartDataDialog.css`. */
const ROW = 30;

export interface ChartDataDialogProps {
    open: boolean;
    onClose: () => void;
}

export const ChartDataDialog: Component<ChartDataDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const tools = pictureToolsFor(useEngine());
    const id = createUniqueId();
    const [sheet, setSheet] = createSignal<Sheet | undefined>(undefined);
    const [kind, setKind] = createSignal<ChartKind | undefined>(undefined);
    const [several, setSeveral] = createSignal(false);
    const [title, setTitle] = createSignal('');
    const [legend, setLegend] = createSignal<ChartLegendPlace | undefined>(undefined);
    const [labels, setLabels] = createSignal(false);
    const [locked, setLocked] = createSignal(false);
    const [message, setMessage] = createSignal('');
    /* The current cell: row -1 is the names, column 0 the categories. */
    const [at, setAt] = createSignal({ row: 0, column: 1 });
    const [top, setTop] = createSignal(0);
    let box: HTMLDivElement | undefined;
    let chart: PictureAddress | undefined;
    let sending = false;

    const load = async (): Promise<void> => {
        chart = tools.picture();
        if (!chart) return;
        const evt = await cmd.getChart(chart);
        if (!props.open) return;
        if (evt.type !== 'CHART_DATA') {
            setMessage(evt.type === 'ERROR' ? WORDS.gone : '');
            return;
        }
        const data = evt.data;
        if (!data) {
            setMessage(WORDS.unknown);
            return;
        }
        batch(() => {
            setSheet(toSheet(data));
            setKind(data.kind);
            setSeveral(data.kind === undefined);
            setTitle(data.title ?? '');
            setLegend(data.legend);
            setLabels(data.labels ?? false);
            setLocked(evt.locked);
        });
        queueMicrotask(() => go(0, 1));
    };
    const ask = (): void => void load().catch(() => undefined);

    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                batch(() => {
                    setSheet(undefined);
                    setMessage('');
                    setLocked(false);
                    setAt({ row: 0, column: 1 });
                    setTop(0);
                });
                sending = false;
                ask();
            },
        ),
    );
    createEffect(on(state.lastRecovery, () => props.open && !sheet() && ask(), { defer: true }));

    const rows = (): number => sheet()?.categories.length ?? 0;
    const columns = (): number => (sheet()?.series.length ?? 0) + 1;
    const shown = createMemo(() => rowsShown(rows(), top(), 300, ROW));
    const visible = createMemo(() => {
        const { from, to } = shown();
        return Array.from({ length: to - from }, (_, i) => from + i);
    });

    /** The current cell is the one at `row` and `column`, in view and with
     *  the caret in it. */
    const go = (row: number, column: number): void => {
        const to = {
            row: Math.max(-1, Math.min(row, rows() - 1)),
            column: Math.max(0, Math.min(column, columns() - 1)),
        };
        /* The corner has no text of its own. */
        if (to.row < 0 && to.column === 0) return;
        setAt(to);
        if (box && to.row >= 0) {
            /* The row of the names stays above the others. */
            const above = to.row * ROW;
            const room = box.clientHeight - 2 * ROW;
            if (above < box.scrollTop) box.scrollTop = above;
            else if (above > box.scrollTop + room) box.scrollTop = above - room;
            setTop(box.scrollTop);
        }
        const cell = box?.querySelector<HTMLInputElement>(
            `[data-row="${to.row}"][data-column="${to.column}"]`,
        );
        cell?.focus({ preventScroll: true });
        cell?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
        cell?.select();
    };

    const change = (next: Sheet | undefined): void => {
        if (!next || locked()) return;
        setMessage('');
        setSheet(next);
    };
    const type = (row: number, column: number, text: string): void => {
        const now = sheet();
        change(now && withCell(now, row, column, text));
    };

    const onKeyDown = (e: KeyboardEvent): void => {
        if (e.isComposing || e.altKey) return;
        const { row, column } = at();
        const cell = e.target instanceof HTMLInputElement ? e.target : undefined;
        const ends = {
            start: !cell || (cell.selectionStart === 0 && cell.selectionEnd === 0),
            end: !cell || cell.selectionStart === cell.value.length,
            all: !!cell && cell.selectionStart === 0 && cell.selectionEnd === cell.value.length,
        };
        const rtl = !!box && getComputedStyle(box).direction === 'rtl';
        const sideways = (left: boolean): boolean => {
            /* In a cell the caret moves first; one whose text is selected,
               as it is on arrival, is left at once. */
            const text = cell && getComputedStyle(cell).direction === 'rtl';
            if (!(ends.all || (left !== !!text ? ends.start : ends.end))) return false;
            go(row, column + (left === rtl ? 1 : -1));
            return true;
        };
        const page = Math.max(1, Math.floor((box?.clientHeight ?? 0) / ROW) - 2);
        const done = ((): boolean => {
            switch (e.key) {
                case 'ArrowDown':
                    go(row + 1, column);
                    return true;
                case 'Enter':
                    if (e.ctrlKey || e.metaKey) void apply();
                    else go(row + (e.shiftKey ? -1 : 1), column);
                    return true;
                case 'ArrowUp':
                    go(row - 1, column);
                    return true;
                case 'ArrowLeft':
                    return !e.shiftKey && sideways(true);
                case 'ArrowRight':
                    return !e.shiftKey && sideways(false);
                case 'PageDown':
                    go(row + page, column);
                    return true;
                case 'PageUp':
                    go(Math.max(0, row - page), column);
                    return true;
                case 'Home':
                case 'End':
                    if (!e.ctrlKey) return false;
                    go(e.key === 'Home' ? 0 : rows() - 1, e.key === 'Home' ? 1 : columns() - 1);
                    return true;
                default:
                    return false;
            }
        })();
        if (done) {
            e.preventDefault();
            e.stopPropagation();
        }
    };

    const onPaste = (e: ClipboardEvent): void => {
        const now = sheet();
        const text = e.clipboardData?.getData('text/plain') ?? '';
        if (!now || locked()) return;
        const { row, column } = at();
        const next = withPasted(now, row, column, text, (n) => WORDS.series(n + 1));
        if (!next) return;
        e.preventDefault();
        change(next);
        go(row, column);
    };

    const edit = (what: (now: Sheet) => Sheet, row: number, column: number): void => {
        const now = sheet();
        if (!now) return;
        change(what(now));
        go(row, column);
    };
    const here = (): number => Math.max(0, at().row);
    const seriesHere = (): number => Math.max(0, at().column - 1);

    const close = (): void => {
        props.onClose();
        focusEditorInput();
    };

    const apply = async (): Promise<void> => {
        const now = sheet();
        if (sending || !chart || !now) return;
        const numbers = fromSheet(now);
        if ('row' in numbers) {
            const text = cellText(now, numbers.row, numbers.series + 1);
            setMessage(WORDS.noNumber(text));
            go(numbers.row, numbers.series + 1);
            return;
        }
        const [k, l, t] = [kind(), legend(), title()];
        const data: ChartData = {
            ...(k === undefined ? {} : { kind: k }),
            ...(t.trim() === '' ? {} : { title: t }),
            ...(l === undefined ? {} : { legend: l }),
            labels: labels(),
            ...numbers,
        };
        sending = true;
        try {
            const evt = await cmd.setChart(chart, data);
            if (evt.type === 'ERROR') setMessage(refusalText(evt));
            else close();
        } catch {
            setMessage(WORDS.restarted);
        } finally {
            sending = false;
        }
    };

    /** One cell; `row` -1: the name of a series. */
    const Cell: Component<{ row: number; column: number }> = (cell) => {
        const text = (): string => {
            const now = sheet();
            return now ? cellText(now, cell.row, cell.column) : '';
        };
        const label = (): string => {
            const name = (): string =>
                cellText(sheet()!, -1, cell.column) || WORDS.series(cell.column);
            const category = (): string =>
                cellText(sheet()!, cell.row, 0) || WORDS.category(cell.row + 1);
            if (!sheet()) return '';
            if (cell.row < 0) return WORDS.nameOf(cell.column);
            if (cell.column === 0) return WORDS.category(cell.row + 1);
            return WORDS.cell(name(), category());
        };
        const number = (): boolean => cell.row >= 0 && cell.column > 0;
        const wrong = (): boolean => number() && cellNumber(text()) === undefined;
        const current = (): boolean => at().row === cell.row && at().column === cell.column;
        return (
            <input
                class="nge-chart-data__cell"
                classList={{ 'nge-chart-data__cell--number': number() }}
                type="text"
                dir={number() ? 'ltr' : 'auto'}
                inputmode={number() ? 'decimal' : 'text'}
                autocomplete="off"
                spellcheck={false}
                data-row={cell.row}
                data-column={cell.column}
                tabindex={current() ? 0 : -1}
                aria-label={label()}
                aria-invalid={wrong()}
                readOnly={locked()}
                value={text()}
                onFocus={() => setAt({ row: cell.row, column: cell.column })}
                onInput={(e) => type(cell.row, cell.column, e.currentTarget.value)}
            />
        );
    };

    return (
        <Dialog
            open={props.open}
            title={WORDS.dialog}
            size="lg"
            onClose={close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {WORDS.cancel}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={!sheet()}
                        data-nge-command="SET_CHART"
                    >
                        {WORDS.ok}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form nge-chart-data"
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <Show when={sheet()}>
                    <div class="nge-chart-data__looks">
                        <label class="nge-form__label" for={`${id}-kind`}>
                            {WORDS.kind}
                        </label>
                        <select
                            id={`${id}-kind`}
                            class="nge-form__select"
                            onChange={(e) =>
                                setKind((e.currentTarget.value || undefined) as ChartKind | undefined)
                            }
                        >
                            <Show when={several()}>
                                <option value="" selected={kind() === undefined}>
                                    {WORDS.several}
                                </option>
                            </Show>
                            <For each={Object.entries(WORDS.kinds)}>
                                {([value, word]) => (
                                    <option value={value} selected={kind() === value}>
                                        {word}
                                    </option>
                                )}
                            </For>
                        </select>
                        <label class="nge-form__label" for={`${id}-legend`}>
                            {WORDS.legend}
                        </label>
                        <select
                            id={`${id}-legend`}
                            class="nge-form__select"
                            onChange={(e) =>
                                setLegend(
                                    (e.currentTarget.value || undefined) as
                                        | ChartLegendPlace
                                        | undefined,
                                )
                            }
                        >
                            <option value="" selected={legend() === undefined}>
                                {WORDS.noLegend}
                            </option>
                            <For each={Object.entries(WORDS.legends)}>
                                {([value, word]) => (
                                    <option value={value} selected={legend() === value}>
                                        {word}
                                    </option>
                                )}
                            </For>
                        </select>
                        <label class="nge-form__label" for={`${id}-title`}>
                            {WORDS.title}
                        </label>
                        <input
                            id={`${id}-title`}
                            class="nge-form__input nge-chart-data__title"
                            type="text"
                            dir="auto"
                            autocomplete="off"
                            value={title()}
                            onInput={(e) => setTitle(e.currentTarget.value)}
                        />
                        <label class="nge-options__check nge-chart-data__labels">
                            <input
                                type="checkbox"
                                checked={labels()}
                                onChange={(e) => setLabels(e.currentTarget.checked)}
                            />
                            <span>{WORDS.labels}</span>
                        </label>
                    </div>
                    <div
                        class="nge-chart-data__box"
                        ref={(el) => (box = el)}
                        onScroll={(e) => setTop(e.currentTarget.scrollTop)}
                        onKeyDown={onKeyDown}
                        onPaste={onPaste}
                    >
                        <table
                            class="nge-chart-data__sheet"
                            role="grid"
                            aria-label={WORDS.sheet}
                            aria-rowcount={rows() + 1}
                            aria-colcount={columns()}
                            aria-readonly={locked()}
                            aria-describedby={locked() ? `${id}-locked` : undefined}
                        >
                            <thead>
                                <tr aria-rowindex={1}>
                                    <th scope="col" class="nge-chart-data__corner">
                                        {WORDS.categories}
                                    </th>
                                    <Index each={sheet()!.series}>
                                        {(_, i) => (
                                            <th scope="col">
                                                <Cell row={-1} column={i + 1} />
                                            </th>
                                        )}
                                    </Index>
                                </tr>
                            </thead>
                            <tbody>
                                <Show when={shown().from > 0}>
                                    <tr
                                        aria-hidden="true"
                                        style={{ height: `${shown().from * ROW}px` }}
                                    />
                                </Show>
                                <For each={visible()}>
                                    {(row) => (
                                        <tr aria-rowindex={row + 2}>
                                            <th scope="row">
                                                <Cell row={row} column={0} />
                                            </th>
                                            <Index each={sheet()!.series}>
                                                {(_, i) => (
                                                    <td>
                                                        <Cell row={row} column={i + 1} />
                                                    </td>
                                                )}
                                            </Index>
                                        </tr>
                                    )}
                                </For>
                                <Show when={shown().to < rows()}>
                                    <tr
                                        aria-hidden="true"
                                        style={{ height: `${(rows() - shown().to) * ROW}px` }}
                                    />
                                </Show>
                            </tbody>
                        </table>
                    </div>
                    <Show
                        when={!locked()}
                        fallback={
                            <p class="nge-form__hint" id={`${id}-locked`}>
                                {WORDS.locked}
                            </p>
                        }
                    >
                        <div class="nge-chart-data__tools">
                            <button
                                class="nge-btn"
                                type="button"
                                disabled={rows() >= MAX_ROWS}
                                onClick={() =>
                                    edit(
                                        (s) => withRow(s, at().row + 1),
                                        at().row + 1,
                                        at().column,
                                    )
                                }
                            >
                                {WORDS.addRow}
                            </button>
                            <button
                                class="nge-btn"
                                type="button"
                                disabled={rows() < 2}
                                onClick={() =>
                                    edit((s) => withoutRow(s, here()), here(), at().column)
                                }
                            >
                                {WORDS.deleteRow}
                            </button>
                            <button
                                class="nge-btn"
                                type="button"
                                disabled={columns() > MAX_SERIES}
                                onClick={() => {
                                    const next = Math.min(at().column, columns() - 1);
                                    const name = WORDS.series(columns());
                                    edit((s) => withSeries(s, next, name), -1, next + 1);
                                }}
                            >
                                {WORDS.addSeries}
                            </button>
                            <button
                                class="nge-btn"
                                type="button"
                                disabled={columns() < 3}
                                onClick={() =>
                                    edit(
                                        (s) => withoutSeries(s, seriesHere()),
                                        at().row,
                                        Math.max(1, Math.min(at().column, columns() - 2)),
                                    )
                                }
                            >
                                {WORDS.deleteSeries}
                            </button>
                        </div>
                    </Show>
                </Show>
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
