/**
 * FileConflictDialog - issue #1058: the document's file was changed, moved or
 * deleted elsewhere since this window last read or wrote it, and a save asks
 * what to do (`saveFlow.ts` asks, the words are `fileConflict.ts`).
 *
 * The copy is the default (it has the focus, so Enter loses nothing); Escape,
 * × and a click beside the box are Cancel.
 */
import { createMemo, type Component } from 'solid-js';
import { Dialog } from './Dialog';
import { conflictWords, type ConflictAnswer, type FileConflict } from './fileConflict';
import { t } from './language';
import './FileConflictDialog.css';

export interface FileConflictDialogProps {
    /** `undefined` keeps it closed. */
    conflict: FileConflict | undefined;
    onAnswer: (answer: ConflictAnswer) => void;
}

export const FileConflictDialog: Component<FileConflictDialogProps> = (props) => {
    const words = createMemo(() => props.conflict && conflictWords(props.conflict));
    return (
        <Dialog
            open={words() !== undefined}
            title={words()?.title ?? ''}
            onClose={() => props.onAnswer('cancel')}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={() => props.onAnswer('cancel')}>
                        {t('Cancel')}
                    </button>
                    <button class="nge-btn" type="button" onClick={() => props.onAnswer('replace')}>
                        {words()?.replace}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="button"
                        autofocus
                        onClick={() => props.onAnswer('copy')}
                    >
                        {words()?.copy}
                    </button>
                </>
            }
        >
            <p class="nge-file-conflict__text">{words()?.text}</p>
        </Dialog>
    );
};
