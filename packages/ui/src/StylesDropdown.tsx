/**
 * StylesDropdown — the style menu: paragraph and character styles.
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
 *
 * **Issue #801** — the "Character styles" section between the two lists the
 * document's character styles (Emphasis, Strong, Subtle Reference, its own)
 * by the same rules; a row puts the selected text in that style
 * (`cmd.applyCharacterStyle`), or, with only a caret, what is typed next.
 * "Default Paragraph Font" takes it out of every character style. The trigger
 * names the character style of text that is in one, and says which kind of
 * style it names. Text in the character half of a linked paragraph style
 * ("Heading 1" applied to a few words) is in that style.
 *
 * **Issue #29** — the active indicator is a truthful engine
 * read-back: it derives from `state.paragraphStyleId()` (the caret
 * paragraph's `<w:pStyle>`, carried on every SELECTION_CHANGED) and
 * `state.characterStyleId()`, the default paragraph style when the
 * paragraph names none. A click still sets a brief optimistic echo for
 * snappy UX, which lasts until the engine's reply is in: the read-back it
 * carries is the truth (a refusal changed nothing).
 *
 * **Issues #21 / #1299** — each row has a menu of its own (`StyleRow`):
 * the style takes the look of the selected text, or `StyleEditDialog` opens
 * for it. **Issue #1298** — "Create a style" at the end of the list makes one
 * from the selected text (`NewStyleDialog`).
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
    tEngine,
    type Event,
    type ParagraphStyleId,
    type StyleGalleryEntry,
} from '@nge/core';
import { createMenu } from './createMenu';
import { Chevron, Icon } from './icons';
import { t } from './language';
import { NewStyleDialog } from './NewStyleDialog';
import { protectionGate } from './protectionGate';
import { StyleEditDialog } from './StyleEditDialog';
import { StyleRow } from './StyleRow';
import { previewCss, styleMenuModel } from './styleMenuModel';
import './StylesDropdown.css';

/** The styles at the caret, by id. */
interface AtCaret {
    paragraph: string | undefined;
    character: string | undefined;
}

