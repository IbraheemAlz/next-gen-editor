/**
 * Ribbon — issue #863: the strip of tabs above the page and the one row of
 * controls under it, as in Word for the web.
 *
 *   <Ribbon start={<FileMenu />} end={<EditingMode />}>
 *       <RibbonTab label="Home">
 *           <RibbonGroup label="Font" icon={<Icon name="font" />} keep={3}
 *                        more={<SuperSubButtons />}>
 *               <FontPickers />
 *           </RibbonGroup>
 *       </RibbonTab>
 *       <RibbonTab label="Table" when={inTable()}> … </RibbonTab>
 *   </Ribbon>
 *
 * What it promises:
 *   - `role="tablist"` / `tab` / `tabpanel`; the arrow keys, Home and End move
 *     between the tabs and open them, Tab goes on into the row. Ctrl+F6 goes
 *     from the document to the open tab, on to the column beside the page and
 *     back (`landmarks.ts`), Escape goes back too.
 *   - A click never takes the focus or the selection from the document: only
 *     a box one types into takes the focus.
 *   - A row is one line at any width. When the room is short, what a group has
 *     in `more` goes behind its "…" first, then the words of the buttons go,
 *     then whole groups behind one button each (`ribbonModel.fitGroups`;
 *     `keep` says which goes last). Only where not even these fit is there a
 *     second line. All widths are measured, there are no breakpoints. A
 *     group's DOM never moves, so its state stays.
 *   - A contextual tab (`when`) appears without opening itself, unless it says
 *     that it `opens` (the one of a picture, as in Word for the web). Home opens
 *     when the thing it is about is left.
 *   - The button at the end of the row, Ctrl+F1 and a double click on a tab
 *     leave only the tabs (issue #1065, `ribbonRow.ts`; the browser keeps it).
 *     Then a tab brings the row over the page, which stays where it is, until a
 *     command, a press or a key elsewhere, or Escape.
 *   - The panels of closed tabs stay mounted: a component keeps its keys and
 *     its dialogs (Ctrl+K, Ctrl+D) wherever its button is.
 *
 * What a control does for it: its word stands in a `.nge-btn__word` beside its
 * icon (dropped words stay the button's name for a screen reader), and a
 * button that is pressed again and again (indent) carries `data-nge-again`, so
 * the popover it is in stays open.
 */
import {
    batch,
    createComputed,
    createContext,
    createEffect,
    createMemo,
    createSignal,
    createUniqueId,
    For,
    on,
    onCleanup,
    onMount,
    Show,
    useContext,
    type Accessor,
    type Component,
    type JSX,
    type ParentComponent,
} from 'solid-js';
import { onApple } from '@nge/core';
import { keep, kept } from './browserStore';
import { createMenu } from './createMenu';
import { focusEditorInput } from './focus';
import { Chevron, Icon } from './icons';
import { interfaceLanguage, t } from './language';
import { staysInWindow } from './keepInWindow';
import { addLandmark, goRound } from './landmarks';
import { numberKeys } from './numberKeys';
import { PopupHost } from './popupHost';
import {
    fitGroups,
    fitStrip,
    fitTabs,
    openTab,
    tabKeyTarget,
    type GroupFit,
    type GroupWidths,
    type StripFit,
} from './ribbonModel';
import { keptRow, rowAfter, rowShows, rowToKeep, type RowEvent } from './ribbonRow';
import './Ribbon.css';

interface TabEntry {
    readonly id: string;
    readonly label: string;
    readonly contextual: boolean;
    /** It opens when it comes. */
    readonly opens: boolean;
    /** None that opens by itself takes its place. */
    readonly stays: boolean;
    readonly shown: Accessor<boolean>;
}

interface RibbonApi {
    add(tab: TabEntry): () => void;
    /** Id of the tab whose row shows. */
    readonly open: Accessor<string | undefined>;
}

/** Widths of a group's parts, as they stand in the row now. */
interface PartWidths {
    readonly main: number;
    /** The part behind "…", with the gap in front of it; 0: there is none. */
    readonly more: number;
    readonly dots: number;
    readonly fold: number;
    /** What the group takes around them. */
    readonly frame: number;
}

