/**
 * ParagraphDialog — issue #1214: Word's Paragraph dialog for the paragraphs of
 * the selection, wherever they are. The engine answers what they show and what
 * their style alone would make of them (`getParagraphProperties`); OK sends what
 * was changed as one command (`setParagraphProperties`), one undo step.
 *
 * `ParagraphDialogButton` holds it and answers `paragraph-dialog`, the request
 * of its other doors ("Line Spacing Options…").
 */
import { createComputed, createSignal, onCleanup, Show, type Component } from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    onUiRequest,
    requestUi,
    useEngine,
    type ParagraphValues,
} from '@nge/core';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { Icon } from './icons';
import { t } from './language';
import { ParagraphFields } from './ParagraphFields';
import { openForm, patchFrom, styleForm, type ParagraphForm } from './paragraphForm';
import { protectionGate } from './protectionGate';

/** The paragraphs as the engine read them when the dialog was opened. */
export interface ParagraphReport {
    values: ParagraphValues;
    /** What they would show without settings of their own. */
    style: ParagraphValues;
}

const ID = 'nge-paragraph';

export const ParagraphDialog: Component<{
    /** `undefined` = closed. */
    report: ParagraphReport | undefined;
    onClose: () => void;
}> = (props) => {
    const cmd = createEditorCommands();
    const [form, setForm] = createSignal<ParagraphForm>();
    const [error, setError] = createSignal('');
    let opened: ParagraphForm | undefined;
    /** Whether `opened` is the style's. */
    let fromStyle = false;
    let sending = false;

    const show = (start: ParagraphForm | undefined, ofStyle: boolean) => {
        [opened, fromStyle] = [start, ofStyle];
        setForm(start);
        setError('');
    };
    /* Not an effect: the boxes have to be there when the dialog looks for the
       one to focus. */
    createComputed(() => {
        const report = props.report;
        show(report && openForm(report.values), false);
    });

    const apply = async () => {
        const now = form();
        if (!opened || !now || sending) return;
        const answer = patchFrom(opened, now, fromStyle);
        if ('error' in answer) {
            setError(answer.error);
            document.getElementById(`${ID}-${answer.field}`)?.focus();
            return;
        }
        if (!answer.patch) return props.onClose();
        sending = true;
        try {
            const evt = await cmd.setParagraphProperties(answer.patch);
            if (evt.type === 'ERROR') setError(refusalText(evt));
            else props.onClose();
        } catch {
            setError(t('Nothing was changed because the editor restarted. Try again.'));
        } finally {
            sending = false;
        }
    };

    return (
        <Dialog
            open={props.report !== undefined}
            title={t('Paragraph')}
            onClose={props.onClose}
            size="lg"
            footer={
                <>
                    <button
                        class="nge-btn nge-paragraph__reset"
                        type="button"
                        title={t(
                            'Show the settings of the style in all boxes; OK gives the paragraphs these',
                        )}
                        onClick={() => {
                            const [report, now] = [props.report, form()];
                            if (report && now) show(styleForm(report.style, now), true);
                        }}
                    >
                        {t("Use the style's settings")}
                    </button>
                    <button class="nge-btn" type="button" onClick={props.onClose}>
                        {t('Cancel')}
                    </button>
                    <button class="nge-btn nge-btn--primary" type="submit" form={ID}>
                        {t('OK')}
                    </button>
                </>
            }
        >
            <Show when={form()}>
                {(now) => (
                    /* Enter in a box is OK. */
                    <form
                        id={ID}
                        class="nge-form"
                        onSubmit={(e) => {
                            e.preventDefault();
                            void apply();
                        }}
                    >
                        <ParagraphFields
                            id={ID}
                            form={now()}
                            onChange={(change) => {
                                setError('');
                                setForm((f) => f && { ...f, ...change });
                            }}
                        />
                        <p class="nge-form__message" role="alert">
                            {error()}
                        </p>
                    </form>
                )}
            </Show>
        </Dialog>
    );
};

export const ParagraphDialogButton: Component = () => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'setParagraphProperties');
    const [report, setReport] = createSignal<ParagraphReport>();
    const closed = () => state.selection() === undefined || gate.locked();

    const open = async () => {
        if (closed()) return;
        const evt = await cmd.getParagraphProperties();
        if (evt.type === 'PARAGRAPH_PROPERTIES') setReport({ values: evt.values, style: evt.style });
    };
    /* An engine that stops does not answer; the next press asks the new one. */
    onCleanup(onUiRequest(engine, 'paragraph-dialog', () => void open().catch(() => undefined)));

    return (
        <>
            <button
                class="nge-btn"
                type="button"
                aria-haspopup="dialog"
                title={gate.title(
                    t('Paragraph options: alignment, indents, spacing, and where a page may end'),
                )}
                disabled={closed()}
                data-nge-command="SET_PARAGRAPH_PROPERTIES"
                onClick={() => requestUi(engine, 'paragraph-dialog')}
            >
                <Icon name="paragraph" />
                {t('Paragraph options…')}
            </button>
            <ParagraphDialog report={report()} onClose={() => setReport(undefined)} />
        </>
    );
};
