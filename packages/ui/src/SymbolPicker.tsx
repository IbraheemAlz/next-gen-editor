/**
 * SymbolPicker - Insert > Symbol (issue #851): the characters that are not on
 * the keyboard, in groups, with the ones used last on top and a search by
 * name; and Insert > Emoji (issue #863), the same box over the emoji.
 *
 * A click (or Enter on the focused one) inserts the symbol exactly as if it had
 * been typed: `INSERT_TEXT` at the engine's own caret, in the formatting the
 * caret carries. The picker stays open for the next one; Escape, its button and
 * a press outside close it and typing goes on in the document. Enter in the
 * search box inserts the first match.
 *
 * The page may not have a face for a rare character (the Saudi riyal sign is
 * from 2025), so the host names the faces the document is drawn with in
 * `--nge-font-symbols` and `--nge-font-emoji` (see SymbolPicker.css).
 *
 * `SymbolBox` is the box alone, for whoever asks for a symbol: the bullet of a
 * list (`BulletOptions`, issue #1221).
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    For,
    onMount,
    Show,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { createPopover, type PopoverController } from './createPopover';
import { Chevron, Icon, type IconName } from './icons';
import { t } from './language';
import { protectionGate } from './protectionGate';
import { recentSymbols, rememberSymbol } from './recentSymbols';
import {
    EMOJI,
    moveInSymbols,
    symbolCode,
    symbolFace,
    symbolName,
    SYMBOLS,
    type SymbolEntry,
    type SymbolTable,
} from './symbolTable';
import './SymbolPicker.css';

interface Section {
    readonly id: string;
    readonly name: string;
    readonly symbols: readonly SymbolEntry[];
    /** Number of its first symbol, counted over all sections. */
    readonly first: number;
}

export interface SymbolBoxProps {
    popover: PopoverController;
    table: SymbolTable;
    /** Name of the box. */
    label: string;
    /** What a search could be. */
    example: string;
    /** A symbol was chosen; the answer is said by the open box. */
    onPick: (entry: SymbolEntry) => Promise<string | undefined>;
}