/** One group of the open tab, as its row sees it. */
interface GroupHandle {
    readonly parts: readonly HTMLElement[];
    measure(): PartWidths;
    setFit(fit: GroupFit): void;
    readonly keep: number;
}

/** The two measurements of a group, with its words and without them. */
function widthsOf(words: PartWidths, tight: PartWidths, keep: number): GroupWidths {
    const { frame } = words;
    if (words.main + words.more === 0) return { all: 0, more: 0, tight: 0, fold: 0, keep };
    const dots = words.more > 0 ? words.dots : 0;
    return {
        all: frame + words.main + words.more,
        more: frame + words.main + dots,
        tight: frame + tight.main + dots,
        fold: frame + words.fold,
        keep,
    };
}

interface RowApi {
    add(group: GroupHandle): () => void;
    /** The group whose popover is open, if any: one at a time. */
    readonly opened: Accessor<GroupHandle | undefined>;
    setOpened(group: GroupHandle | undefined): void;
}

const RibbonContext = createContext<RibbonApi>();
const RowContext = createContext<RowApi>();

function inside<T>(value: T | undefined, what: string): T {
    if (value === undefined) throw new Error(`${what} must stand inside its parent`);
    return value;
}

const widthOf = (el: Element | undefined): number =>
    el === undefined ? 0 : Math.ceil(el.getBoundingClientRect().width);

/** The space at the two ends of a line: `padding` or `margin`. */
const inlineSpace = (el: Element, of: 'padding' | 'margin'): number => {
    const style = getComputedStyle(el);
    return (
        parseFloat(style[`${of}InlineStart`]) + parseFloat(style[`${of}InlineEnd`])
    );
};

const isRtl = (el: Element): boolean => getComputedStyle(el).direction === 'rtl';

/** What one types into or chooses from: it needs the focus. So does a button
 *  in a box that has taken it from the document already. */
const TAKES_FOCUS =
    'input, select, textarea, label, [contenteditable="true"], [role="dialog"] button';

/** The user's choice: the whole ribbon, or its tabs. */
const KEPT = 'nge.ribbon';

/** Held for another key: they say nothing alone. */
const MODIFIERS: ReadonlySet<string> = new Set(['Control', 'Shift', 'Alt', 'Meta']);

/** Folds the row away and brings it back. It stands at the end of the row; a
 *  phone's row has no room for it, but the line of File above the tabs has. */
const FoldSwitch: Component<{ folded: boolean; away: boolean; onSwitch: () => void }> = (
    props,
) => {
    const title = () => t(props.folded ? 'Keep the ribbon open' : 'Show only the tabs');
    return (
        <button
            class="nge-btn nge-ribbon__switch"
            type="button"
            aria-label={title()}
            title={`${title()} (${onApple() ? '⌘F1' : 'Ctrl+F1'})`}
            data-away={props.away ? '' : undefined}
            onClick={() => props.onSwitch()}
        >
            <Icon name={props.folded ? 'chevron' : 'chevron-up'} size={16} />
        </button>
    );
};

export interface RibbonProps {
    /** Before the tabs, on every tab: File, undo, redo. */
    start?: JSX.Element;
    /** At the far end of the strip, on every tab. */
    end?: JSX.Element;
    /** In the room between the tabs and the far end; it may be none. */
    name?: JSX.Element;
}

