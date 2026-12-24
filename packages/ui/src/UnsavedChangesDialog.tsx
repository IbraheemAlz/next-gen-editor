/**
 * UnsavedChangesDialog - issue #399: Save / Don't save / Cancel, asked before
 * File > New, Close or Open replaces a document that holds unsaved changes
 * (the decision and the wording are `leaveDocument.ts`).
 *
 * `Save` is the default (it has the focus, so Enter saves); Escape, × and a
 * click beside the box are Cancel. A save that fails is said in the box and
 * leaves the document where it is; when another place may take it (a full disk,
 * a file the browser may not change, issue #895), the box offers that too. The
 * keyboard is then in the box again: a disabled button loses the focus.
 */
import { createEffect, on, Show, type Component } from 'solid-js';
import { Dialog } from './Dialog';
import { t } from './language';
import { LEAVE_TITLE, leaveQuestion, type LeaveReason } from './leaveDocument';
import './UnsavedChangesDialog.css';

export interface UnsavedChangesDialogProps {
    /** What is about to replace the document; `undefined` keeps it closed. */
    reason: LeaveReason | undefined;
    documentName?: string | undefined;
    /** Whether the client KNOWS that something is unsaved. */
    known: boolean;
    /** A save the box asked for is under way. */
    saving: boolean;
    /** Why that save did not work. */
    error?: string | undefined;
    onSave: () => void;
    /** Choose another place, when that may help. */
    onSaveAs?: (() => void) | undefined;
    onDiscard: () => void;
    onCancel: () => void;
}

export const UnsavedChangesDialog: Component<UnsavedChangesDialogProps> = (props) => {
    let saveButton: HTMLButtonElement | undefined;
    /* Greyed out during the save, it lost the focus, or did not get it: a box
       that comes back meanwhile puts it on its ×. A question the save asked may
       have it by now. */
    createEffect(
        on(
            () => props.saving,
            (saving, was) => {
                const box = document.activeElement?.closest('[role="dialog"]');
                const elsewhere = box?.contains(saveButton ?? null) === false;
                if (was && !saving && !elsewhere && props.reason !== undefined) {
                    saveButton?.focus();
                }
            },
        ),
    );
    return (
        <Dialog
            open={props.reason !== undefined}
            title={t(LEAVE_TITLE)}
            onClose={props.onCancel}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={props.onCancel}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn"
                        type="button"
                        disabled={props.saving}
                        onClick={props.onDiscard}
                    >
                        {t('Don’t save')}
                    </button>
                    <Show when={props.onSaveAs}>
                        <button
                            class="nge-btn"
                            type="button"
                            disabled={props.saving}
                            onClick={() => props.onSaveAs?.()}
                        >
                            {t('Save as…')}
                        </button>
                    </Show>
                    <button
                        ref={saveButton}
                        class="nge-btn nge-btn--primary"
                        type="button"
                        autofocus
                        disabled={props.saving}
                        onClick={props.onSave}
                    >
                        {t(props.saving ? 'Saving…' : 'Save')}
                    </button>
                </>
            }
        >
            <Show when={props.reason}>
                {(reason) => (
                    <p class="nge-unsaved__text">
                        {leaveQuestion(reason(), props.documentName, props.known)}
                    </p>
                )}
            </Show>
            <Show when={props.error}>
                <p class="nge-unsaved__error" role="alert">
                    {props.error}
                </p>
            </Show>
        </Dialog>
    );
};