/** The symbols of a table to choose from; mounted while its popover is open. */
export const SymbolBox: Component<SymbolBoxProps> = (props) => {
    const [query, setQuery] = createSignal('');
    /* The row as it was when the box opened: a symbol just used must not
     * move the others away from under the pointer. */
    const recent = recentSymbols(props.table);
    const [active, setActive] = createSignal(0);
    const [pointed, setPointed] = createSignal<SymbolEntry | undefined>(undefined);
    const [said, setSaid] = createSignal('');
    const listId = createUniqueId();
    let search: HTMLInputElement | undefined;
    let list: HTMLDivElement | undefined;

    onMount(() => search?.focus({ preventScroll: true }));

    const sections = createMemo<readonly Section[]>(() => {
        const groups =
            query().trim() !== ''
                ? [{ id: 'found', name: 'Search results', symbols: props.table.find(query()) }]
                : [{ id: 'recent', name: 'Recently used', symbols: recent }, ...props.table.groups];
        let first = 0;
        return groups
            .filter((group) => group.symbols.length > 0)
            .map((group) => {
                const section = { ...group, first };
                first += group.symbols.length;
                return section;
            });
    });

    const pick = async (entry: SymbolEntry) => {
        const done = await props.onPick(entry);
        /* A refusal is the error toast's to explain. */
        if (done === undefined) return;
        rememberSymbol(props.table, entry);
        /* Two in a row are two announcements. */
        setSaid((last) => (last.endsWith('.') ? done : `${done}.`));
    };

    const focusSymbol = (index: number) => {
        setActive(index);
        list?.querySelector<HTMLElement>(`[data-index="${index}"]`)?.focus();
    };

    const onListKey = (e: KeyboardEvent) => {
        if (e.ctrlKey || e.metaKey || e.altKey || !list) return;
        const rtl = getComputedStyle(list).direction === 'rtl';
        const to = moveInSymbols(
            sections().map((section) => section.symbols.length),
            active(),
            e.key,
            rtl,
        );
        if (to !== undefined) focusSymbol(to);
        else if (e.key === 'ArrowUp') search?.focus();
        else if (!/^(Arrow|Home$|End$)/.test(e.key)) return;
        e.preventDefault();
    };

    const onSearchKey = (e: KeyboardEvent) => {
        if (e.isComposing) return;
        const first = sections()[0]?.symbols[0];
        if (e.key === 'ArrowDown' && first) {
            e.preventDefault();
            focusSymbol(0);
        } else if (e.key === 'Enter' && query().trim() !== '' && first) {
            e.preventDefault();
            void pick(first);
        }
    };

    return (
        <div
            class="nge-popover nge-symbols__box"
            aria-label={props.label}
            data-table={props.table.id}
            {...props.popover.box}
        >
            <input
                ref={search}
                class="nge-symbols__search"
                type="search"
                dir="auto"
                autocomplete="off"
                spellcheck={false}
                placeholder={t('Search by name, for example {name}', {
                    name: props.example,
                })}
                aria-label={t('Search symbols by name')}
                aria-controls={listId}
                onInput={(e) => {
                    setQuery(e.currentTarget.value);
                    setActive(0);
                }}
                onKeyDown={onSearchKey}
            />
            <div
                class="nge-symbols__list"
                id={listId}
                ref={list}
                onKeyDown={onListKey}
                onPointerLeave={() => setPointed(undefined)}
            >
                <For each={sections()}>
                    {(section) => (
                        <section
                            class="nge-symbols__group"
                            role="group"
                            aria-label={t(section.name)}
                            data-group={section.id}
                        >
                            <h3 class="nge-symbols__heading" aria-hidden="true">
                                {t(section.name)}
                            </h3>
                            <div class="nge-symbols__grid">
                                <For each={section.symbols}>
                                    {(entry, i) => {
                                        const index = () => section.first + i();
                                        return (
                                            <button
                                                class="nge-symbols__symbol"
                                                type="button"
                                                data-index={index()}
                                                data-code={entry.code}
                                                data-labelled={entry.label !== undefined}
                                                aria-label={symbolName(entry)}
                                                title={`${symbolName(entry)} (${symbolCode(entry)})`}
                                                tabindex={index() === active() ? 0 : -1}
                                                /* The search box keeps the focus under
                                                 * a click, so the search can go on. */
                                                onMouseDown={(e) => e.preventDefault()}
                                                onPointerEnter={() => setPointed(entry)}
                                                onFocus={() => {
                                                    setActive(index());
                                                    setPointed(entry);
                                                }}
                                                onClick={() => void pick(entry)}
                                            >
                                                <span aria-hidden="true">
                                                    {symbolFace(entry)}
                                                </span>
                                            </button>
                                        );
                                    }}
                                </For>
                            </div>
                        </section>
                    )}
                </For>
                <Show when={sections().length === 0}>
                    <p class="nge-symbols__none" role="status">
                        {t('No symbol is called “{name}”.', { name: query().trim() })}
                    </p>
                </Show>
            </div>
            <p class="nge-symbols__name" aria-hidden="true">
                <Show when={pointed()}>
                    {(entry) => `${symbolName(entry())} (${symbolCode(entry())})`}
                </Show>
            </p>
            <p class="nge-symbols__status" role="status">
                {said()}
            </p>
        </div>
    );
};

interface PickerProps {
    table: SymbolTable;
    /** Name of the button and of its box. */
    label: string;
    word: string;
    title: string;
    icon: IconName;
    example: string;
}

const Picker: Component<PickerProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'insertText');
    const ready = createMemo(() => state.selection() !== undefined);
    const popover = createPopover();

    /* The document was closed, or became protected, under the open picker. */
    createEffect(() => {
        if (!ready() || gate.locked()) popover.close('leave');
    });

    const insert = async (entry: SymbolEntry) => {
        const evt = await cmd.insertText(entry.char);
        if (evt.type === 'ERROR') return undefined;
        return t('{symbol} inserted', { symbol: symbolName(entry) });
    };

    return (
        <div class="nge-menu-button">
            <button
                class="nge-btn"
                type="button"
                aria-label={props.label}
                title={gate.title(props.title)}
                disabled={!ready() || gate.locked()}
                {...popover.trigger}
            >
                <Icon name={props.icon} />
                <span class="nge-btn__word">{props.word}</span>
                <Chevron />
            </button>
            <Show when={popover.open()}>
                <SymbolBox
                    popover={popover}
                    table={props.table}
                    label={props.label}
                    example={props.example}
                    onPick={insert}
                />
            </Show>
        </div>
    );
};

export const SymbolPicker: Component = () => (
    <Picker
        table={SYMBOLS}
        label={t('Insert symbol')}
        word={t('Symbol')}
        title={t('Insert a symbol or special character')}
        icon="symbol"
        example={t('em dash')}
    />
);

export const EmojiPicker: Component = () => (
    <Picker
        table={EMOJI}
        label={t('Insert emoji')}
        word={t('Emoji')}
        title={t('Insert an emoji')}
        icon="emoji"
        example={t('thumbs up')}
    />
);
