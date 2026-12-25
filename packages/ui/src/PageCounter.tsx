/**
 * PageCounter - "Page 3 of 12" in the status bar, and the box behind it that
 * goes to a page (issue #850).
 *
 * The counter shows the page the user is looking at (the host knows it:
 * `pageInView`; without it, the caret's page). While the engine has laid out
 * only part of a long document the total reads "14+": there are at least that
 * many pages, and the number must not pass for the real one.
 *
 * The box: Enter puts the caret on the page's first line and shows the page
 * from its top (`cmd.goToPage`, also for a page not laid out yet); a number
 * that is no page is refused in words, under the box, and moves nothing. The
 * text in the box is the user's: it is filled in once, when the box opens, and
 * no engine reply writes to it. Escape and a press outside close the box.
 *
 * The page is counted from the start of the document, as Word's own status
 * bar does, whatever number a section prints on it.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    onCleanup,
    Show,
    untrack,
    type Accessor,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState, documentPages } from '@nge/core';
import { createDraftInput } from './createDraftInput';
import { focusEditorInput } from './focus';
import { t } from './language';
import { noSuchPage, parsePageInput } from './pageInput';
import './PageCounter.css';

export interface PageCounterProps {
    /** The page the user is looking at, 1-based. Default: the caret's. */
    pageInView?: Accessor<number | undefined> | undefined;
}

/** Going to a page takes this long before the box says that it is on its
 *  way (a far page of a long document has to be laid out first). */
const SLOW_MS = 300;

export const PageCounter: Component<PageCounterProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const [open, setOpen] = createSignal(false);
    const [refusal, setRefusal] = createSignal<string | undefined>(undefined);
    /* A page the ENGINE did not find. Kept as the number, not as a sentence:
     * the page count that belongs in the sentence arrives just after. */
    const [missing, setMissing] = createSignal<number | undefined>(undefined);
    const [slowPage, setSlowPage] = createSignal<number | undefined>(undefined);
    const ids = { input: createUniqueId(), message: createUniqueId() };
    let root: HTMLDivElement | undefined;
    let button: HTMLButtonElement | undefined;
    let input: HTMLInputElement | undefined;
    let openedFrom: Element | null = null;

    const page = () => {
        const count = documentPages(state.pageCount());
        const now = props.pageInView?.() ?? state.caretPage();
        if (count === undefined || now === undefined) return undefined;
        return { now: Math.min(now, count.laid), count };
    };

    const close = (focus: 'document' | 'back' | 'leave') => {
        if (!open()) return;
        setOpen(false);
        if (focus === 'leave') return;
        /* Opened from the keyboard, Escape goes back to the button. */
        if (focus === 'back' && openedFrom === button) button?.focus();
        else focusEditorInput();
    };

    const forget = () => {
        setRefusal(undefined);
        setMissing(undefined);
    };

    const toggle = () => {
        if (open()) {
            close('back');
            return;
        }
        openedFrom = document.activeElement;
        forget();
        setOpen(true);
    };

    /* After the render that mounted the box: fill it in, once. `untrack`: the
     * page in view changes under an open box, the text in it is the user's. */
    createEffect(() => {
        if (!open()) return;
        if (input) {
            input.value = String(untrack(page)?.now ?? '');
            input.focus();
            input.select();
        }
        const onPointerDown = (e: PointerEvent) => {
            if (e.target instanceof Node && root?.contains(e.target)) return;
            close('leave');
        };
        document.addEventListener('pointerdown', onPointerDown, true);
        onCleanup(() => document.removeEventListener('pointerdown', onPointerDown, true));
    });

    const goTo = async (raw: string): Promise<boolean> => {
        forget();
        const wanted = parsePageInput(raw, documentPages(state.pageCount()));
        if ('refusal' in wanted) {
            setRefusal(wanted.refusal);
            return false;
        }
        const slow = setTimeout(() => setSlowPage(wanted.page), SLOW_MS);
        try {
            const evt = await cmd.goToPage(wanted.page);
            if (evt.type !== 'ERROR') return true;
            if (evt.kind === 'OutOfRange') setMissing(wanted.page);
            else setRefusal(t('That page could not be opened. Try again.'));
        } catch {
            setRefusal(
                t('That page could not be opened because the editor restarted. Try again.'),
            );
        } finally {
            clearTimeout(slow);
            setSlowPage(undefined);
        }
        return false;
    };

    let arrived = false;
    const draft = createDraftInput(async (raw) => {
        arrived = await goTo(raw);
    });

    const submit = async () => {
        if (!input) return;
        arrived = false;
        await draft.commit(input.value);
        /* The user who typed on meanwhile keeps the box. */
        if (arrived && !draft.editing()) close('document');
        else if (open() && !draft.editing()) input.select();
    };

    const message = () => {
        const going = slowPage();
        if (going !== undefined) return t('Going to page {page}…', { page: going });
        const none = missing();
        return none === undefined ? refusal() : noSuchPage(none, documentPages(state.pageCount()));
    };

    return (
        <Show when={page()}>
            {(at) => (
                <div class="nge-page-counter" aria-live="off" ref={root}>
                    <button
                        ref={button}
                        class="nge-page-counter__button"
                        type="button"
                        aria-haspopup="dialog"
                        aria-expanded={open()}
                        aria-label={t(
                            at().count.complete
                                ? 'Page {page} of {count}. Go to page'
                                : 'Page {page} of at least {count}. Go to page',
                            { page: at().now, count: at().count.laid },
                        )}
                        title={t('Go to page')}
                        onClick={toggle}
                    >
                        {t('Page {page} of {count}', {
                            page: at().now,
                            count: `${at().count.laid}${at().count.complete ? '' : '+'}`,
                        })}
                    </button>
                    <Show when={open()}>
                        <div
                            class="nge-page-box"
                            role="dialog"
                            aria-label={t('Go to page')}
                            onKeyDown={(e) => {
                                if (e.key !== 'Escape') return;
                                e.preventDefault();
                                e.stopPropagation();
                                close('back');
                            }}
                        >
                            <form
                                class="nge-page-box__row"
                                onSubmit={(e) => {
                                    e.preventDefault();
                                    void submit();
                                }}
                            >
                                <label class="nge-page-box__label" for={ids.input}>
                                    {t('Page')}
                                </label>
                                <input
                                    ref={input}
                                    id={ids.input}
                                    class="nge-page-box__input"
                                    type="text"
                                    inputmode="numeric"
                                    autocomplete="off"
                                    maxLength={12}
                                    aria-describedby={ids.message}
                                    aria-invalid={message() !== undefined && slowPage() === undefined}
                                    onInput={() => {
                                        draft.typed();
                                        forget();
                                    }}
                                />
                                <span class="nge-page-box__total">
                                    {t('of {count}', {
                                        count: `${at().count.laid}${at().count.complete ? '' : '+'}`,
                                    })}
                                </span>
                                <button class="nge-btn" type="submit">
                                    {t('Go')}
                                </button>
                            </form>
                            <p
                                class="nge-page-box__message"
                                id={ids.message}
                                role="alert"
                                data-empty={message() === undefined}
                            >
                                {message()}
                            </p>
                        </div>
                    </Show>
                </div>
            )}
        </Show>
    );
};
