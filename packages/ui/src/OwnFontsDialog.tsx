/**
 * OwnFontsDialog — issue #1307: font files of the user's own (a brand kit), for
 * every document opened in this browser. Opened by "Add a font…" at the end of
 * the font list. The files stay on this computer (`@nge/core` `ownFonts.ts`).
 * Issue #907 - and the way to the fonts of this computer, while the browser can
 * be asked for them.
 */
import { createSignal, For, Show, type Component } from 'solid-js';
import { useFontRegistry, type AddedFont } from '@nge/core';
import { Dialog } from './Dialog';
import { t } from './language';
import { addedLine, ownFamilies, problemLines } from './ownFontWords';
import './OwnFontsDialog.css';

export interface OwnFontsDialogProps {
    open: boolean;
    onClose: () => void;
}

export const OwnFontsDialog: Component<OwnFontsDialogProps> = (props) => {
    const registry = useFontRegistry();
    const [added, setAdded] = createSignal<AddedFont[]>([]);
    const [busy, setBusy] = createSignal(false);
    let input: HTMLInputElement | undefined;
    let choose: HTMLButtonElement | undefined;

    const add = async (files: File[]) => {
        if (files.length === 0 || busy()) return;
        setBusy(true);
        setAdded([]);
        setAdded(await registry.own.add(files));
        setBusy(false);
    };
    const remove = async (family: string) => {
        setAdded([]);
        await registry.own.remove(family);
        /* The button that had the focus is gone. */
        choose?.focus();
    };
    const close = () => {
        setAdded([]);
        props.onClose();
    };

    return (
        <Dialog
            open={props.open}
            title={t('Your fonts')}
            description={t(
                'Fonts you add are kept in this browser, on this computer. They are not sent ' +
                    'anywhere and not put into the documents you save.',
            )}
            onClose={close}
            footer={
                <button class="nge-btn nge-btn--primary" type="button" onClick={close}>
                    {t('Close')}
                </button>
            }
        >
            <button
                ref={choose}
                class="nge-btn"
                type="button"
                autofocus
                aria-disabled={busy()}
                onClick={() => input?.click()}
            >
                {t('Add font files…')}
            </button>
            <input
                ref={input}
                type="file"
                accept=".ttf,.otf"
                multiple
                hidden
                aria-label={t('Font files')}
                onChange={(e) => {
                    const files = [...(e.currentTarget.files ?? [])];
                    /* The same file again is a change too. */
                    e.currentTarget.value = '';
                    void add(files);
                }}
            />
            <Show when={registry.computer.askable()}>
                <button
                    class="nge-btn nge-own-fonts__computer"
                    type="button"
                    onClick={() => void registry.computer.use().then(() => choose?.focus())}
                >
                    {t("Use this computer's fonts")}
                </button>
            </Show>
            <p class="nge-own-fonts__message" role="status">
                {busy() ? t('Adding…') : addedLine(added())}
            </p>
            <Show when={problemLines(added()).length > 0}>
                <ul class="nge-own-fonts__problems" role="alert">
                    <For each={problemLines(added())}>{(line) => <li dir="auto">{line}</li>}</For>
                </ul>
            </Show>
            <Show
                when={registry.own.faces().length > 0}
                fallback={<p class="nge-own-fonts__message">{t('No fonts added yet.')}</p>}
            >
                <ul class="nge-own-fonts__list" aria-label={t('Added fonts')}>
                    <For each={ownFamilies(registry.own.faces())}>
                        {({ family, styles }) => (
                            <li class="nge-own-fonts__row">
                                <span class="nge-own-fonts__name" dir="auto">
                                    {family}
                                </span>
                                <span class="nge-own-fonts__styles">{styles}</span>
                                <button
                                    class="nge-btn"
                                    type="button"
                                    aria-label={t('Remove {name}', { name: family })}
                                    onClick={() => void remove(family)}
                                >
                                    {t('Remove')}
                                </button>
                            </li>
                        )}
                    </For>
                </ul>
            </Show>
        </Dialog>
    );
};