export const StylesDropdown: Component = () => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    /* Issue #682 - the shared menu primitive owns open state, focus,
     * the arrow-key model, Escape / Tab and the outside-press dismissal. */
    const menu = createMenu();
    const moreLabelId = createUniqueId();
    const characterLabelId = createUniqueId();
    /* #29 — optimistic echo shown between the click and the engine's
     * SELECTION_CHANGED read-back. Never the source of truth. */
    const [optimistic, setOptimistic] = createSignal<AtCaret | undefined>(undefined);
    const [editTarget, setEditTarget] = createSignal<
        { entry: StyleGalleryEntry; character: boolean } | undefined
    >(undefined);

    const [creating, setCreating] = createSignal(false);

    const ready = () => state.selection() !== undefined;
    /* Issue #449 - APPLY_STYLE / MODIFY_STYLE are refused by every
       protection mode; a character style is run formatting, which a
       "tracked changes only" document admits. */
    const gate = protectionGate(state, 'applyStyle', 'modifyStyle');
    const characterGate = protectionGate(state, 'applyCharacterStyle');
    const newGate = protectionGate(state, 'newStyle');
    const locked = () => gate.locked() && characterGate.locked();

    const atCaret = (): AtCaret => ({
        paragraph: state.paragraphStyleId(),
        character: state.characterStyleId(),
    });
    const model = createMemo(() => {
        const at = optimistic() ?? atCaret();
        return styleMenuModel(
            state.styleGallery(),
            at.paragraph,
            state.characterStyleGallery(),
            at.character,
        );
    });
    const label = () =>
        t(
            model().activeKind === 'character'
                ? 'Character style: {name}'
                : 'Paragraph style: {name}',
            { name: tEngine(model().activeLabel) },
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
    const outdated = createMemo(() => model().outdated);
    createEffect(() => {
        if (outdated()) refresh();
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

    const applying = async (echo: AtCaret, send: () => Promise<Event>) => {
        setOptimistic(echo);
        menu.close();
        try {
            await send();
        } finally {
            setOptimistic(undefined);
        }
    };
    /* Sprint 12 — real engine path: writes `<w:pStyle>` + folds
     * the style cascade. */
    const apply = (id: ParagraphStyleId) =>
        applying({ ...atCaret(), paragraph: id }, () => cmd.applyStyle(id));
    const applyCharacter = (entry: StyleGalleryEntry) => {
        const id = entry.is_default ? undefined : entry.id;
        return applying({ ...atCaret(), character: id }, () => cmd.applyCharacterStyle(id));
    };

    /* Issue #748 — each heading row names its keyboard shortcut
     * (Ctrl+Alt+1 / 2 / 3; Cmd+Option on a Mac), from the ONE table the
     * shell's key handler reads (`@nge/core` `styleShortcuts`); the key
     * applies a built-in, whatever its id is in this document (#844). */
    const mac = typeof navigator !== 'undefined' && /Mac|iPhone|iPad/.test(navigator.platform);
    const shortcut = (id: ParagraphStyleId | undefined) => id && styleShortcutLabel(id, mac);
    const ariaShortcut = (id: ParagraphStyleId | undefined) => {
        const label = id && styleShortcutLabel(id, false);
        if (!label) return undefined;
        const digit = label.slice(-1);
        return mac ? `Meta+Alt+${digit}` : `Control+Alt+${digit}`;
    };

    const builtInTitle = (entry: StyleGalleryEntry) =>
        entry.latent ? t('{name} (Word built-in)', { name: tEngine(entry.name) }) : '';
    /* Rows are keyed by POSITION (`<Index>`): opening the menu re-asks the
       engine, and a reply that changed (a style materialized or renamed
       since) updates the rows in place instead of re-creating them, so the
       item the menu focused on open keeps the focus. */
    const Row = (props: { entry: Accessor<StyleGalleryEntry> }) => (
        <StyleRow
            menu={menu}
            entry={props.entry()}
            onEdit={() => setEditTarget({ entry: props.entry(), character: false })}
        >
            <button
                class="nge-styles__item"
                type="button"
                role="menuitemradio"
                aria-checked={model().activeId === props.entry().id}
                aria-keyshortcuts={ariaShortcut(props.entry().builtin_id)}
                data-nge-style={props.entry().id}
                disabled={gate.locked()}
                title={gate.title(builtInTitle(props.entry()))}
                onClick={() => void apply(props.entry().id)}
            >
                <span class="nge-styles__preview" style={previewCss(props.entry())}>
                    {tEngine(props.entry().name)}
                </span>
                <Show when={shortcut(props.entry().builtin_id)}>
                    {(label) => (
                        <span class="nge-styles__shortcut" aria-hidden="true">
                            {label()}
                        </span>
                    )}
                </Show>
            </button>
        </StyleRow>
    );
    const CharacterRow = (props: { entry: Accessor<StyleGalleryEntry> }) => (
        <StyleRow
            menu={menu}
            entry={props.entry()}
            character
            onEdit={() => setEditTarget({ entry: props.entry(), character: true })}
        >
            <button
                class="nge-styles__item"
                type="button"
                role="menuitemradio"
                aria-checked={model().activeCharacterId === props.entry().id}
                data-nge-character-style={props.entry().id}
                disabled={characterGate.locked()}
                title={characterGate.title(
                    props.entry().is_default
                        ? t('No character style: the text looks like its paragraph')
                        : builtInTitle(props.entry()),
                )}
                onClick={() => void applyCharacter(props.entry())}
            >
                <span class="nge-styles__preview" style={previewCss(props.entry())}>
                    {tEngine(props.entry().name)}
                </span>
            </button>
        </StyleRow>
    );

    return (
        <div class="nge-styles">
            <button
                class="nge-btn nge-btn--box nge-styles__trigger"
                type="button"
                aria-label={label()}
                disabled={!ready() || locked()}
                title={locked() ? gate.title(label()) : label()}
                {...menu.trigger}
            >
                <span class="nge-styles__label">{tEngine(model().activeLabel)}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu nge-styles__menu" {...menu.list}>
                    <Index each={model().quick}>{(entry) => <Row entry={entry} />}</Index>
                    <Show when={model().character.length > 0}>
                        <li role="separator" class="nge-menu__separator" />
                        <li role="none" class="nge-styles__section">
                            <span id={characterLabelId} class="nge-menu__heading nge-styles__heading">
                                {t('Character styles')}
                            </span>
                            <ul
                                role="group"
                                class="nge-styles__group nge-styles__group--character"
                                aria-labelledby={characterLabelId}
                            >
                                <Index each={model().character}>
                                    {(entry) => <CharacterRow entry={entry} />}
                                </Index>
                            </ul>
                        </li>
                    </Show>
                    <Show when={model().more.length > 0}>
                        <li role="separator" class="nge-menu__separator" />
                        <li role="none" class="nge-styles__section">
                            <span id={moreLabelId} class="nge-menu__heading nge-styles__heading">
                                {t('More styles')}
                            </span>
                            <ul role="group" class="nge-styles__group" aria-labelledby={moreLabelId}>
                                <Index each={model().more}>
                                    {(entry) => <Row entry={entry} />}
                                </Index>
                            </ul>
                        </li>
                    </Show>
                    <li role="none" class="nge-styles__note">
                        {t(
                            'A character style formats the selected text, the others whole paragraphs.',
                        )}
                    </li>
                    <li role="none" class="nge-styles__create">
                        <button
                            class="nge-menu__item"
                            type="button"
                            role="menuitem"
                            data-nge-command="NEW_STYLE"
                            disabled={newGate.locked()}
                            title={newGate.title(
                                t('A new style with the look of the selected text'),
                            )}
                            onClick={() => {
                                menu.close();
                                setCreating(true);
                            }}
                        >
                            <Icon name="plus" size={16} />
                            {t('Create a style…')}
                        </button>
                    </li>
                </ul>
            </Show>
            <NewStyleDialog
                open={creating()}
                paragraphStyle={model().paragraphLabel}
                characterStyle={model().characterLabel}
                onClose={() => {
                    setCreating(false);
                    refresh();
                }}
            />
            <Show when={editTarget()}>
                {(t) => (
                    <StyleEditDialog
                        open={true}
                        styleId={t().entry.id}
                        styleLabel={t().entry.name}
                        character={t().character}
                        now={t().entry.preview}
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