export const Ribbon: ParentComponent<RibbonProps> = (props) => {
    const [tabs, setTabs] = createSignal<readonly TabEntry[]>([]);
    const [chosen, setChosen] = createSignal<string | undefined>(undefined);
    const shown = createMemo(() => tabs().filter((tab) => tab.shown()));
    const open = createMemo(() =>
        openTab(
            shown().map((tab) => tab.id),
            chosen(),
        ),
    );
    /* The table was left: its tab is not to open by itself in the next one, and
     * who deleted it with the keys, from a menu of that tab, stands in the
     * document again (issue #1155). */
    createEffect(() => {
        if (chosen() === undefined || chosen() === open()) return;
        setChosen(undefined);
        const had = document.activeElement;
        const gone = had === null || had === document.body || had.getClientRects().length === 0;
        if (gone) focusEditorInput();
    });
    /* A picture came to be selected. Where only the tabs are there, its row
     * waits for a press on one. A button of the row that goes had the focus:
     * the picture it put in has it now.
     * Computed, no effect: a signal set in an effect reaches the effects beside
     * it at once, and what they look at a turn later. The row was measured
     * before it was there, and for a frame the page jumped up under it. */
    createComputed(
        on(shown, (now, before) => {
            const came = now.find((tab) => tab.opens && before?.includes(tab) === false);
            if (!came || now.some((tab) => tab.stays && tab.id === open())) return;
            if (panel.contains(document.activeElement)) focusEditorInput();
            setChosen(came.id);
        }),
    );

    const [stripFit, setStripFit] = createSignal<StripFit>(
        { tight: false, stacked: false },
        { equals: (a, b) => a.tight === b.tight && a.stacked === b.stacked },
    );
    /** Ids of the tabs in the strip; the others are in its "…" menu. */
    const [inStrip, setInStrip] = createSignal<ReadonlySet<string>>(new Set<string>());
    const away = createMemo(() => shown().filter((tab) => !inStrip().has(tab.id)));
    const others = createMenu();

    let root!: HTMLDivElement;
    let panel!: HTMLDivElement;
    let strip!: HTMLDivElement;
    let start!: HTMLDivElement;
    let end!: HTMLDivElement;
    let dots!: HTMLDivElement;
    const buttons = new Map<string, HTMLButtonElement>();

    const fit = () => {
        const list = shown();
        if (!strip.isConnected || list.length === 0) return;
        const style = getComputedStyle(strip);
        const room =
            strip.clientWidth -
            parseFloat(style.paddingInlineStart) -
            parseFloat(style.paddingInlineEnd);
        const gap = parseFloat(style.columnGap) || 0;
        strip.dataset['measuring'] = 'full';
        const widths = list.map((tab) => widthOf(buttons.get(tab.id)));
        const measured = {
            start: widthOf(start) + gap,
            tabs: widths.reduce((sum, w) => sum + w, 0) + gap,
            end: widthOf(end),
        };
        const dotsWidth = widthOf(dots);
        strip.dataset['measuring'] = 'tight';
        const endTight = widthOf(end);
        delete strip.dataset['measuring'];
        const now = fitStrip(room, { ...measured, endTight });
        const at = list.findIndex((tab) => tab.id === open());
        const visible = now.stacked
            ? fitTabs(room, widths, at, dotsWidth)
            : widths.map((_, index) => index);
        batch(() => {
            setStripFit(now);
            setInStrip(new Set(visible.map((index) => list[index]!.id)));
        });
    };

    createEffect(on([shown, open, interfaceLanguage], fit));
    onMount(() => {
        const observer = new ResizeObserver(fit);
        observer.observe(strip);
        /* A word that changed (a count, another language): a frame later, so
         * that two boxes never chase each other within one. */
        let frame: number | undefined;
        const parts = new ResizeObserver(() => {
            frame ??= requestAnimationFrame(() => {
                frame = undefined;
                fit();
            });
        });
        parts.observe(start);
        parts.observe(end);
        onCleanup(() => {
            observer.disconnect();
            parts.disconnect();
            if (frame !== undefined) cancelAnimationFrame(frame);
        });
    });

    const goTo = (id: string | undefined) => {
        if (id === undefined) return;
        setChosen(id);
        buttons.get(id)?.focus();
    };

    addLandmark({
        root: () => root,
        enter: () => {
            goTo(open());
            return root.contains(document.activeElement);
        },
    });

    const [row, setRow] = createSignal(keptRow(kept('local', KEPT)));
    const showing = createMemo(() => rowShows(row()));
    /** `focus`: who has it when the row that had it goes. */
    const change = (event: RowEvent, focus: 'tab' | 'document' = 'tab') => {
        const next = rowAfter(row(), event);
        if (event === 'switch') keep('local', KEPT, rowToKeep(next));
        if (!rowShows(next) && panel.contains(document.activeElement)) {
            if (focus === 'tab') goTo(open());
            else focusEditorInput();
        }
        setRow(next);
    };
    const choose = (id: string) =>
        batch(() => {
            change(showing() && open() === id ? 'same' : 'tab');
            setChosen(id);
        });

    createEffect(() => {
        if (!row().over) return;
        const onPointerDown = (e: PointerEvent) => {
            const at = e.target;
            /* The click on a tab says itself what becomes of the row. */
            if (at instanceof Element && (panel.contains(at) || at.closest('[role="tab"]'))) return;
            change('done', 'document');
        };
        const onKey = (e: KeyboardEvent) => {
            if (MODIFIERS.has(e.key)) return;
            if (e.key === 'Escape' && !e.isComposing && !root.contains(e.target as Node)) {
                e.preventDefault();
                e.stopPropagation();
                change('done');
                return;
            }
            /* A key of the document, or one that gave it the focus. */
            setTimeout(() => !root.contains(document.activeElement) && change('done'));
        };
        const onClick = (e: MouseEvent) => {
            if (endsPopover(e.target)) setTimeout(() => change('done', 'document'));
        };
        document.addEventListener('pointerdown', onPointerDown, true);
        /* Behind the boxes open in the row, which listen on the window and on
         * the document, and before the document's own keys. */
        document.documentElement.addEventListener('keydown', onKey, true);
        panel.addEventListener('click', onClick);
        onCleanup(() => {
            document.removeEventListener('pointerdown', onPointerDown, true);
            document.documentElement.removeEventListener('keydown', onKey, true);
            panel.removeEventListener('click', onClick);
        });
    });

    const onTabsKey = (e: KeyboardEvent) => {
        if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
        if (e.key === 'ArrowDown' && !showing()) {
            e.preventDefault();
            change('tab');
            return;
        }
        const list = shown();
        const at = list.findIndex((tab) => tab.id === open());
        const to = tabKeyTarget(e.key, at, list.length, isRtl(strip));
        if (to === undefined) return;
        e.preventDefault();
        goTo(list[to]?.id);
    };

    /* While an input method composes, the click ends it the usual way: the
     * hidden input loses the focus, and the text commits before the command. */
    let composing = false;
    onMount(() => {
        const onComposition = (e: Event) => (composing = e.type === 'compositionstart');
        const onKey = (e: KeyboardEvent) => {
            const mine = e.key === 'F6' || (e.key === 'F1' && !e.shiftKey);
            if (!mine || !(e.ctrlKey || e.metaKey) || e.altKey) return;
            if (document.querySelector('[aria-modal="true"]') !== null) return;
            e.preventDefault();
            e.stopPropagation();
            if (e.key === 'F1') {
                if (!e.repeat) change('switch');
            } else {
                goRound(e.shiftKey);
                if (!root.contains(document.activeElement)) change('done');
            }
        };
        const onMouseDown = (e: MouseEvent) => {
            if (composing || !(e.target instanceof Element)) return;
            if (!e.target.closest(TAKES_FOCUS)) e.preventDefault();
        };
        /* Issue #1155 - a check box is a switch as well. Pressed, or its words,
         * it takes the focus, which goes back; whoever came with the keys stays. */
        const onTicked = (e: Event) => {
            const box = e.target;
            if (!(box instanceof HTMLInputElement) || box.type !== 'checkbox') return;
            if (box.closest('[role="dialog"]') || box.matches(':focus-visible')) return;
            focusEditorInput();
        };
        root.addEventListener('mousedown', onMouseDown);
        root.addEventListener('change', onTicked);
        document.addEventListener('compositionstart', onComposition, true);
        document.addEventListener('compositionend', onComposition, true);
        document.addEventListener('keydown', onKey, true);
        onCleanup(() => {
            document.removeEventListener('compositionstart', onComposition, true);
            document.removeEventListener('compositionend', onComposition, true);
            document.removeEventListener('keydown', onKey, true);
        });
    });

    const onRootKey = (e: KeyboardEvent) => {
        /* A dialog opened from here stands elsewhere in the page. */
        if (e.key !== 'Escape' || e.defaultPrevented || !root.contains(e.target as Node)) return;
        e.preventDefault();
        if (row().over) change('done');
        else focusEditorInput();
    };

    const api: RibbonApi = {
        add(tab) {
            setTabs((all) => [...all, tab]);
            return () => setTabs((all) => all.filter((other) => other !== tab));
        },
        open: () => (showing() ? open() : undefined),
    };

    return (
        <div
            ref={root}
            class="nge-ribbon"
            data-folded={row().folded ? '' : undefined}
            onKeyDown={onRootKey}
            onBeforeInput={numberKeys}
        >
            <div
                ref={strip}
                class="nge-ribbon__strip"
                data-stacked={stripFit().stacked ? '' : undefined}
                data-tight={stripFit().tight ? '' : undefined}
            >
                <div ref={start} class="nge-ribbon__start">
                    {props.start}
                </div>
                <div class="nge-ribbon__middle">
                    <div
                        class="nge-ribbon__tabs"
                        role="tablist"
                        aria-label={t('Ribbon')}
                        onKeyDown={onTabsKey}
                    >
                        <For each={shown()}>
                            {(tab) => (
                                <button
                                    ref={(el) => {
                                        buttons.set(tab.id, el);
                                        onCleanup(() => buttons.delete(tab.id));
                                    }}
                                    class="nge-ribbon__tab"
                                    type="button"
                                    role="tab"
                                    id={`${tab.id}-tab`}
                                    aria-controls={tab.id}
                                    aria-selected={showing() && open() === tab.id}
                                    aria-expanded={
                                        row().folded ? row().over && open() === tab.id : undefined
                                    }
                                    tabindex={open() === tab.id ? 0 : -1}
                                    data-contextual={tab.contextual ? '' : undefined}
                                    data-away={inStrip().has(tab.id) ? undefined : ''}
                                    onClick={() => choose(tab.id)}
                                    onDblClick={() => change('switch')}
                                >
                                    {tab.label}
                                </button>
                            )}
                        </For>
                    </div>
                    <div
                        ref={dots}
                        class="nge-ribbon__others"
                        data-away={away().length === 0 ? '' : undefined}
                    >
                        <button
                            class="nge-btn nge-btn--icon"
                            type="button"
                            aria-label={t('More tabs')}
                            title={t('More tabs')}
                            {...others.trigger}
                        >
                            <Icon name="more" />
                        </button>
                        <Show when={others.open()}>
                            <ul class="nge-menu" {...others.list}>
                                <For each={away()}>
                                    {(tab) => (
                                        <li role="none">
                                            <button
                                                class="nge-menu__item"
                                                type="button"
                                                role="menuitem"
                                                onClick={() => {
                                                    others.close();
                                                    choose(tab.id);
                                                }}
                                            >
                                                {tab.label}
                                            </button>
                                        </li>
                                    )}
                                </For>
                            </ul>
                        </Show>
                    </div>
                </div>
                <div class="nge-ribbon__name">{props.name}</div>
                <div ref={end} class="nge-ribbon__end">
                    {props.end}
                    <FoldSwitch
                        folded={row().folded}
                        away={!stripFit().stacked}
                        onSwitch={() => change('switch')}
                    />
                </div>
            </div>
            <div
                ref={panel}
                class="nge-ribbon__panel"
                data-over={row().over ? '' : undefined}
                hidden={!showing()}
            >
                <RibbonContext.Provider value={api}>{props.children}</RibbonContext.Provider>
                <FoldSwitch
                    folded={row().folded}
                    away={stripFit().stacked}
                    onSwitch={() => change('switch')}
                />
            </div>
        </div>
    );
};

