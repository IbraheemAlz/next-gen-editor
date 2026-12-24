/**
 * CrossReferenceDialog — Word's Insert Cross-reference (issue #866): a field
 * that repeats a heading, a numbered item, a caption, a note or a bookmark,
 * or says where it stands. F9 brings the references up to date.
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    For,
    on,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    type OutlineBookmark,
    type ReferenceContent,
    type ReferenceTarget,
} from '@nge/core';
import { choices, contents, referenceTypes, typeName } from './crossReferenceModel';
import { Dialog } from './Dialog';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
import { oneAtATime } from './oneAtATime';
import { protectionGate } from './protectionGate';
import './References.css';

export interface CrossReferenceDialogProps {
    open: boolean;
    onClose: () => void;
}

export const CrossReferenceDialog: Component<CrossReferenceDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    const gate = protectionGate(state, 'insertReference');
    const [targets, setTargets] = createSignal<ReferenceTarget[]>([]);
    const [bookmarks, setBookmarks] = createSignal<OutlineBookmark[]>([]);
    /* The type, what to repeat and the link stay as they were chosen last. */
    const [type, setType] = createSignal('Heading');
    const [content, setContent] = createSignal<ReferenceContent>('Text');
    const [link, setLink] = createSignal(true);
    const [index, setIndex] = createSignal(0);
    const [message, setMessage] = createSignal('');

    const offered = createMemo(() => choices(type(), targets(), bookmarks()));
    const chosen = () => offered()[index()];
    const blocked = () => gate.locked() || chosen() === undefined;

    const choose = (next: string) => {
        setType(next);
        setIndex(0);
        setMessage('');
        const offers = contents(next);
        if (!offers.some((o) => o.content === content()) && offers[0])
            setContent(offers[0].content);
    };

    const read = async () => {
        const [found, places] = await Promise.all([
            cmd.getReferenceTargets(),
            cmd.getDocumentOutline(),
        ]);
        setTargets(found.type === 'REFERENCE_TARGETS' ? found.targets : []);
        setBookmarks(places.type === 'DOCUMENT_OUTLINE' ? places.bookmarks : []);
        /* A label of another document's captions. */
        if (!referenceTypes(targets()).some((t) => t.id === type())) choose('Heading');
    };
    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setIndex(0);
                setMessage('');
                void read();
            },
        ),
    );

    const close = () => {
        props.onClose();
        focusEditorInput();
    };

    const insert = oneAtATime(async () => {
        const choice = chosen();
        if (blocked() || choice === undefined) return;
        const evt = await cmd.insertReference(choice.to, content(), link());
        if (evt.type === 'ERROR') {
            setMessage(refusalText(evt));
            return;
        }
        close();
    });

    return (
        <Dialog
            open={props.open}
            title={t('Cross-reference')}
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
                        disabled={blocked()}
                        title={gate.title(t('Insert the reference; F9 updates it'))}
                    >
                        {t('Insert')}
                    </button>
                </>
            }
        >
            <form
                id={`${id}-form`}
                class="nge-form nge-refs"
                noValidate
                onSubmit={(e) => {
                    e.preventDefault();
                    void insert();
                }}
            >
                <label class="nge-refs__field">
                    <span class="nge-form__label">{t('Reference type')}</span>
                    <select
                        class="nge-form__input"
                        autofocus
                        onChange={(e) => choose(e.currentTarget.value)}
                    >
                        <For each={referenceTypes(targets())}>
                            {(kind) => (
                                <option value={kind.id} dir="auto" selected={kind.id === type()}>
                                    {typeName(kind)}
                                </option>
                            )}
                        </For>
                    </select>
                </label>
                <label class="nge-refs__field">
                    <span class="nge-form__label">{t('Insert reference to')}</span>
                    <select
                        class="nge-form__input"
                        onChange={(e) => setContent(e.currentTarget.value as ReferenceContent)}
                    >
                        <For each={contents(type())}>
                            {(o) => (
                                <option value={o.content} selected={o.content === content()}>
                                    {t(o.shown)}
                                </option>
                            )}
                        </For>
                    </select>
                </label>
                <label class="nge-refs__field">
                    <span class="nge-form__label">{t('For which')}</span>
                    <select
                        class="nge-refs__list"
                        size={8}
                        aria-describedby={`${id}-message`}
                        onChange={(e) => setIndex(e.currentTarget.selectedIndex)}
                        onDblClick={() => void insert()}
                        onKeyDown={(e) => {
                            if (e.key !== 'Enter') return;
                            e.preventDefault();
                            void insert();
                        }}
                    >
                        <For each={offered()}>
                            {(c, i) => (
                                <option value={i()} dir="auto" selected={i() === index()}>
                                    {c.shown}
                                </option>
                            )}
                        </For>
                    </select>
                </label>
                <label class="nge-refs__check">
                    <input
                        type="checkbox"
                        checked={link()}
                        onChange={(e) => setLink(e.currentTarget.checked)}
                    />
                    {t('Insert as hyperlink')}
                </label>
                <p class="nge-form__message" id={`${id}-message`} role="status">
                    {message() || (offered().length === 0 ? t('The document has none yet.') : '')}
                </p>
            </form>
        </Dialog>
    );
};
