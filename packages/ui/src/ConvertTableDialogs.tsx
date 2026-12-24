/**
 * ConvertTableDialogs — Word's "Convert Text to Table" and "Convert Table to
 * Text" (issue #920): what separates the fields, and how many columns they
 * make. What is converted is the engine's selection; a refusal is said here.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    on,
    type Component,
    type JSX,
} from 'solid-js';
import { createEditorCommands, type Event, type TextFieldsReport } from '@nge/core';
import { columnsFor, firstSeparator, rowsFor } from './convertTableModel';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { readFields, SeparatorSelect } from './SeparatorSelect';
import { separatorOf, type SeparatorKind } from './sortForm';
import { LIMITS, typedSize } from './tableSizeModel';
import './OptionsForm.css';

const NO_CHARACTER = 'Type the character to separate the text with.';

/** A dialog whose OK sends one command and shows why it was refused. */
const ConvertDialog: Component<{
    open: boolean;
    title: string;
    command: 'CONVERT_TEXT_TO_TABLE' | 'CONVERT_TABLE_TO_TEXT';
    onClose: () => void;
    /** The reply, or what is missing in the form. */
    apply: () => Promise<Event> | string;
    /** Changes with everything the user sets: an old message goes. */
    input: () => unknown;
    children: JSX.Element;
}> = (props) => {
    const id = createUniqueId();
    const [message, setMessage] = createSignal('');
    createEffect(on([() => props.open, () => props.input()], () => setMessage('')));

    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const apply = async () => {
        const evt = await props.apply();
        if (typeof evt === 'string') setMessage(evt);
        else if (evt.type === 'ERROR') setMessage(refusalText(evt));
        else close();
    };
    return (
        <Dialog
            open={props.open}
            title={props.title}
            onClose={close}
            size="sm"
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        Cancel
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={id}
                        data-nge-command={props.command}
                    >
                        OK
                    </button>
                </>
            }
        >
            <form
                id={id}
                class="nge-form"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void apply();
                }}
            >
                {props.children}
                <p class="nge-form__message" role="alert">
                    <bdi>{message()}</bdi>
                </p>
            </form>
        </Dialog>
    );
};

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
        return by ? cmd.convertTextToTable(by, s.cols) : NO_CHARACTER;
    };

    return (
        <ConvertDialog
            open={props.fields !== undefined}
            title="Convert Text to Table"
            command="CONVERT_TEXT_TO_TABLE"
            onClose={props.onClose}
            apply={apply}
            input={() => [kind(), other(), columns()]}
        >
            <SeparatorSelect
                label="Separate text at"
                kinds={['PARAGRAPH', 'TAB', 'COMMA', 'OTHER']}
                kind={kind()}
                other={other()}
                onKind={separate}
                onOther={(text) => void separateAt(text)}
            />
            <div class="nge-options__grid">
                <label class="nge-form__label" for={`${id}-columns`}>
                    Number of columns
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
                <span class="nge-form__label">Number of rows</span>
                <output for={`${id}-columns`}>{rows() ?? 'as needed'}</output>
            </div>
        </ConvertDialog>
    );
};

export const TableToTextDialog: Component<{ open: boolean; onClose: () => void }> = (props) => {
    const cmd = createEditorCommands();
    const [kind, setKind] = createSignal<SeparatorKind>('TAB');
    const [other, setOther] = createSignal('');
    const apply = () => {
        const by = separatorOf(kind(), other());
        return by ? cmd.convertTableToText(by) : NO_CHARACTER;
    };
    return (
        <ConvertDialog
            open={props.open}
            title="Convert Table to Text"
            command="CONVERT_TABLE_TO_TEXT"
            onClose={props.onClose}
            apply={apply}
            input={() => [kind(), other()]}
        >
            <SeparatorSelect
                label="Separate text with"
                kinds={['TAB', 'COMMA', 'PARAGRAPH', 'OTHER']}
                kind={kind()}
                other={other()}
                onKind={setKind}
                onOther={setOther}
            />
        </ConvertDialog>
    );
};