export interface RibbonTabProps {
    label: string;
    /** A contextual tab: there while this is true. */
    when?: boolean;
    /** It opens when it comes. Without it one opens it oneself. */
    opens?: boolean;
    /** None that `opens` takes the place of this one: its buttons are pressed
     *  again and again, and what they lead to may be a picture. */
    stays?: boolean;
}

/** One tab: its name in the strip, its `RibbonGroup`s in the row. */
export const RibbonTab: ParentComponent<RibbonTabProps> = (props) => {
    const ribbon = inside(useContext(RibbonContext), 'RibbonTab');
    const id = createUniqueId();
    const contextual = 'when' in props;
    onCleanup(
        ribbon.add({
            id,
            get label() {
                return t(props.label);
            },
            contextual,
            opens: props.opens === true,
            stays: props.stays === true,
            shown: () => !contextual || props.when === true,
        }),
    );
    const isOpen = () => ribbon.open() === id;
    const [groups, setGroups] = createSignal<readonly GroupHandle[]>([]);
    const [opened, setOpened] = createSignal<GroupHandle | undefined>(undefined);
    let row!: HTMLDivElement;

    const fit = () => {
        if (!isOpen() || !row.isConnected) return;
        const room = row.clientWidth - inlineSpace(row, 'padding');
        const list = groups();
        row.dataset['measuring'] = 'words';
        const words = list.map((group) => group.measure());
        row.dataset['measuring'] = 'tight';
        const tight = list.map((group) => group.measure());
        delete row.dataset['measuring'];
        const widths = list.map((group, index) =>
            widthsOf(words[index]!, tight[index]!, group.keep),
        );
        const fits = fitGroups(room, widths);
        const taken = widths.reduce((sum, width, index) => sum + width[fits[index]!], 0);
        row.toggleAttribute('data-wrap', taken > room);
        batch(() => list.forEach((group, index) => group.setFit(fits[index]!)));
    };

    createEffect(() => {
        setOpened(undefined);
        if (!isOpen()) return;
        fit();
        const width = new ResizeObserver(fit);
        width.observe(row);
        let frame: number | undefined;
        const contents = new ResizeObserver(() => {
            frame ??= requestAnimationFrame(() => {
                frame = undefined;
                fit();
            });
        });
        for (const group of groups()) for (const part of group.parts) contents.observe(part);
        onCleanup(() => {
            width.disconnect();
            contents.disconnect();
            if (frame !== undefined) cancelAnimationFrame(frame);
        });
    });

    const api: RowApi = {
        add(group) {
            setGroups((all) => [...all, group]);
            return () => setGroups((all) => all.filter((other) => other !== group));
        },
        opened,
        setOpened: (group) => setOpened(() => group),
    };

    return (
        <div
            ref={row}
            class="nge-ribbon__row"
            role="tabpanel"
            id={id}
            aria-labelledby={`${id}-tab`}
            hidden={!isOpen()}
        >
            <PopupHost.Provider value={isOpen}>
                <RowContext.Provider value={api}>{props.children}</RowContext.Provider>
            </PopupHost.Provider>
        </div>
    );
};

