/**
 * LinkDialog — make a link or change one (issue #846): the text it shows and
 * where it goes, either an address or a heading / bookmark of the document.
 *
 * The engine decides what the dialog is about (`getLinkContext`: the link at
 * the caret, the selected text, or a new link). The boxes are there at once,
 * so keys typed right behind Ctrl+K land in the address; the reply fills only
 * a box the user has not touched.
 */
import { For, Show, createEffect, createMemo, createSignal, on, type Component } from 'solid-js';
import {
    createEditorCommands,
    normalizeLinkAddress,
    shownAddress,
    type DocumentPlace,
    type ErrorKind,
    type LinkAddress,
    type LinkInfo,
    type OutlineBookmark,
    type OutlineHeading,
} from '@nge/core';
import { Dialog } from './Dialog';
import { createAnswer, createQuestion } from './dialogAnswer';
import { saysItself } from './errorOwners';
import { focusEditorInput } from './focus';
import { t } from './language';
import './LinkDialog.css';

export interface LinkDialogProps {
    open: boolean;
    onClose: () => void;
}

type Tab = 'address' | 'place';

/** What the engine can have against a target, in the words of this dialog. */
const NO_TARGET: Partial<Record<ErrorKind, string>> = {
    InvalidArgument: 'This address cannot be used for a link.',
    NoSuchTarget: 'This place is no longer in the document.',
};

const samePlace = (a: DocumentPlace | undefined, b: DocumentPlace): boolean =>
    a !== undefined && JSON.stringify(a) === JSON.stringify(b);

