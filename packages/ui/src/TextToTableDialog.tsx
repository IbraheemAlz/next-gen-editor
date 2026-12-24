/**
 * TextToTableDialog — Word's "Convert Text to Table" (issue #920): what
 * separates the fields of the selected text, and how many columns they make.
 * Its opener names the gated command (`protectionGate`).
 */
import { createEffect, createMemo, createSignal, createUniqueId, on, type Component } from 'solid-js';
import { createEditorCommands, type TextFieldsReport } from '@nge/core';
import { ConvertDialog, noCharacter } from './ConvertDialog';
import { columnsFor, firstSeparator, rowsFor } from './convertTableModel';
import { t } from './language';
import { readFields, SeparatorSelect } from './SeparatorSelect';
import { separatorOf, type SeparatorKind } from './sortForm';
import { LIMITS, typedSize } from './tableSizeModel';

export interface TextToTableDialogProps {
    /** The fields of the selected text, read when the dialog was opened;
     *  `undefined` = closed. */
    fields: TextFieldsReport | undefined;
    onClose: () => void;
}

export const TextToTableDialog: Component<TextToTableDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const id = createUniqueId();
    const [fields, setFields] = createSignal<TextFieldsReport>({ paragraphs: 1, tabs: 1, commas: 1 });
    const [kind, setKind] = createSignal<SeparatorKind>('TAB');
    const [other, setOther] = createSignal('');
    const [columns, setColumns] = createSignal('');

    const separate = (by: SeparatorKind) => {
        setKind(by);
        setColumns(String(columnsFor(fields(), by)));
    };
    const separateAt = async (text: string) => {
        setOther(text);
        const read = await readFields(cmd, text);
        if (!read || other() !== text) return;
        setFields(read);
        separate('OTHER');
    };
    createEffect(
        on(
            () => props.fields,
            (read) => {
                if (!read) return;
                setFields(read);
                setOther('');
                separate(firstSeparator(read));
            },
        ),
    );

    const size = createMemo(() => typedSize(columns(), '1'));
    const rows = () => {
        const s = size();
        return 'refusal' in s ? undefined : rowsFor(fields(), kind(), s.cols);
    };
    const apply = () => {
        const [s, by] = [size(), separatorOf(kind(), other())];
        if ('refusal' in s) return s.refusal;
        return by ? cmd.convertTextToTable(by, s.cols) : noCharacter();
    };

    return (
        <ConvertDialog
            open={props.fields !== undefined}
            title={t('Convert Text to Table')}
            data-nge-command="CONVERT_TEXT_TO_TABLE"
            onClose={props.onClose}
            apply={apply}
            input={() => [kind(), other(), columns()]}
        >
            <SeparatorSelect
                label={t('Separate text at')}
                kinds={['PARAGRAPH', 'TAB', 'COMMA', 'OTHER']}
                kind={kind()}
                other={other()}
                onKind={separate}
                onOther={(text) => void separateAt(text)}
            />
            <div class="nge-options__grid">
                <label class="nge-form__label" for={`${id}-columns`}>
                    {t('Number of columns')}
                </label>
                <input
                    id={`${id}-columns`}
                    class="nge-form__input"
                    type="number"
                    min={1}
                    max={LIMITS.cols}
                    step={1}
                    value={columns()}
                    onInput={(e) => setColumns(e.currentTarget.value)}
                />
                <span class="nge-form__label">{t('Number of rows')}</span>
                <output for={`${id}-columns`}>{rows() ?? t('as needed')}</output>
            </div>
        </ConvertDialog>
    );
};
