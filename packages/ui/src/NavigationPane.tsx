/**
 * NavigationPane — the pane at the start of the document (issue #845), as in
 * Word for the web: three tabs, Headings | Find | Replace, over one search
 * box. Ctrl+F opens Find, Ctrl+H Replace, F3 goes to the next match from
 * anywhere (Shift+F3 to the previous one in the pane only: in the document it
 * is Word's Change Case); Escape gives the focus back to the document with
 * the match still selected.
 *
 * What is looked for and what came of it is `findSession.ts`; what the pane
 * says is `navigationModel.ts`. The matches on the pages are drawn by
 * `FindHighlights`. The Headings tab is the first half of issue #850.
 *
 * Mount it once, as the first child of the row that holds the document.
 */
import {
    createEffect,
    createSelector,
    createSignal,
    createUniqueId,
    For,
    on,
    onCleanup,
    onMount,
    Show,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    historyShortcut,
    methodRefusal,
    useEngine,
    type OutlineHeading,
} from '@nge/core';
import { createMenu } from './createMenu';
import {
    createFindSession,
    findSessionOf,
    provideFindSession,
    ROWS,
    SETTLE_MS,
    type NavigationTab,
} from './findSession';
import { focusEditorInput } from './focus';
import { Icon } from './icons';
import { t } from './language';
import {
    areaName,
    countLine,
    currentHeading,
    listedHeadings,
    OPTION_LABELS,
    optionsLine,
    outcomeLines,
    paneKey,
} from './navigationModel';
import { protectionGate } from './protectionGate';
import './NavigationPane.css';

const TABS: readonly (readonly [NavigationTab, string])[] = [
    ['headings', 'Headings'],
    ['find', 'Find'],
    ['replace', 'Replace'],
];

export interface NavigationPaneProps {
    /** Scroll the selection into view (the host owns the scroller): asked
     *  for when going to a match or heading moves no caret. */
    onReveal?: () => void;
}

/** Move the focus along the buttons of a list with the arrow keys. */
function walkList(e: KeyboardEvent): void {
    const steps: Record<string, (i: number, n: number) => number> = {
        ArrowDown: (i) => i + 1,
        ArrowUp: (i) => i - 1,
        Home: () => 0,
        End: (_, n) => n - 1,
    };
    const step = steps[e.key];
    const list = e.currentTarget;
    if (step === undefined || !(list instanceof HTMLElement)) return;
    const items = [...list.querySelectorAll<HTMLButtonElement>('button:not(:disabled)')];
    const at = items.findIndex((el) => el === document.activeElement);
    e.preventDefault();
    items[Math.min(Math.max(step(at, items.length), 0), items.length - 1)]?.focus();
}

/** Scroll `list`, and nothing around it, so that `item` shows. */
function showItem(list: HTMLElement, item: HTMLElement): void {
    const box = list.getBoundingClientRect();
    const at = item.getBoundingClientRect();
    if (at.top < box.top) list.scrollTop -= box.top - at.top;
    else if (at.bottom > box.bottom) list.scrollTop += at.bottom - box.bottom;
}