export const LinkDialog: Component<LinkDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const close = (): void => {
        props.onClose();
        focusEditorInput();
    };
    const { problem, say, send } = createAnswer(close);
    const [tab, showTab] = createSignal<Tab>('address');
    const setTab = (id: Tab): void => {
        say('');
        showTab(id);
    };
    const [link, setLink] = createSignal<LinkInfo>();
    /** The edited link's address, as the address box starts with it. */
    const stored = (): string => shownAddress(link()?.address ?? '');
    const [text, setText] = createSignal('');
    const [address, setAddress] = createSignal('');
    /* No one line of text to edit: several paragraphs, a picture. */
    const [textShown, setTextShown] = createSignal(true);
    const [textTouched, setTextTouched] = createSignal(false);
    const [addressTouched, setAddressTouched] = createSignal(false);
    const [place, setPlace] = createSignal<DocumentPlace>();
    const [headings, setHeadings] = createSignal<OutlineHeading[]>([]);
    const [bookmarks, setBookmarks] = createSignal<OutlineBookmark[]>([]);

    const load = async (): Promise<void> => {
        const evt = await cmd.getLinkContext();
        if (!props.open || evt.type !== 'LINK_CONTEXT') return;
        setLink(evt.link);
        setTextShown(evt.text !== undefined);
        if (!textTouched()) setText(evt.text ?? '');
        if (!addressTouched()) setAddress(stored());
    };
    const loadPlaces = async (): Promise<void> => {
        const evt = await cmd.getDocumentOutline();
        if (evt.type !== 'DOCUMENT_OUTLINE') return;
        setHeadings(evt.headings);
        /* Word offers the body's, and never its own hidden ones. */
        setBookmarks(evt.bookmarks.filter((b) => !b.hidden && b.area === undefined));
    };

    createEffect(
        on(
            () => props.open,
            (open) => {
                if (!open) return;
                setTab('address');
                setLink(undefined);
                setText('');
                setAddress('');
                setTextShown(true);
                setTextTouched(false);
                setAddressTouched(false);
                setPlace(undefined);
            },
        ),
    );
    /* What the engine said the dialog is about; Insert waits for it, or a
       quick Enter would take a link's or a selection's text for missing. */
    const loaded = createQuestion(() => props.open, load);
    createQuestion(() => props.open, loadPlaces);

    const typed = createMemo(() => normalizeLinkAddress(address()));
    const ready = createMemo(() => {
        if (tab() === 'place') return place() !== undefined;
        const got = typed();
        return got.ok || !got.empty;
    });

    /** The new target; `undefined` keeps the edited link's address. */
    const target = (): LinkAddress | undefined | 'refused' => {
        if (tab() === 'place') {
            const to = place();
            return to === undefined ? 'refused' : { type: 'PLACE', place: to };
        }
        if (link() !== undefined && address() === stored()) return undefined;
        const got = typed();
        if (got.ok) return got.target;
        say(got.reason);
        return 'refused';
    };

    const submit = (): void => {
        if (!ready()) return;
        void send(async () => {
            await loaded();
            const to = props.open ? target() : 'refused';
            if (to === 'refused') return false;
            let shown = textShown() && textTouched() && text() !== '' ? text() : undefined;
            /* A new link nobody named, and one whose text was emptied, show
               the address as it was typed. */
            if (
                (link() === undefined || textTouched()) &&
                tab() === 'address' &&
                text() === ''
            ) {
                shown = address().trim();
            }
            const evt = await cmd.setLink(to, textShown() ? shown : undefined);
            const why = evt.type === 'ERROR' && evt.kind && NO_TARGET[evt.kind];
            if (!why) return evt;
            saysItself(evt);
            say(t(why));
            return false;
        });
    };

    const Place = (entry: { to: DocumentPlace; label: string; level: number }) => (
        <button
            type="button"
            class="nge-link__place"
            style={{ 'padding-inline-start': `${8 + 14 * (entry.level - 1)}px` }}
            aria-pressed={samePlace(place(), entry.to)}
            onClick={() => setPlace(entry.to)}
            onDblClick={submit}
        >
            {entry.label}
        </button>
    );

    const tabButton = (id: Tab, label: string) => (
        <button
            type="button"
            role="tab"
            id={`nge-link-tab-${id}`}
            class="nge-link__tab"
            aria-selected={tab() === id}
            aria-controls="nge-link-panel"
            tabindex={tab() === id ? 0 : -1}
            onClick={() => setTab(id)}
            onKeyDown={(e) => {
                if (e.key !== 'ArrowLeft' && e.key !== 'ArrowRight') return;
                e.preventDefault();
                const other: Tab = tab() === 'address' ? 'place' : 'address';
                setTab(other);
                document.getElementById(`nge-link-tab-${other}`)?.focus();
            }}
        >
            {label}
        </button>
    );

    return (
        <Dialog
            open={props.open}
            title={t('Link')}
            onClose={close}
            footer={
                <>
                    <Show when={link()}>
                        <button
                            class="nge-btn nge-link__remove"
                            type="button"
                            onClick={() => void send(cmd.removeLink)}
                        >
                            {t('Remove link')}
                        </button>
                    </Show>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn"
                        data-active="true"
                        type="submit"
                        form="nge-link-form"
                        disabled={!ready()}
                    >
                        {t(link() === undefined ? 'Insert' : 'Update')}
                    </button>
                </>
            }
        >
            <form
                id="nge-link-form"
                class="nge-link"
                onSubmit={(e) => {
                    e.preventDefault();
                    submit();
                }}
            >
                <Show when={textShown()}>
                    <label class="nge-link__field">
                        <span>{t('Display text:')}</span>
                        <input
                            class="nge-link__input"
                            type="text"
                            dir="auto"
                            autocomplete="off"
                            value={text()}
                            onInput={(e) => {
                                setTextTouched(true);
                                setText(e.currentTarget.value);
                            }}
                        />
                    </label>
                </Show>
                <div class="nge-link__tabs" role="tablist" aria-label={t('Link to')}>
                    {tabButton('address', t('Enter Link'))}
                    {tabButton('place', t('Headings and Bookmarks'))}
                </div>
                <div
                    id="nge-link-panel"
                    role="tabpanel"
                    aria-labelledby={`nge-link-tab-${tab()}`}
                >
                    <Show
                        when={tab() === 'address'}
                        fallback={
                            <div class="nge-link__places">
                                <details open>
                                    <summary>{t('Headings')}</summary>
                                    <For
                                        each={headings()}
                                        fallback={
                                            <p class="nge-link__none">
                                                {t('The document has no headings.')}
                                            </p>
                                        }
                                    >
                                        {(h) => (
                                            <Place
                                                to={{ type: 'HEADING', path: h.path }}
                                                label={h.number ? `${h.number} ${h.text}` : h.text}
                                                level={h.level}
                                            />
                                        )}
                                    </For>
                                </details>
                                <details open>
                                    <summary>{t('Bookmarks')}</summary>
                                    <For
                                        each={bookmarks()}
                                        fallback={
                                            <p class="nge-link__none">
                                                {t('The document has no bookmarks.')}
                                            </p>
                                        }
                                    >
                                        {(b) => (
                                            <Place
                                                to={{ type: 'BOOKMARK', name: b.name }}
                                                label={b.name}
                                                level={1}
                                            />
                                        )}
                                    </For>
                                </details>
                            </div>
                        }
                    >
                        <input
                            class="nge-link__input"
                            type="text"
                            dir="ltr"
                            autofocus
                            autocomplete="off"
                            spellcheck={false}
                            aria-label={t('Address')}
                            aria-invalid={problem() !== ''}
                            placeholder={t('Paste or type a link')}
                            value={address()}
                            onInput={(e) => {
                                setAddressTouched(true);
                                say('');
                                setAddress(e.currentTarget.value);
                            }}
                        />
                    </Show>
                </div>
                <p class="nge-link__refusal" role="alert">
                    {problem()}
                </p>
            </form>
        </Dialog>
    );
};
