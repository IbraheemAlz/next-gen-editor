/**
 * StylesDropdown — paragraph styles picker.
 *
 * **Sprint 12 (#11)** — wired through the real engine path. Each
 * entry dispatches `Command::ApplyStyle { style_id }`; the engine
 * sets `Paragraph.style_id`, folds the `<w:style>` cascade into the
 * resolved props, and preserves direct overrides via the shadow
 * approach.
 *
 * **Issue #658** — the list is the DOCUMENT's: `cmd.getStyleGallery()`
 * (`Event::StyleGallery`, mirrored by `createEditorState().styleGallery()`)
 * answers the paragraph styles Word's gallery would show — quick styles
 * (`w:qFormat`) first by `w:uiPriority`, hidden ones left out, names in
 * Word's spelling (`Heading 1`, a custom `Quote`, a localized
 * `Überschrift 1`), plus the latent built-ins the document does not define
 * — and the menu only renders it (`styleMenuModel.ts`): the Quick Styles,
 * then "More styles". Each row previews its name in the style's size /
 * weight / slant / colour. The list is asked for when the menu opens, when
 * a document arrives (the shared signal is cleared), when the caret's
 * style is one the list does not name yet, and after a style edit.
 * Character styles cannot be applied yet (#801), so none are listed.
 *
 * **Issue #29** — the active indicator is a truthful engine
 * read-back: it derives from `state.paragraphStyleId()` (the caret
 * paragraph's `<w:pStyle>`, carried on every SELECTION_CHANGED),
 * the default paragraph style when the paragraph names none. A click
 * still sets a brief optimistic echo for snappy UX, but the next
 * engine read-back always wins — the echo is cleared as soon as
 * `paragraphStyleId` updates (or immediately if the engine refuses
 * the apply with `Event::Error`).
 *
 * **Issue #21** — each row of a style the document defines carries a
 * hover/focus-revealed ✎ edit button that opens `StyleEditDialog` for
 * that id instead of applying it; the dialog dispatches
 * `Command::ModifyStyle` to mutate the style DEFINITION (the engine
 * re-cascades every dependent paragraph and regenerates styles.xml on
 * save). A latent built-in has no definition to edit until applying
 * it materializes one (#785).
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    Index,
    on,
    Show,
    type Accessor,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    styleShortcutLabel,
    type ParagraphStyleId,
    type StyleGalleryEntry,
} from '@nge/core';
import { createMenu } from './createMenu';
import { protectionGate } from './protectionGate';
import { StyleEditDialog } from './StyleEditDialog';
import { previewCss, styleMenuModel } from './styleMenuModel';
import './StylesDropdown.css';

export const StylesDropdown: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #682 - the shared menu primitive owns open state, focus,
     * the arrow-key model, Escape / Tab and the outside-press dismissal. */
    const menu = createMenu();
    const moreLabelId = createUniqueId();
    /* #29 — optimistic echo shown between the click and the engine's
     * SELECTION_CHANGED read-back. Never the source of truth. */
    const [optimistic, setOptimistic] = createSignal<ParagraphStyleId | undefined>(
        undefined,
    );
    const [editTarget, setEditTarget] = createSignal<
        { id: ParagraphStyleId; label: string } | undefined
    >(undefined);

    /* Engine read-back wins: any update to the caret paragraph's
     * `<w:pStyle>` (post-apply, caret move, undo, …) clears the echo. */
    createEffect(() => {
        void state.paragraphStyleId();
        setOptimistic(undefined);
    });

    const ready = () => state.selection() !== undefined;
    /* Issue #449 - APPLY_STYLE / MODIFY_STYLE are refused by every
       protection mode, so the whole menu (apply + edit) locks. */
    const gate = protectionGate(state, 'applyStyle', 'modifyStyle');

    const model = createMemo(() =>
        styleMenuModel(state.styleGallery(), optimistic() ?? state.paragraphStyleId()),
    );

    /* Issue #658 — keep the shared list fresh. Each trigger is a boolean
       memo, never the list itself: the reply feeds `styleGallery`, and a
       memo that stays `true` (a reply that still lacks the id) does not
       re-run the effect, so no reply can start another request. */
    const refresh = () => void cmd.getStyleGallery();
    const needsList = createMemo(() => ready() && state.styleGallery() === undefined);
    createEffect(() => {
        if (needsList()) refresh();
    });
    const activeUnlisted = createMemo(() => {
        const id = state.paragraphStyleId();
        const list = state.styleGallery();
        return id !== undefined && list !== undefined && !list.some((e) => e.id === id);
    });
    createEffect(() => {
        if (activeUnlisted()) refresh();
    });
    createEffect(
        on(
            menu.open,
            (open) => {
                if (open) refresh();
            },
            { defer: true },
        ),
    );

    const apply = async (id: ParagraphStyleId) => {
        setOptimistic(id);
        menu.close();
        /* Sprint 12 — real engine path: writes `<w:pStyle>` + folds
         * the style cascade. */
        const evt = await cmd.applyStyle(id);
        if (evt.type === 'ERROR') {
            /* Engine refused — drop the echo so the truthful
             * read-back shows through again. */
            setOptimistic(undefined);
        }
    };

    /* Issue #748 — each heading row names its keyboard shortcut
     * (Ctrl+Alt+1 / 2 / 3; Cmd+Option on a Mac), from the ONE table the
     * shell's key handler reads (`@nge/core` `styleShortcuts`). */
    const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
    const shortcut = (id: ParagraphStyleId) => styleShortcutLabel(id, mac);
    const ariaShortcut = (id: ParagraphStyleId) => {
        const label = styleShortcutLabel(id, false);
        if (!label) return undefined;
        const digit = label.slice(-1);
        return mac ? `Meta+Alt+${digit}` : `Control+Alt+${digit}`;
    };

    /* Rows are keyed by POSITION (`<Index>`): opening the menu re-asks the
       engine, and a reply that changed (a style materialized or renamed
       since) updates the rows in place instead of re-creating them, so the
       item the menu focused on open keeps the focus. */
    const Row = (props: { entry: Accessor<StyleGalleryEntry> }) => (
        <li role="none" class="nge-styles__row">
            <button
                class="nge-styles__item"
                type="button"
                role="menuitemradio"
                aria-checked={model().activeId === props.entry().id}
                aria-keyshortcuts={ariaShortcut(props.entry().id)}
                data-nge-style={props.entry().id}
                title={props.entry().latent ? `${props.entry().name} (Word built-in)` : undefined}
                onClick={() => void apply(props.entry().id)}
            >
                <span class="nge-styles__preview" style={previewCss(props.entry())}>
                    {props.entry().name}
                </span>
                <Show when={shortcut(props.entry().id)}>
                    {(label) => (
                        <span class="nge-styles__shortcut" aria-hidden="true">
                            {label()}
                        </span>
                    )}
                </Show>
            </button>
            <Show when={!props.entry().latent}>
                <button
                    class="nge-styles__edit"
                    type="button"
                    role="menuitem"
                    aria-label={`Edit style ${props.entry().name}`}
                    title={`Edit the "${props.entry().name}" style definition`}
                    onClick={() => {
                        menu.close();
                        setEditTarget({ id: props.entry().id, label: props.entry().name });
                    }}
                >
                    <span aria-hidden="true">✎</span>
                </button>
            </Show>
        </li>
    );

    return (
        <div class="nge-styles">
            <button
                class="nge-btn nge-styles__trigger"
                type="button"
                aria-label="Paragraph style"
                disabled={!ready() || gate.locked()}
                title={gate.title('Paragraph style')}
                {...menu.trigger}
            >
                <span class="nge-styles__label">{model().activeLabel}</span>
                <span class="nge-styles__chevron" aria-hidden="true">▾</span>
            </button>
            <Show when={menu.open()}>
                <ul class="nge-styles__menu" {...menu.list}>
                    <Index each={model().quick}>{(entry) => <Row entry={entry} />}</Index>
                    <Show when={model().more.length > 0}>
                        <li role="separator" class="nge-styles__separator" />
                        <li role="none" class="nge-styles__section">
                            <span id={moreLabelId} class="nge-styles__heading">
                                More styles
                            </span>
                            <ul role="group" class="nge-styles__group" aria-labelledby={moreLabelId}>
                                <Index each={model().more}>
                                    {(entry) => <Row entry={entry} />}
                                </Index>
                            </ul>
                        </li>
                    </Show>
                    <li role="none" class="nge-styles__note">
                        Writes <code>&lt;w:pStyle&gt;</code>; folds the style cascade.
                    </li>
                </ul>
            </Show>
            <Show when={editTarget()}>
                {(t) => (
                    <StyleEditDialog
                        open={true}
                        styleId={t().id}
                        styleLabel={t().label}
                        onClose={() => {
                            setEditTarget(undefined);
                            /* A rename / restyle changes the list. */
                            refresh();
                        }}
                    />
                )}
            </Show>
        </div>
    );
};
