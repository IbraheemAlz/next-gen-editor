/**
 * TableToTextDialog — Word's "Convert Table to Text" (issue #920): what
 * stands between the cells. Its opener names the gated command
 * (`protectionGate`).
 */
import { createSignal, type Component } from 'solid-js';
import { createEditorCommands } from '@nge/core';
import { ConvertDialog, noCharacter } from './ConvertDialog';
import { t } from './language';
import { SeparatorSelect } from './SeparatorSelect';
import { separatorOf, type SeparatorKind } from './sortForm';

export const TableToTextDialog: Component<{ open: boolean; onClose: () => void }> = (props) => {
    const cmd = createEditorCommands();
    const [kind, setKind] = createSignal<SeparatorKind>('TAB');
    const [other, setOther] = createSignal('');
    const apply = () => {
        const by = separatorOf(kind(), other());
        return by ? cmd.convertTableToText(by) : noCharacter();
    };
    return (
        <ConvertDialog
            open={props.open}
            title={t('Convert Table to Text')}
            data-nge-command="CONVERT_TABLE_TO_TEXT"
            onClose={props.onClose}
            apply={apply}
            input={() => [kind(), other()]}
        >
            <SeparatorSelect
                label={t('Separate text with')}
                kinds={['TAB', 'COMMA', 'PARAGRAPH', 'OTHER']}
                kind={kind()}
                other={other()}
                onKind={setKind}
                onOther={setOther}
            />
        </ConvertDialog>
    );
};