export interface RibbonGroupProps {
    /** Its name: for screen readers, and on its button when it is folded. */
    label: string;
    /** The picture on that button. */
    icon: JSX.Element;
    /** The higher, the longer the group stays as it is in a narrow window. */
    keep?: number;
    /** The controls that go behind the group's "…" first. */
    more?: JSX.Element;
    /** No line between this group and the one before it. */
    joined?: boolean;
    /** For some objects of a contextual tab only. Out of sight the group stays
     *  mounted, like its tab: a restart empties the selection for a moment, and
     *  a dialog that went with the button took along what was typed in it. */
    when?: boolean;
}

/** Is `target` a plain command, after which the popover has done its work? A
 *  switch, a box, a button with a list of its own and one that is pressed
 *  again and again leave it open. */
function endsPopover(target: EventTarget | null): boolean {
    if (!(target instanceof Element)) return false;
    const item = target.closest('[role^="menuitem"]');
    if (item !== null) return !item.hasAttribute('aria-haspopup');
    const button = target.closest('button');
    if (button === null || button.closest('[role="dialog"]') !== null) return false;
    return (
        /* A dialog over the page, not a box that hangs from the button. */
        button.matches('[aria-haspopup="dialog"]:not([aria-expanded])') ||
        !button.matches('[aria-haspopup], [aria-expanded], [aria-pressed], [data-nge-again]')
    );
}

