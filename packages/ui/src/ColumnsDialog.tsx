/**
 * ColumnsDialog — Word's Layout > Columns > "More Columns" (issue #705): the
 * number of columns of the sections the selection touches, their widths and
 * the spaces between them, and the line between. It opens on the last of
 * them, and OK gives all of them what it shows (issue #998).
 *
 * Laid out and worded like Word for the web's dialog. The numbers follow
 * `columnsModel.ts`: the columns always fill the section's text area, so an
 * entry moves others the way it does in Word. Everything is a draft until
 * OK, which sends ONE `Command::SetColumns` (one undo step); a section that
 * already looks like the draft is left alone by the engine (issue #812). OK
 * without an edit sends nothing.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    For,
    Index,
    on,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import {
    applyPreset,
    COLUMN_PRESETS,
    columnsCommand,
    maxColumns,
    presetFits,
    presetOf,
    sectionColumns,
    setCount,
    setEqual,
    setSeparator,
    setSpace,
    setWidth,
    spaceLimits,
    widthLimits,
    type ColumnsDraft,
    type Limits,
} from './columnsModel';
import { Dialog } from './Dialog';
import { restarted } from './dialogAnswer';
import { refusalText } from './ErrorToast';
import { t } from './language';
import { ColumnsIcon } from './layoutIcons';
import { measureLabel } from './measure';
import { MeasureField } from './MeasureField';
import { showNumber } from './numberKeys';
import './ColumnsDialog.css';

export interface ColumnsDialogProps {
    open: boolean;
    onClose: () => void;
}

/** The rows Word's table always shows; the ones without a column are empty. */
const MIN_ROWS = 3;

const NO_SECTION: ColumnsDraft = {
    textWidth: 0,
    equal: true,
    widths: [0],
    spaces: [],
    gutter: 0,
    separator: false,
};

interface Row {
    width: number;
    /** `undefined` after the last column. */
    space: number | undefined;
}

