/**
 * NewStyleDialog — Word's "Create a style" (issue #1298): a style with the look
 * of the selected text, which is put into it (`Command::NewStyle`).
 *
 * What the engine says when the dialog opens decides what it begins with: a
 * character style for a part of one paragraph's text, else a paragraph style,
 * and the first free name. What the user has filled in by then stays, and
 * "Create" waits for the answer. "Based on" and the style of the next paragraph
 * go along only when the user picks one.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    For,
    on,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    tEngine,
    type StyleGalleryEntry,
    type StyleKind,
} from '@nge/core';
import { Dialog } from './Dialog';
import { restarted } from './dialogAnswer';
import { refusalText } from './ErrorToast';
import { focusEditorInput } from './focus';
import { t } from './language';
import { proposedName } from './newStyleModel';

export interface NewStyleDialogProps {
    open: boolean;
    /** The names of the styles the text is in. */
    paragraphStyle: string;
    characterStyle: string;
    onClose: () => void;
}

export const NewStyleDialog: Component<NewStyleDialogProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const id = createUniqueId();
    let nameBox: HTMLInputElement | undefined;
    const [name, setName] = createSignal('');
    const [kind, setKind] = createSignal<StyleKind>('Paragraph');
    const [basedOn, setBasedOn] = createSignal('');
    const [next, setNext] = createSignal('');
    const [message, setMessage] = createSignal('');

    const paragraphStyles = () => state.styleGallery() ?? [];
    const characterStyles = () => state.characterStyleGallery() ?? [];
    const parents = () => (kind() === 'Paragraph' ? paragraphStyles() : characterStyles());
    const own = () => (kind() === 'Paragraph' ? props.paragraphStyle : props.characterStyle);
    let chosen = false;
    const choose = (kind: StyleKind) => {
        setKind(kind);
        setBasedOn('');
    };

    let begun: Promise<void> = Promise.resolve();
    const begin = async () => {
        chosen = false;
        choose('Paragraph');
        setName('');
        setNext('');
        setMessage('');
        const evt = await cmd.getStyleGallery();
        if (evt.type !== 'STYLE_GALLERY') return;
        if (evt.part_of_paragraph && !chosen) choose('Character');
        if (name() !== '') return;
        const styles = [...evt.paragraph_styles, ...(evt.character_styles ?? [])];
        setName(proposedName(styles.map((style) => style.name)));
        nameBox?.select();
    };
    createEffect(
        on(
            () => props.open,
            (open) => {
                /* An engine that stops does not answer: the name is typed. */
                if (open) begun = begin().catch(() => undefined);
            },
        ),
    );

    const close = () => {
        props.onClose();
        focusEditorInput();
    };
    const ask = async () => {
        await begun;
        return cmd.newStyle({
            name: name(),
            kind: kind(),
            ...(basedOn() === '' ? {} : { basedOn: basedOn() }),
            ...(next() === '' || kind() === 'Character' ? {} : { next: next() }),
        });
    };
    /* A second click finds the first one's style there. */
    let asked = false;
    const create = async () => {
        if (asked) return;
        asked = true;
        try {
            const evt = await ask();
            if (evt.type !== 'ERROR') {
                close();
                return;
            }
            setMessage(refusalText(evt));
        } catch {
            setMessage(restarted());
        } finally {
            asked = false;
        }
        nameBox?.focus();
    };

    const Styles = (list: { usual: string; styles: readonly StyleGalleryEntry[] }) => (
        <>
            <option value="">{list.usual}</option>
            <For each={list.styles}>
                {(style) => (
                    <option value={style.id} dir="auto">
                        {tEngine(style.name)}
                    </option>
                )}
            </For>
        </>
    );

    return (
        <Dialog
            open={props.open}
            title={t('Create a style')}
            description={t(
                'The new style has the look of the selected text, and the text is put into it.',
            )}
            onClose={close}
            footer={
                <>
                    <button class="nge-btn" type="button" onClick={close}>
                        {t('Cancel')}
                    </button>
                    <button
                        class="nge-btn nge-btn--primary"
                        type="submit"
                        form={`${id}-form`}
                        disabled={name().trim() === ''}
                    >
                        {t('Create')}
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
                    void create();
                }}
            >
                <div class="nge-form__row">
                    <label class="nge-form__label" for={`${id}-name`}>
                        {t('Name')}
                    </label>
                    <input
                        ref={(el) => (nameBox = el)}
                        id={`${id}-name`}
                        class="nge-form__input"
                        type="text"
                        dir="auto"
                        autofocus
                        autocomplete="off"
                        spellcheck={false}
                        value={name()}
                        aria-describedby={`${id}-message`}
                        onInput={(e) => {
                            setName(e.currentTarget.value);
                            setMessage('');
                        }}
                    />
                </div>
                <div class="nge-form__row">
                    <label class="nge-form__label" for={`${id}-kind`}>
                        {t('Style type')}
                    </label>
                    <select
                        id={`${id}-kind`}
                        class="nge-form__select"
                        value={kind()}
                        onChange={(e) => {
                            chosen = true;
                            choose(e.currentTarget.value as StyleKind);
                        }}
                    >
                        <option value="Paragraph">{t('Paragraph: whole paragraphs')}</option>
                        <option value="Character">{t('Character: the selected text')}</option>
                    </select>
                </div>
                <div class="nge-form__row">
                    <label class="nge-form__label" for={`${id}-based-on`}>
                        {t('Based on')}
                    </label>
                    <select
                        id={`${id}-based-on`}
                        class="nge-form__select"
                        value={basedOn()}
                        onChange={(e) => {
                            chosen = true;
                            setBasedOn(e.currentTarget.value);
                        }}
                    >
                        <Styles
                            usual={t("{name} (the text's style)", { name: tEngine(own()) })}
                            styles={parents()}
                        />
                    </select>
                </div>
                <Show when={kind() === 'Paragraph'}>
                    <div class="nge-form__row">
                        <label class="nge-form__label" for={`${id}-next`}>
                            {t('Next paragraph')}
                        </label>
                        <select
                            id={`${id}-next`}
                            class="nge-form__select"
                            value={next()}
                            onChange={(e) => setNext(e.currentTarget.value)}
                        >
                            <Styles usual={t('The same style')} styles={paragraphStyles()} />
                        </select>
                    </div>
                </Show>
                <p class="nge-form__message" id={`${id}-message`} role="alert">
                    {message()}
                </p>
            </form>
        </Dialog>
    );
};