export const RibbonGroup: ParentComponent<RibbonGroupProps> = (props) => {
    const row = inside(useContext(RowContext), 'RibbonGroup');
    const tab = useContext(PopupHost);
    const inSight = () => tab?.() !== false && props.when !== false;
    const id = createUniqueId();
    const [fit, setFit] = createSignal<GroupFit>('all');
    const hasMore = 'more' in props;
    const moreOptions = () =>
        t('More {group} options', { group: t(props.label).toLowerCase() });
    let root!: HTMLDivElement;
    let body!: HTMLDivElement;
    let items!: HTMLDivElement;
    let more: HTMLDivElement | undefined;
    let fold!: HTMLButtonElement;
    let dots: HTMLButtonElement | undefined;

    const handle: GroupHandle = {
        get parts() {
            return more === undefined ? [items] : [items, more];
        },
        get keep() {
            return props.keep ?? 0;
        },
        measure() {
            const gap = parseFloat(getComputedStyle(body).columnGap) || 0;
            /* Asked here, so the row is measured anew when the group comes. */
            const shown = props.when !== false;
            const main = shown ? widthOf(items) : 0;
            const rest = shown ? widthOf(more) : 0;
            /* Nothing in it at the moment: no separator, no button. */
            root.toggleAttribute('data-empty', main + rest === 0);
            root.toggleAttribute('data-rest', rest > 0);
            return {
                main,
                more: rest === 0 ? 0 : rest + gap,
                dots: widthOf(dots) + gap,
                fold: widthOf(fold) + inlineSpace(fold, 'margin'),
                frame: inlineSpace(root, 'padding'),
            };
        },
        setFit,
    };
    onMount(() => onCleanup(row.add(handle)));

    const open = () => fit() !== 'all' && row.opened() === handle;
    const trigger = () => (fit() === 'fold' ? fold : dots);
    const popover = () => (fit() === 'fold' ? body : more);
    const close = () => {
        if (popover()?.contains(document.activeElement)) trigger()?.focus();
        row.setOpened(undefined);
    };
    const toggle = () => (open() ? close() : row.setOpened(handle));

    /* A window made wider took the group out of its popover. */
    createEffect(
        on(fit, () => row.opened() === handle && row.setOpened(undefined), { defer: true }),
    );

    createEffect(() => {
        if (!open()) return;
        const box = popover();
        if (box === undefined) return;
        onCleanup(staysInWindow(box));
        const onPointerDown = (e: PointerEvent) => {
            /* A control of the same group beside the box is outside too: the
               colours that open from it would lie under the box. */
            const at = e.target;
            if (!(at instanceof Node) || box.contains(at) || trigger()?.contains(at)) return;
            row.setOpened(undefined);
        };
        const onKey = (e: KeyboardEvent) => {
            if (e.key !== 'Escape' || e.isComposing) return;
            /* A menu or a box inside the popover closes first. */
            if (e.target instanceof Element && e.target.closest('[role="menu"], [role="dialog"]')) {
                return;
            }
            e.preventDefault();
            e.stopPropagation();
            close();
        };
        const onClick = (e: MouseEvent) => {
            /* After the command itself: its handler runs later in this task. */
            if (endsPopover(e.target)) setTimeout(() => open() && close());
        };
        document.addEventListener('pointerdown', onPointerDown, true);
        document.addEventListener('keydown', onKey, true);
        box.addEventListener('click', onClick);
        onCleanup(() => {
            document.removeEventListener('pointerdown', onPointerDown, true);
            document.removeEventListener('keydown', onKey, true);
            box.removeEventListener('click', onClick);
        });
    });

    return (
        <div
            ref={root}
            class="nge-ribbon__group"
            role="group"
            aria-label={t(props.label)}
            data-fit={fit()}
            data-open={open() ? '' : undefined}
            data-joined={props.joined ? '' : undefined}
            hidden={props.when === false}
        >
            <button
                ref={fold}
                class="nge-btn nge-ribbon__fold"
                type="button"
                aria-label={t(props.label)}
                title={t(props.label)}
                aria-expanded={open()}
                aria-controls={`${id}-body`}
                onClick={toggle}
            >
                {props.icon}
                <Chevron />
            </button>
            <div ref={body} class="nge-ribbon__body" id={`${id}-body`}>
                <div ref={items} class="nge-ribbon__items">
                    <PopupHost.Provider value={inSight}>{props.children}</PopupHost.Provider>
                </div>
                <Show when={hasMore}>
                    <button
                        ref={(el) => (dots = el)}
                        class="nge-btn nge-btn--icon nge-ribbon__dots"
                        type="button"
                        aria-label={moreOptions()}
                        title={moreOptions()}
                        aria-expanded={open()}
                        aria-controls={`${id}-more`}
                        onClick={toggle}
                    >
                        <Icon name="more" />
                    </button>
                    <div ref={(el) => (more = el)} class="nge-ribbon__more" id={`${id}-more`}>
                        <PopupHost.Provider value={inSight}>{props.more}</PopupHost.Provider>
                    </div>
                </Show>
            </div>
        </div>
    );
};