export const ColumnsDialog: Component<ColumnsDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const [draft, setDraft] = createSignal<ColumnsDraft>(NO_SECTION);
    const [message, setMessage] = createSignal('');
    const [busy, setBusy] = createSignal(false);
    /* An entry refused by the very key or press that also means OK (Enter in
       the field, a click on OK while typing) keeps the dialog open: the
       user has not seen yet that the value went back. */
    let refused = false;
    const newPress = () => (refused = false);
    /** What it opened with: selected sections that differ stay as they are
     *  until the user changes something. */
    let opened = NO_SECTION;

    /* The section under the caret as the dialog opens; later selection
       events must not take the user's draft away. */
    createEffect(
        on(
            () => props.open,
            (open) => {
                const geometry = state.sectionGeometry();
                if (!open || !geometry) return;
                opened = sectionColumns(geometry);
                setDraft(opened);
                setMessage('');
                newPress();
            },
        ),
    );

    const rtl = () => state.sectionGeometry()?.direction === 'Rtl';
    const count = () => draft().widths.length;
    const mostColumns = () => maxColumns(draft().textWidth);

    const edit = (next: ColumnsDraft) => {
        setDraft(next);
        setMessage('');
    };
    const refuse = (text: string) => {
        refused = true;
        setMessage(text);
    };

    const onCount = (input: HTMLInputElement) => {
        const n = input.value === '' ? Number.NaN : Number(input.value);
        if (n !== count()) {
            if (Number.isInteger(n) && n >= 1 && n <= mostColumns()) edit(setCount(draft(), n));
            else {
                refuse(t('Enter a number of columns from 1 to {most}.', { most: mostColumns() }));
            }
        }
        showNumber(input, String(count()));
    };

    const rows = (): (Row | undefined)[] =>
        Array.from({ length: Math.max(MIN_ROWS, count()) }, (_, i) => {
            const width = draft().widths[i];
            return width === undefined ? undefined : { width, space: draft().spaces[i] };
        });
    /** Equal columns are edited through the first row. */
    const locked = (index: number) => draft().equal && index > 0;
    const rangeText = (what: 'width' | 'spacing', limits: Limits) =>
        t(
            what === 'width'
                ? 'Enter the column width from {min} to {max}'
                : 'Enter the column spacing from {min} to {max}',
            { min: measureLabel(limits.min, 'in'), max: measureLabel(limits.max, 'in') },
        );
    /** Why a field is closed, or what an open one takes. */
    const fieldTitle = (what: 'width' | 'spacing', index: number, limits: Limits) => {
        if (index >= count()) return undefined;
        if (locked(index)) return t('Equal column width is on: change the first column');
        if (what === 'width' && count() < 2) return t('One column fills the text area');
        if (what === 'spacing' && index === count() - 1) {
            return t('Nothing follows the last column');
        }
        return rangeText(what, limits);
    };

    const apply = async () => {
        if (refused || busy()) return;
        if (draft() === opened) {
            props.onClose();
            return;
        }
        const { count: columns, gutterPt, options } = columnsCommand(draft());
        setBusy(true);
        try {
            const evt = await cmd.setColumnsAtCaret(columns, gutterPt, options);
            if (evt.type === 'ERROR') setMessage(refusalText(evt));
            else props.onClose();
        } catch {
            setMessage(restarted());
        } finally {
            setBusy(false);
        }
    };

    return (
        <Dialog
            open={props.open}
            title={t('Columns')}
            onClose={props.onClose}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={busy()}
                        data-nge-command="SET_COLUMNS"
                        onPointerDown={newPress}
                        onKeyDown={newPress}
                    >
                        {t('OK')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form nge-columns"
                noValidate
                onKeyDown={newPress}
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                <div>
                    <div class="nge-form__sublabel" id={`${id}-presets`}>
                        {t('Presets')}
                    </div>
                    <div
                        class="nge-columns__presets"
                        role="group"
                        aria-labelledby={`${id}-presets`}
                    >
                        <For each={COLUMN_PRESETS}>
                            {(p) => {
                                const chosen = () => presetOf(draft(), rtl()) === p.id;
                                const fits = () => presetFits(draft().textWidth, p.count);
                                return (
                                    <button
                                        type="button"
                                        class="nge-columns__preset"
                                        aria-pressed={chosen()}
                                        disabled={!fits()}
                                        title={
                                            fits()
                                                ? undefined
                                                : t(
                                                      'The text area is too narrow for {n} columns',
                                                      { n: p.count },
                                                  )
                                        }
                                        onClick={() =>
                                            edit(applyPreset(draft(), p.id, { rtl: rtl() }))
                                        }
                                    >
                                        <ColumnsIcon columns={p.id} size={36} />
                                        <span>{t(p.label)}</span>
                                    </button>
                                );
                            }}
                        </For>
                    </div>
                </div>

                <div class="nge-columns__count">
                    <label class="nge-form__label" for={`${id}-count`}>
                        {t('Number of columns')}
                    </label>
                    <input
                        id={`${id}-count`}
                        class="nge-form__input"
                        type="number"
                        data-nge-typed=""
                        min={1}
                        max={Math.max(count(), mostColumns())}
                        step={1}
                        value={count()}
                        title={t('Enter the number of columns from 1 to {most}', {
                            most: mostColumns(),
                        })}
                        onChange={(e) => onCount(e.currentTarget)}
                        /* The browser picks where Tab goes BEFORE it reports
                           the change, and one column has no field to edit:
                           commit first, so Tab enters the table. */
                        onKeyDown={(e) => {
                            if (e.key === 'Tab') onCount(e.currentTarget);
                        }}
                    />
                </div>

                <div>
                    <div class="nge-form__sublabel" id={`${id}-table`}>
                        {t('Width and spacing (in)')}
                    </div>
                    <div class="nge-columns__scroll">
                        <table class="nge-columns__table" aria-labelledby={`${id}-table`}>
                            <thead>
                                <tr>
                                    <th scope="col">{t('Column number')}</th>
                                    <th scope="col">{t('Width')}</th>
                                    <th scope="col">{t('Spacing')}</th>
                                </tr>
                            </thead>
                            <tbody>
                                {/* `Index`: a row keeps its inputs, and so the
                                    focus, while its numbers change. */}
                                <Index each={rows()}>
                                    {(row, i) => (
                                        <tr>
                                            <th scope="row">{i + 1}</th>
                                            <td>
                                                <MeasureField
                                                    label={t('Width of column {n}', { n: i + 1 })}
                                                    title={fieldTitle('width', i, widthLimits(draft()))}
                                                    value={row()?.width}
                                                    unit="in"
                                                    {...widthLimits(draft())}
                                                    disabled={locked(i) || count() < 2}
                                                    onCommit={(pt) =>
                                                        edit(setWidth(draft(), i, pt))
                                                    }
                                                    onReject={() =>
                                                        refuse(
                                                            `${rangeText('width', widthLimits(draft()))}.`,
                                                        )
                                                    }
                                                />
                                            </td>
                                            <td>
                                                <MeasureField
                                                    label={t('Spacing after column {n}', {
                                                        n: i + 1,
                                                    })}
                                                    title={fieldTitle('spacing', i, spaceLimits(draft()))}
                                                    value={row()?.space}
                                                    unit="in"
                                                    {...spaceLimits(draft())}
                                                    disabled={locked(i)}
                                                    onCommit={(pt) =>
                                                        edit(setSpace(draft(), i, pt))
                                                    }
                                                    onReject={() =>
                                                        refuse(
                                                            `${rangeText('spacing', spaceLimits(draft()))}.`,
                                                        )
                                                    }
                                                />
                                            </td>
                                        </tr>
                                    )}
                                </Index>
                            </tbody>
                        </table>
                    </div>
                </div>

                <div class="nge-columns__checks">
                    <label class="nge-columns__check">
                        <input
                            type="checkbox"
                            checked={draft().equal}
                            disabled={count() < 2}
                            onChange={(e) => edit(setEqual(draft(), e.currentTarget.checked))}
                        />
                        <span>{t('Equal column width')}</span>
                    </label>
                    <label class="nge-columns__check">
                        <input
                            type="checkbox"
                            checked={draft().separator}
                            onChange={(e) => edit(setSeparator(draft(), e.currentTarget.checked))}
                        />
                        <span>{t('Line between')}</span>
                    </label>
                </div>

                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};
