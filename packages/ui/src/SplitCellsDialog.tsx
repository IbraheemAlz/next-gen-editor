/**
 * SplitCellsDialog — Word's "Split Cells" (issue #1355): how many columns and
 * rows a cell becomes, or several cells, joined first or each for itself. Its
 * openers name the gated command (`protectionGate`).
 */
import { createEffect, createSignal, createUniqueId, on, type Component } from 'solid-js';
import { createEditorCommands } from '@nge/core';
import type { TableCells } from './createTableTools';
import { Dialog } from './Dialog';
import { createAnswer } from './dialogAnswer';
import { focusEditorInput } from './focus';
import { t } from './language';
import { proposedSplit, typedSplit } from './splitCellsForm';
import { LIMITS } from './tableSizeModel';
import './OptionsForm.css';

export const SplitCellsDialog: Component<{
    /** The cells as they were when it was opened; none: it is closed. */
    cells: TableCells | undefined;
    onClose: () => void;
}> = (props) => {
    const cmd = createEditorCommands();
    const id = createUniqueId();
    const [cols, setCols] = createSignal('');
    const [rows, setRows] = createSignal('');
    const [mergeFirst, setMergeFirst] = createSignal(false);
    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const { problem, say, busy, send } = createAnswer(close);

    /** The numbers belong to the box: other ones once it changes. */
    const start = (cells: TableCells, joined: boolean) => {
        const size = proposedSplit(cells, joined);
        setMergeFirst(joined);
        setCols(String(size.cols));
        setRows(String(size.rows));
        say('');
    };
    createEffect(
        on(
            () => props.cells,
            (cells) => {
                if (cells) start(cells, cells.multi);
            },
        ),
    );

    const apply = (cells: TableCells) => {
        const size = typedSplit(cells, mergeFirst(), cols(), rows());
        if ('refusal' in size) {
            say(size.refusal);
            return;
        }
        void send(() =>
            cmd.splitCells(cells.tablePath, {
                from_row: cells.top,
                from_col: cells.left,
                to_row: cells.bottom,
                to_col: cells.right,
                columns: size.cols,
                rows: size.rows,
                merge_first: mergeFirst(),
            }),
        );
    };
    const field = (
        of: 'cols' | 'rows',
        label: string,
        value: () => string,
        set: (v: string) => void,
    ) => (
        <>
            <label class="nge-form__label" for={`${id}-${of}`}>
                {label}
            </label>
            <input
                id={`${id}-${of}`}
                class="nge-form__input"
                type="number"
                min={1}
                max={LIMITS[of]}
                step={1}
                value={value()}
                onInput={(e) => {
                    set(e.currentTarget.value);
                    say('');
                }}
            />
        </>
    );

    return (
        <Dialog
            open={props.cells !== undefined}
            title={t('Split Cells')}
            onClose={close}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={busy()}
                        data-nge-command="SPLIT_CELLS"
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    if (props.cells) apply(props.cells);
                }}
            >
                <div class="nge-options__grid">
                    {field('cols', t('Number of columns'), cols, setCols)}
                    {field('rows', t('Number of rows'), rows, setRows)}
                </div>
                <label class="nge-options__check">
                    <input
                        type="checkbox"
                        checked={mergeFirst()}
                        disabled={props.cells?.multi !== true}
                        onChange={(e) => {
                            if (props.cells) start(props.cells, e.currentTarget.checked);
                        }}
                    />
                    <span>{t('Merge cells before split')}</span>
                </label>
                <p class="nge-form__message" role="alert">
                    <bdi>{problem()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