export const NavigationPane: Component<NavigationPaneProps> = (props) => {
    const engine = useEngine();
    const cmd = createEditorCommands();
    const state = createEditorState();
    const find = createFindSession({
        port: cmd,
        zoom: state.zoom,
        selection: state.selection,
        selectionRects: state.rects,
        pageTops: () => state.pageGeometry().tops,
        reveal: () => props.onReveal?.(),
    });
    provideFindSession(engine, find);

    const ids = createUniqueId();
    const menu = createMenu();
    let pane: HTMLElement | undefined;
    let box: HTMLInputElement | undefined;
    let list: HTMLElement | undefined;

    const ready = () => state.selection() !== undefined;
    const searching = () => find.tab() === 'find' || find.tab() === 'replace';
    const count = () => find.results()?.count ?? 0;

    createEffect(on(state.documentRevision, () => find.documentChanged(), { defer: true }));
    createEffect(on(state.selection, () => find.selectionChanged(), { defer: true }));
    createEffect(on(state.pageGeometry, () => find.painted(), { defer: true }));

    /* ---- the search box ---- */

    /* The words of the selection arrive after the box is open: select them
       like the text that was there, so that typing replaces either. */
    let untouched = false;
    createEffect(
        on(
            find.focusWanted,
            () => {
                menu.close({ restoreFocus: false });
                box?.focus();
                box?.select();
                untouched = true;
            },
            { defer: true },
        ),
    );
    createEffect(
        on(
            find.text,
            () => {
                if (untouched) box?.select();
            },
            { defer: true },
        ),
    );
    const type = (text: string): void => {
        untouched = false;
        find.type(text);
    };

    /* A reply that disables or removes the button with the focus ("Replace
       All", "More results") would leave the focus nowhere and Escape dead:
       the box takes it. */
    let focused = false;
    onMount(() => {
        const track = (e: FocusEvent): void => {
            focused = e.target instanceof Node && pane?.contains(e.target) === true;
        };
        document.addEventListener('focusin', track);
        onCleanup(() => document.removeEventListener('focusin', track));
    });
    createEffect(
        on(
            [find.results, find.outcome],
            () => {
                const at = document.activeElement;
                const lost = at === null || at === document.body || at.matches(':disabled');
                if (focused && lost) box?.focus();
            },
            { defer: true },
        ),
    );

    const close = (): void => {
        menu.close({ restoreFocus: false });
        find.close();
        focusEditorInput();
    };

    const onBoxKey = (e: KeyboardEvent): void => {
        if (e.key !== 'Enter' || e.isComposing || !searching()) return;
        e.preventDefault();
        find.step(e.shiftKey ? 'PREVIOUS' : 'NEXT');
    };

    const onPaneKey = (e: KeyboardEvent): void => {
        if (e.isComposing) return;
        const history = historyShortcut(e);
        const ours = history !== undefined && find.history(history);
        if (!ours && e.key !== 'Escape') return;
        e.preventDefault();
        e.stopPropagation();
        if (!ours) close();
    };

    /* ---- the keyboard, from anywhere ---- */

    onMount(() => {
        const again = (to: 'NEXT' | 'PREVIOUS'): void => {
            if (find.text() === '') {
                find.open('find');
                return;
            }
            if (!searching()) find.show('find');
            find.step(to);
        };
        const onKey = (e: KeyboardEvent): void => {
            const active = document.activeElement;
            const inPane = pane?.contains(active) === true;
            const key = paneKey(e, inPane);
            if (key === undefined) return;
            /* Never the browser's own find, whatever is open here. */
            e.preventDefault();
            e.stopPropagation();
            if (!ready() || active?.closest('[aria-modal="true"]')) return;
            if (key === 'NEXT' || key === 'PREVIOUS') again(key);
            else find.open(key, inPane);
        };
        window.addEventListener('keydown', onKey, true);
        onCleanup(() => window.removeEventListener('keydown', onKey, true));
    });

    /* ---- the headings ---- */

    const [headings, setHeadings] = createSignal<readonly OutlineHeading[]>([]);
    let listed = '';
    let loads = 0;
    const loadHeadings = async (): Promise<void> => {
        loads += 1;
        const at = loads;
        try {
            const evt = await cmd.getDocumentOutline();
            if (at !== loads || evt.type !== 'DOCUMENT_OUTLINE') return;
            const text = JSON.stringify(evt.headings);
            if (text === listed) return;
            listed = text;
            setHeadings(evt.headings);
        } catch {
            /* The engine stopped; its recovery asks again. */
        }
    };
    createEffect(
        on([find.tab, state.documentRevision], ([tab], before) => {
            if (tab !== 'headings') return;
            /* At once when the tab opens, after a pause while typing. */
            const wait = before?.[0] === 'headings' ? SETTLE_MS : 0;
            const timer = setTimeout(() => void loadHeadings(), wait);
            onCleanup(() => clearTimeout(timer));
        }),
    );
    const shownHeadings = () => listedHeadings(headings(), find.text());
    /* Every row asks at every caret move, so a move looks the heading up once
       and only the two rows it concerns hear of it. */
    const isHere = createSelector(() =>
        currentHeading(
            headings(),
            state.editingStory() === undefined ? state.selection()?.start.path : undefined,
        ),
    );
    const goToHeading = async (h: OutlineHeading): Promise<void> => {
        try {
            const evt = await cmd.goToPlace({ type: 'HEADING', path: h.path });
            if (evt.type === 'SELECTION_CHANGED') props.onReveal?.();
        } catch {
            /* The engine stopped; the crash overlay says so. */
        }
    };

    /* ---- the results ---- */

    createEffect(
        on([() => find.results()?.current, () => find.results()?.rows], ([current]) => {
            const row = list?.querySelector<HTMLElement>(`[data-match="${current}"]`);
            if (list && row) showItem(list, row);
        }),
    );

    const replaceGate = protectionGate(state, 'replaceMatch');
    /* "Replace All" is about the whole document, not about the header or
       note being edited: it passes over what is protected and says so. */
    const allRefusal = () =>
        methodRefusal({ mode: state.protection(), inStory: false }, 'replaceAllMatches');

    return (
        <Show when={find.tab() !== undefined}>
            <aside
                ref={(el) => (pane = el)}
                class="nge-navigation"
                aria-label={t('Navigation')}
                /* A click on its text keeps the focus here, and Escape works. */
                tabIndex={-1}
                onKeyDown={onPaneKey}
            >
                <header class="nge-navigation__head">
                    <button
                        class="nge-btn nge-btn--icon nge-navigation__back"
                        type="button"
                        aria-label={t('Close navigation')}
                        title={t('Close (Esc)')}
                        onClick={close}
                    >
                        <span class="nge-navigation__arrow" aria-hidden="true">
                            ←
                        </span>
                    </button>
                    <h2 class="nge-navigation__title">{t('Navigation')}</h2>
                </header>
                <div
                    class="nge-navigation__tabs"
                    role="tablist"
                    aria-label={t('Navigation')}
                    onKeyDown={(e) => {
                        const rtl = getComputedStyle(e.currentTarget).direction === 'rtl';
                        const by = { ArrowRight: rtl ? -1 : 1, ArrowLeft: rtl ? 1 : -1 }[e.key];
                        if (by === undefined) return;
                        e.preventDefault();
                        const at = TABS.findIndex(([name]) => name === find.tab());
                        const next = TABS[(at + by + TABS.length) % TABS.length];
                        if (!next) return;
                        find.show(next[0]);
                        document.getElementById(`${ids}-${next[0]}`)?.focus();
                    }}
                >
                    <For each={TABS}>
                        {([name, label]) => (
                            <button
                                id={`${ids}-${name}`}
                                class="nge-navigation__tab"
                                type="button"
                                role="tab"
                                aria-selected={find.tab() === name}
                                aria-controls={`${ids}-panel`}
                                tabIndex={find.tab() === name ? 0 : -1}
                                onClick={() => find.show(name)}
                            >
                                {t(label)}
                            </button>
                        )}
                    </For>
                </div>
                <div
                    id={`${ids}-panel`}
                    class="nge-navigation__panel"
                    role="tabpanel"
                    aria-labelledby={`${ids}-${find.tab()}`}
                >
                    <div class="nge-navigation__search" role="search">
                        <div class="nge-navigation__box">
                            <input
                                ref={(el) => (box = el)}
                                class="nge-navigation__input"
                                type="text"
                                dir="auto"
                                autocomplete="off"
                                spellcheck={false}
                                aria-label={t(searching() ? 'Search in document' : 'Search headings')}
                                placeholder={
                                    t(searching() ? 'Search in document' : 'Search headings')
                                }
                                value={find.text()}
                                onInput={(e) => type(e.currentTarget.value)}
                                onKeyDown={onBoxKey}
                            />
                            <Show when={find.text() !== ''}>
                                <button
                                    class="nge-navigation__clear"
                                    type="button"
                                    aria-label={t('Clear search')}
                                    title={t('Clear')}
                                    onClick={() => {
                                        type('');
                                        box?.focus();
                                    }}
                                >
                                    ✕
                                </button>
                            </Show>
                            <Show when={searching()}>
                                <div class="nge-navigation__filter">
                                    <button
                                        class="nge-btn nge-btn--icon"
                                        type="button"
                                        aria-label={t('Search options')}
                                        title={t('Search options')}
                                        data-active={optionsLine(find.options()) !== ''}
                                        {...menu.trigger}
                                    >
                                        <svg
                                            aria-hidden="true"
                                            width="14"
                                            height="14"
                                            viewBox="0 0 16 16"
                                            fill="none"
                                            stroke="currentColor"
                                            stroke-width="1.5"
                                            stroke-linejoin="round"
                                        >
                                            <path d="M2 3h12L9.7 8.4v4.8l-3.4-1.6V8.4z" />
                                        </svg>
                                    </button>
                                    <Show when={menu.open()}>
                                        <ul class="nge-navigation__menu" {...menu.list}>
                                            <For each={OPTION_LABELS}>
                                                {([name, label]) => (
                                                    <li role="none">
                                                        <button
                                                            class="nge-navigation__option"
                                                            type="button"
                                                            role="menuitemcheckbox"
                                                            aria-checked={find.options()[name]}
                                                            onClick={() =>
                                                                find.setOption(
                                                                    name,
                                                                    !find.options()[name],
                                                                )
                                                            }
                                                        >
                                                            <span
                                                                class="nge-navigation__check"
                                                                aria-hidden="true"
                                                            >
                                                                {find.options()[name] ? '✓' : ''}
                                                            </span>
                                                            {t(label)}
                                                        </button>
                                                    </li>
                                                )}
                                            </For>
                                        </ul>
                                    </Show>
                                </div>
                            </Show>
                        </div>
                        <Show when={searching() && optionsLine(find.options()) !== ''}>
                            <p class="nge-navigation__options">{optionsLine(find.options())}</p>
                        </Show>
                        <Show when={find.tab() === 'replace'}>
                            <input
                                class="nge-navigation__input"
                                type="text"
                                dir="auto"
                                autocomplete="off"
                                spellcheck={false}
                                aria-label={t('Replace with')}
                                placeholder={t('Replace with')}
                                value={find.replacement()}
                                onInput={(e) => find.setReplacement(e.currentTarget.value)}
                                onKeyDown={(e) => {
                                    if (e.key !== 'Enter' || e.isComposing) return;
                                    e.preventDefault();
                                    if (count() > 0 && !replaceGate.locked()) find.replace();
                                }}
                            />
                            <div class="nge-navigation__actions">
                                <button
                                    class="nge-btn"
                                    type="button"
                                    disabled={count() === 0 || replaceGate.locked()}
                                    title={replaceGate.title(
                                        t(count() === 0
                                            ? 'Nothing found to replace'
                                            : 'Replace this result and go to the next'),
                                    )}
                                    onClick={() => find.replace()}
                                >
                                    {t('Replace')}
                                </button>
                                <button
                                    class="nge-btn"
                                    type="button"
                                    disabled={count() === 0 || allRefusal() !== undefined}
                                    title={
                                        allRefusal()?.title ??
                                        (count() === 0
                                            ? t('Nothing found to replace')
                                            : t('Replace every result'))
                                    }
                                    onClick={() => find.replaceAll()}
                                >
                                    {t('Replace All')}
                                </button>
                            </div>
                        </Show>
                        <Show when={searching()}>
                            <div class="nge-navigation__count">
                                <p role="status" aria-live="polite">
                                    {countLine(find.results())}
                                </p>
                                <Show when={count() > 0}>
                                    <button
                                        class="nge-btn nge-btn--icon"
                                        type="button"
                                        aria-label={t('Previous result')}
                                        title={t('Previous (Shift+Enter)')}
                                        onClick={() => find.step('PREVIOUS')}
                                    >
                                        <span aria-hidden="true">↑</span>
                                    </button>
                                    <button
                                        class="nge-btn nge-btn--icon"
                                        type="button"
                                        aria-label={t('Next result')}
                                        title={t('Next (F3)')}
                                        onClick={() => find.step('NEXT')}
                                    >
                                        <span aria-hidden="true">↓</span>
                                    </button>
                                </Show>
                            </div>
                        </Show>
                    </div>
                    <Show when={searching()}>
                        <div class="nge-navigation__done" role="status" aria-live="polite">
                            <Show when={find.outcome()}>
                                {(done) => (
                                    <>
                                        <strong>{outcomeLines(done()).title}</strong>
                                        <For each={outcomeLines(done()).lines}>
                                            {(line) => <p>{line}</p>}
                                        </For>
                                    </>
                                )}
                            </Show>
                        </div>
                        <Show when={find.text() === ''}>
                            <p class="nge-navigation__empty">
                                {t('Search for a word or phrase in your document.')}
                            </p>
                        </Show>
                        <Show when={count() > 0 ? find.results() : undefined}>
                            {(found) => (
                                <div
                                    class="nge-navigation__list"
                                    ref={(el) => {
                                        list = el;
                                    }}
                                    onKeyDown={walkList}
                                >
                                    <Show when={found().firstRow > 0}>
                                        <button
                                            class="nge-navigation__more"
                                            type="button"
                                            onClick={() => find.showRows(found().firstRow - ROWS)}
                                        >
                                            {t('Earlier results')}
                                        </button>
                                    </Show>
                                    <ol
                                        class="nge-navigation__rows"
                                        start={found().firstRow + 1}
                                        aria-label={t('Results')}
                                    >
                                        <For each={found().rows}>
                                            {(row, i) => {
                                                const n = () => found().firstRow + i();
                                                const current = () => found().current === n();
                                                return (
                                                    <li>
                                                        <button
                                                            class="nge-navigation__row"
                                                            type="button"
                                                            dir={
                                                                row.direction === 'Rtl'
                                                                    ? 'rtl'
                                                                    : 'ltr'
                                                            }
                                                            data-match={n()}
                                                            aria-current={
                                                                current() ? 'true' : undefined
                                                            }
                                                            tabIndex={
                                                                current() ||
                                                                (found().current === undefined &&
                                                                    i() === 0)
                                                                    ? 0
                                                                    : -1
                                                            }
                                                            disabled={!row.reachable}
                                                            onClick={() => find.goTo(n())}
                                                        >
                                                            <Show when={areaName(row.area)}>
                                                                {(name) => (
                                                                    <span class="nge-navigation__area">
                                                                        {name()}
                                                                    </span>
                                                                )}
                                                            </Show>
                                                            <span>
                                                                {row.before}
                                                                <b>{row.found}</b>
                                                                {row.after}
                                                            </span>
                                                            {/* In a note, or in a table
                                                                inside a table. */}
                                                            <Show when={!row.reachable}>
                                                                <span class="nge-navigation__note">
                                                                    {t(
                                                                        'This text box cannot be opened from here yet.',
                                                                    )}
                                                                </span>
                                                            </Show>
                                                        </button>
                                                    </li>
                                                );
                                            }}
                                        </For>
                                    </ol>
                                    <Show when={found().firstRow + found().rows.length < count()}>
                                        <button
                                            class="nge-navigation__more"
                                            type="button"
                                            onClick={() => find.showRows(found().firstRow + ROWS)}
                                        >
                                            {t('More results')}
                                        </button>
                                    </Show>
                                </div>
                            )}
                        </Show>
                    </Show>
                    <Show when={find.tab() === 'headings'}>
                        <Show
                            when={shownHeadings().length > 0}
                            fallback={
                                <p class="nge-navigation__empty">
                                    {t(headings().length === 0
                                        ? 'This document has no headings. A paragraph with a heading style is listed here.'
                                        : 'No heading holds this text.')}
                                </p>
                            }
                        >
                            <ul
                                class="nge-navigation__list nge-navigation__rows"
                                aria-label={t('Headings')}
                                onKeyDown={walkList}
                            >
                                <For each={shownHeadings()}>
                                    {(h, i) => (
                                        <li>
                                            <button
                                                class="nge-navigation__row nge-navigation__heading"
                                                type="button"
                                                style={{ '--nge-heading-level': h.level }}
                                                data-level={h.level}
                                                aria-current={isHere(h) ? 'location' : undefined}
                                                tabIndex={i() === 0 ? 0 : -1}
                                                onClick={(e) => {
                                                    void goToHeading(h);
                                                    /* Issue #1291: one types
                                                       at the heading clicked.
                                                       A key (detail 0) goes on
                                                       walking the list. */
                                                    if (e.detail > 0) focusEditorInput();
                                                }}
                                            >
                                                <span dir="auto">
                                                    <Show when={h.number}>{(n) => <>{n()} </>}</Show>
                                                    {h.text}
                                                </span>
                                            </button>
                                        </li>
                                    )}
                                </For>
                            </ul>
                        </Show>
                    </Show>
                </div>
            </aside>
        </Show>
    );
};

/** Home > Find: the way to the search box. */
export const FindButton: Component = () => {
    const session = findSessionOf(useEngine());
    const state = createEditorState();
    const open = () => session()?.tab() !== undefined;
    return (
        <button
            class="nge-btn"
            type="button"
            title={t('Find and replace (Ctrl+F)')}
            aria-expanded={open()}
            disabled={state.selection() === undefined || session() === undefined}
            onClick={() => (open() ? session()?.close() : session()?.open('find'))}
        >
            <Icon name="find" />
            <span class="nge-btn__word">{t('Find')}</span>
        </button>
    );
};

/** View > Navigation: the document's headings beside the page. */
export const NavigationButton: Component = () => {
    const session = findSessionOf(useEngine());
    const state = createEditorState();
    const shown = () => session()?.tab() === 'headings';
    return (
        <button
            class="nge-btn"
            type="button"
            title={t('The headings of the document, to go from one to another')}
            aria-pressed={shown()}
            data-active={shown()}
            disabled={state.selection() === undefined || session() === undefined}
            onClick={() => (shown() ? session()?.close() : session()?.show('headings'))}
        >
            <Icon name="navigation" />
            <span class="nge-btn__word">{t('Navigation')}</span>
        </button>
    );
};
