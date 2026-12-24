/**
 * DocumentName — what the document is called and whether it is saved, in the
 * middle of the line above the ribbon (issue #1186). A click opens a box for
 * another name: the next Save uses it (`documentName.ts`). The name takes the
 * room that is left between the tabs and the buttons at the end; too little of
 * it cuts the middle out, and where there is hardly any it is not shown.
 */
import {
    Show,
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    onCleanup,
    onMount,
    type Component,
} from 'solid-js';
import { useEngine } from '@nge/core';
import {
    allowedInName,
    documentNameFor,
    extensionOf,
    nameDirection,
    stemOf,
} from './documentName';
import { focusEditorInput } from './focus';
import { t } from './language';
import { middleCut } from './middleCut';
import './DocumentName.css';

/** Less than this for the name itself shows none, CSS px. */
const LEAST = 56;

/** Around the name and before the word, CSS px (`DocumentName.css`). */
const SPACE = 32;

export const DocumentName: Component = () => {
    const doc = documentNameFor(useEngine());
    const hint = createUniqueId();
    const [draft, setDraft] = createSignal<string>();
    /** A letter was typed that no file name can have. */
    const [refused, setRefused] = createSignal(false);
    const [room, setRoom] = createSignal(0);
    const [measured, setMeasured] = createSignal(0);
    let root!: HTMLDivElement;
    let sample!: HTMLSpanElement;

    const name = () => doc.name() ?? t('Untitled document');
    /* A new page nobody has written on is neither. */
    const word = () =>
        doc.unsaved() ? t('Not saved') : doc.name() === undefined ? undefined : t('Saved');

    /** The name as it fits; the sample has the button's font. */
    const shown = createMemo(() => {
        measured();
        const text = name();
        const width = room() - SPACE;
        const rest = word();
        /* Hardly any room, or none measured yet: then there is no sample either. */
        if (width < LEAST) return undefined;
        const widthOf = (of: string): number => {
            sample.textContent = of;
            return sample.getBoundingClientRect().width;
        };
        const left = width - (rest === undefined ? 0 : widthOf(rest));
        const cut = left < LEAST ? undefined : middleCut(text, (part) => widthOf(part) <= left);
        sample.textContent = '';
        return cut;
    });

    onMount(() => {
        const watch = new ResizeObserver(() => setRoom(root.clientWidth));
        watch.observe(root);
        /* The interface's font may come later than the first name. */
        void document.fonts?.ready.then(() => setMeasured((n) => n + 1));
        onCleanup(() => watch.disconnect());
    });

    const close = (): void => {
        setDraft(undefined);
        setRefused(false);
    };
    const apply = (): void => {
        const typed = draft();
        if (typed === undefined) return;
        close();
        if (typed !== stemOf(doc.name() ?? '')) doc.rename(typed);
    };
    createEffect(() => {
        doc.onCommit(draft() === undefined ? undefined : apply);
    });
    onCleanup(() => doc.onCommit(undefined));

    const onInput = (e: InputEvent & { currentTarget: HTMLInputElement }): void => {
        const box = e.currentTarget;
        const kept = allowedInName(box.value);
        if (kept !== box.value) {
            setRefused(true);
            const caret = (box.selectionStart ?? kept.length) - (box.value.length - kept.length);
            box.value = kept;
            box.setSelectionRange(caret, caret);
        }
        setDraft(kept);
    };
    const onKeyDown = (e: KeyboardEvent): void => {
        if (e.isComposing || (e.key !== 'Enter' && e.key !== 'Escape')) return;
        e.preventDefault();
        e.stopPropagation();
        if (e.key === 'Enter') apply();
        else close();
        focusEditorInput();
    };

    return (
        <div ref={root} class="nge-docname">
            <span ref={sample} class="nge-docname__sample" aria-hidden="true" />
            <Show
                when={draft() !== undefined}
                fallback={
                    <Show when={shown()}>
                        <button
                            class="nge-btn nge-docname__name"
                            type="button"
                            aria-label={t('Name of the document: {name}', { name: name() })}
                            title={`\u2068${name()}\u2069\n${t('Click to give it another name')}`}
                            onClick={() => setDraft(stemOf(doc.name() ?? ''))}
                        >
                            <bdi>{shown()}</bdi>
                        </button>
                        <Show when={word()}>
                            <span class="nge-docname__state">{word()}</span>
                        </Show>
                    </Show>
                }
            >
                <div class="nge-docname__edit" dir={nameDirection(draft() ?? '')}>
                    <input
                        ref={(el) =>
                            queueMicrotask(() => {
                                el.focus();
                                el.select();
                            })
                        }
                        class="nge-docname__box"
                        type="text"
                        maxLength={200}
                        autocomplete="off"
                        spellcheck={false}
                        value={stemOf(doc.name() ?? '')}
                        placeholder={t('Untitled document')}
                        aria-label={t('Name of the document')}
                        aria-describedby={hint}
                        onInput={onInput}
                        onKeyDown={onKeyDown}
                        onBlur={apply}
                    />
                    <span class="nge-docname__extension">{extensionOf(doc.name())}</span>
                    <p
                        id={hint}
                        class="nge-docname__hint"
                        dir="auto"
                        role={refused() ? 'alert' : undefined}
                    >
                        {refused()
                            ? t('A file name cannot contain any of these: {signs}', {
                                  signs: '\\ / : * ? " < > |',
                              })
                            : t('The next Save uses this name.')}
                    </p>
                </div>
            </Show>
        </div>
    );
};
