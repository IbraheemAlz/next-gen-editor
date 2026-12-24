/**
 * SymbolPicker - Insert > Symbol (issue #851): the characters that are not on
 * the keyboard, in groups, with the ones used last on top and a search by
 * name.
 *
 * A click (or Enter on the focused one) inserts the symbol exactly as if it had
 * been typed: `INSERT_TEXT` at the engine's own caret, in the formatting the
 * caret carries (behind a selected picture, see `beforeInsert`). The picker
 * stays open for the next one; Escape, its button and a press outside close it
 * and typing goes on in the document. Enter in the search box inserts the
 * first match.
 *
 * The page may not have a face for a rare character (the Saudi riyal sign is
 * from 2025), so the host names the faces the document is drawn with in
 * `--nge-font-symbols` (see SymbolPicker.css).
 */
import {
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    For,
    onCleanup,
    Show,
    type Component,
} from 'solid-js';
import { createEditorCommands, createEditorState } from '@nge/core';
import { focusEditorInput } from './focus';
import { protectionGate } from './protectionGate';
import { recentSymbols, rememberSymbol } from './recentSymbols';
import {
    findSymbols,
    moveInSymbols,
    symbolFace,
    SYMBOL_GROUPS,
    type SymbolEntry,
} from './symbolTable';
import './SymbolPicker.css';

interface Section {
    readonly id: string;
    readonly name: string;
    readonly symbols: readonly SymbolEntry[];
    /** Number of its first symbol, counted over all sections. */
    readonly first: number;
}

/** The box keeps this far from the window's edges, CSS px. */
const EDGE = 8;

/** The button can stand near the window's edge: move the box back inside. */
function keepInWindow(box: HTMLElement): void {
    box.style.translate = '';
    const { left, right } = box.getBoundingClientRect();
    const over = right - (document.documentElement.clientWidth - EDGE);
    const by = over > 0 ? Math.max(-over, EDGE - left) : Math.max(0, EDGE - left);
    if (by !== 0) box.style.translate = `${by}px`;
}

export interface SymbolPickerProps {
    /** Runs right before a symbol goes in at the engine's caret. A host that
     *  keeps a selection of its own (a selected picture) moves the caret
     *  there first; `false`: no text can go there, so none does. */
    beforeInsert?: () => boolean;
}

export const SymbolPicker: Component<SymbolPickerProps> = (props) => {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const gate = protectionGate(state, 'insertText');
    const ready = createMemo(() => state.selection() !== undefined);

    const [open, setOpen] = createSignal(false);
    const [query, setQuery] = createSignal('');
    /* The row as it was when the picker opened: a symbol just used must not
     * move the others away from under the pointer. */
    const [recent, setRecent] = createSignal<readonly SymbolEntry[]>([]);
    const [active, setActive] = createSignal(0);
    const [pointed, setPointed] = createSignal<SymbolEntry | undefined>(undefined);
    const [inserted, setInserted] = createSignal('');
    const listId = createUniqueId();
    let root: HTMLDivElement | undefined;
    let box: HTMLDivElement | undefined;
    let search: HTMLInputElement | undefined;
    let list: HTMLDivElement | undefined;

    const sections = createMemo<readonly Section[]>(() => {
        const groups =
            query().trim() !== ''
                ? [{ id: 'found', name: 'Search results', symbols: findSymbols(query()) }]
                : [{ id: 'recent', name: 'Recently used', symbols: recent() }, ...SYMBOL_GROUPS];
        let first = 0;
        return groups
            .filter((group) => group.symbols.length > 0)
            .map((group) => {
                const section = { ...group, first };
                first += group.symbols.length;
                return section;
            });
    });

    const close = (focus: 'document' | 'leave') => {
        if (!open()) return;
        setOpen(false);
        if (focus === 'document') focusEditorInput();
    };

    const toggle = () => {
        if (open()) {
            close('document');
            return;
        }
        setQuery('');
        setActive(0);
        setPointed(undefined);
        setInserted('');
        setRecent(recentSymbols());
        setOpen(true);
    };

    createEffect(() => {
        if (!open()) return;
        const place = () => box && keepInWindow(box);
        place();
        search?.focus({ preventScroll: true });
        const onPointerDown = (e: PointerEvent) => {
            if (e.target instanceof Node && root?.contains(e.target)) return;
            close('leave');
        };
        document.addEventListener('pointerdown', onPointerDown, true);
        window.addEventListener('resize', place);
        onCleanup(() => {
            document.removeEventListener('pointerdown', onPointerDown, true);
            window.removeEventListener('resize', place);
        });
    });

    /* The document was closed, or became protected, under the open picker. */
    createEffect(() => {
        if (!ready() || gate.locked()) close('leave');
    });

    const insert = async (entry: SymbolEntry) => {
        if (props.beforeInsert?.() === false) return;
        const evt = await cmd.insertText(entry.char);
        /* A refusal is the error toast's to explain. */
        if (evt.type === 'ERROR') return;
        rememberSymbol(entry);
        /* Two in a row are two announcements. */
        setInserted((last) => (last.endsWith('.') ? `${entry.name} inserted` : `${entry.name} inserted.`));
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
            void insert(first);
        }
    };

    return (
        <div class="nge-symbols" ref={root}>
            <button
                class="nge-btn nge-symbols__trigger"
                type="button"
                aria-haspopup="dialog"
                aria-expanded={open()}
                aria-label="Insert symbol"
                title={gate.title('Insert a symbol or special character')}
                disabled={!ready() || gate.locked()}
                onClick={toggle}
            >
                <span class="nge-symbols__icon" aria-hidden="true">
                    Ω
                </span>
                <span class="nge-symbols__label">Symbol</span>
            </button>
            <Show when={open()}>
                <div
                    ref={box}
                    class="nge-symbols__box"
                    role="dialog"
                    aria-label="Insert symbol"
                    onKeyDown={(e) => {
                        if (e.key !== 'Escape' || e.isComposing) return;
                        e.preventDefault();
                        e.stopPropagation();
                        close('document');
                    }}
                >
                    <input
                        ref={search}
                        class="nge-symbols__search"
                        type="search"
                        dir="auto"
                        autocomplete="off"
                        spellcheck={false}
                        placeholder="Search by name, for example em dash"
                        aria-label="Search symbols by name"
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
                                    aria-label={section.name}
                                    data-group={section.id}
                                >
                                    <h3 class="nge-symbols__heading" aria-hidden="true">
                                        {section.name}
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
                                                        aria-label={entry.name}
                                                        title={`${entry.name} (U+${entry.code})`}
                                                        tabindex={index() === active() ? 0 : -1}
                                                        /* The search box keeps the focus under
                                                         * a click, so the search can go on. */
                                                        onMouseDown={(e) => e.preventDefault()}
                                                        onPointerEnter={() => setPointed(entry)}
                                                        onFocus={() => {
                                                            setActive(index());
                                                            setPointed(entry);
                                                        }}
                                                        onClick={() => void insert(entry)}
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
                                No symbol is called “{query().trim()}”.
                            </p>
                        </Show>
                    </div>
                    <p class="nge-symbols__name" aria-hidden="true">
                        {pointed() ? `${pointed()?.name} (U+${pointed()?.code})` : ''}
                    </p>
                    <p class="nge-symbols__status" role="status">
                        {inserted()}
                    </p>
                </div>
            </Show>
        </div>
    );
};
