/**
 * createMenu — the ONE menu primitive of the shelf (issue #682), the way
 * `Dialog.tsx` is the one modal. A `role="menu"` popup promises the
 * keyboard model of a menu; this owns it so no component re-implements a
 * piece of it (the audit found five menus with none of it).
 *
 * What a menu built on it does:
 *   - the trigger carries `aria-haspopup="menu"` / `aria-expanded` /
 *     `aria-controls`; the list is named by its trigger (`aria-labelledby`);
 *   - opening (click, Enter, Space, ArrowDown on the trigger) moves focus
 *     into the list: the checked item when there is one, else the first
 *     enabled one (ArrowUp on the trigger: the last); a list with nothing
 *     enabled takes focus itself so Escape still works;
 *   - ArrowUp / ArrowDown / Home / End and the letter an item begins with move
 *     focus through the ENABLED items (wrapping) and the roving `tabindex`
 *     follows (exactly one item is 0);
 *   - Escape closes and gives the focus back to who had it when the menu
 *     opened: the trigger (opened with the keys), or the document (with the
 *     mouse, which takes nothing from it, issue #1155); a submenu to its item
 *     of the parent. Tab closes the whole tree, focuses the root trigger and
 *     lets the browser's Tab move on;
 *   - a submenu (`parent` option) opens on the forward arrow (Right in LTR,
 *     Left in RTL), leaves on the back arrow, and closes when its parent's
 *     focus moves to another item or the parent closes;
 *   - a press outside the list and the trigger closes WITHOUT taking focus
 *     (the press decides where focus goes). There is deliberately no
 *     `mouseleave` dismissal and no `focusout` dismissal: the shell's hidden
 *     input re-grabs focus on `pointerup`, i.e. BEFORE the click of a menu
 *     item, so a `focusout` close would unmount the item mid-click.
 *   - a choice hands the focus back the same way, unless it moved to
 *     somewhere outside the menu already (after a mouse click that is the
 *     editor's input, so typing continues);
 *   - a menu goes with the row of the ribbon it hangs from (`popupHost.ts`).
 *
 * The decisions (which key lands where) are the pure `menuNav.ts`; this file
 * only turns them into focus moves and a signal write.
 *
 * Usage — spread `trigger` / `list` onto the elements you own:
 *
 *   const menu = createMenu();
 *   <button class="…" {...menu.trigger}>Menu</button>
 *   <Show when={menu.open()}>
 *     <ul class="…" {...menu.list}>
 *       <li role="none"><button role="menuitem" onClick={…}>Item</button></li>
 *     </ul>
 *   </Show>
 *
 * A menu that no button opens (the page's own, issue #1185) says in `free`
 * what the button says for the others.
 *
 * Items are any descendants with `role` `menuitem` / `menuitemradio` /
 * `menuitemcheckbox` that belong to THIS list (items of a nested submenu
 * list belong to that one). Disabled items are skipped by every move.
 */
import {
    createEffect,
    createSignal,
    createUniqueId,
    on,
    onCleanup,
    type Accessor,
} from 'solid-js';
import { staysInWindow } from './keepInWindow';
import {
    initialIndex,
    menuKeyOutcome,
    triggerKeyOutcome,
    type MenuEdge,
    type MenuNavItem,
    type TextDirection,
} from './menuNav';
import { closeWithHost } from './popupHost';

export interface MenuOptions {
    /** The menu this one is a submenu of: its trigger is an item of that
     *  menu's list. Closing the parent closes this one. */
    parent?: MenuController;
    /** Puts the list where it belongs once it is in the page. Default: its
     *  stylesheet does, and it stays inside the window. */
    place?: (list: HTMLElement) => void;
    /** No button opens it: its name, and who has the keys once it is closed. */
    free?: { label: () => string; returnFocus: () => void };
}

export interface CloseOptions {
    /** Give the focus back; `'trigger'`: to the trigger, whoever had it.
     *  Default: only when focus is inside the menu, on the trigger, or lost to
     *  `<body>` (i.e. not already somewhere else). */
    restoreFocus?: boolean | 'trigger';
}

/** Props to spread onto the trigger element (a `<button>`). */
export interface MenuTriggerProps {
    ref: (el: HTMLElement) => void;
    'aria-haspopup': 'menu';
    readonly 'aria-expanded': boolean;
    readonly 'aria-controls': string | undefined;
    onClick: () => void;
    onKeyDown: (e: KeyboardEvent) => void;
}

/** Props to spread onto the popup list element. */
export interface MenuListProps {
    ref: (el: HTMLElement) => void;
    id: string;
    role: 'menu';
    tabIndex: -1;
    readonly 'aria-labelledby': string | undefined;
    readonly 'aria-label': string | undefined;
    onKeyDown: (e: KeyboardEvent) => void;
    onFocusIn: (e: FocusEvent) => void;
}

export interface MenuController {
    /** Is the list open (mounted)? Drive a `<Show>` with it. */
    readonly open: Accessor<boolean>;
    /** Open and focus an item (`first`: the checked / first one), or the list
     *  itself. */
    openMenu(edge?: MenuEdge): void;
    /** Close this menu (and every submenu of it). */
    close(options?: CloseOptions): void;
    toggle(): void;
    readonly trigger: MenuTriggerProps;
    readonly list: MenuListProps;
    /** Internal — the submenu registry a child adds itself to. */
    adopt(child: MenuController): () => void;
    /** The outermost menu of this tree (itself when it is one). */
    root(): MenuController;
    /** Internal — no button opens it. */
    readonly isFree: boolean;
}

const ITEM_SELECTOR =
    '[role="menuitem"], [role="menuitemradio"], [role="menuitemcheckbox"]';

/** The items that belong to `list` itself, in DOM order. */
function ownedItems(list: HTMLElement): HTMLElement[] {
    return Array.from(list.querySelectorAll<HTMLElement>(ITEM_SELECTOR)).filter(
        (el) => el.closest('[role="menu"]') === list,
    );
}

/** The arrow keys pass an item that hangs off the one before it
 *  (`data-nge-beside`): the forward arrow opens its list from there. */
function toNavItem(el: HTMLElement): MenuNavItem {
    return {
        disabled:
            el.hasAttribute('disabled') ||
            el.getAttribute('aria-disabled') === 'true' ||
            el.dataset['ngeBeside'] !== undefined,
        checked: el.getAttribute('aria-checked') === 'true',
        /* Without the mark in front of a row that is on. */
        label: (el.textContent ?? '').replace(/^[^\p{L}\p{N}]+/u, ''),
    };
}

/** Exactly one item is in the tab sequence (`active`, or the first enabled
 *  one while nothing is focused). */
function syncRoving(items: readonly HTMLElement[], active: HTMLElement | undefined) {
    const fallback = active ?? items.find((el) => !toNavItem(el).disabled);
    for (const el of items) el.tabIndex = el === fallback ? 0 : -1;
}

function directionOf(el: Element | undefined): TextDirection {
    return el !== undefined && getComputedStyle(el).direction === 'rtl' ? 'rtl' : 'ltr';
}

/** A list the window would cut off opens towards the other side
 *  (`data-flip`, laid out by the list's own stylesheet), and where neither
 *  side has the room it moves in. Before the focus moves: focusing an item
 *  outside the window scrolls the shell. */
function openTowardsRoom(list: HTMLElement): () => void {
    const { left, right } = list.getBoundingClientRect();
    const cut =
        directionOf(list) === 'rtl' ? left < 0 : right > document.documentElement.clientWidth;
    if (cut) list.dataset['flip'] = '';
    return staysInWindow(list);
}

export function createMenu(options: MenuOptions = {}): MenuController {
    const [open, setOpenSignal] = createSignal(false);
    const listId = createUniqueId();
    const { parent, free } = options;
    let triggerEl: HTMLElement | undefined;
    let listEl: HTMLElement | undefined;
    let pendingEdge: MenuEdge = 'first';
    /* Who had the focus when it opened. */
    let before: Element | null = null;
    const children = new Set<MenuController>();

    const focusInitial = (edge: MenuEdge) => {
        if (!listEl) return;
        const items = ownedItems(listEl);
        const index = initialIndex(items.map(toNavItem), edge);
        const target = index >= 0 ? items[index] : undefined;
        syncRoving(items, target);
        (target ?? listEl).focus();
    };

    const closeChildren = () => {
        for (const child of children) child.close({ restoreFocus: false });
    };

    const focusIsInsideOrLost = (): boolean => {
        const a = document.activeElement;
        return (
            a === null ||
            a === document.body ||
            a === triggerEl ||
            (listEl !== undefined && listEl.contains(a))
        );
    };

    const close = (o?: CloseOptions) => {
        if (!open()) return;
        const restore = o?.restoreFocus ?? focusIsInsideOrLost();
        /* Focus first, then unmount: the list's focused item must not be
           what disappears from under the browser's focus. */
        if (restore) {
            if (free) free.returnFocus();
            else {
                const had = restore === 'trigger' || before === document.body ? null : before;
                const to = had instanceof HTMLElement && had.isConnected ? had : triggerEl;
                to?.focus({ preventScroll: true });
            }
        }
        setOpenSignal(false);
    };

    const openMenu = (edge: MenuEdge = 'first') => {
        if (open()) {
            focusInitial(edge);
            return;
        }
        pendingEdge = edge;
        before = parent ? null : document.activeElement;
        setOpenSignal(true);
    };

    const toggle = () => (open() ? close() : openMenu('first'));
    closeWithHost(() => close({ restoreFocus: false }));

    /* While open: focus the starting item once the list is in the DOM, and
       dismiss on a press outside. The effect runs after the render that
       mounted the list (like Dialog's trap), so `listEl` is set. */
    createEffect(
        /* `on`: moving the focus runs other people's listeners in here, and what
           they read is not this effect's. Run again, it would forget the list. */
        on(open, (shown) => {
            if (!shown) return;
            const edge = pendingEdge;
            pendingEdge = 'first';
            if (listEl) {
                if (options.place) options.place(listEl);
                else onCleanup(openTowardsRoom(listEl));
            }
            focusInitial(edge);
            const onPointerDown = (e: PointerEvent) => {
                const t = e.target;
                if (!(t instanceof Node)) return;
                if (listEl?.contains(t) || triggerEl?.contains(t)) return;
                close({ restoreFocus: false });
            };
            document.addEventListener('pointerdown', onPointerDown, true);
            onCleanup(() => {
                document.removeEventListener('pointerdown', onPointerDown, true);
                listEl = undefined;
            });
        }),
    );

    /* A submenu never outlives its parent's list. */
    if (parent) {
        createEffect(
            on(
                parent.open,
                (isOpen) => {
                    if (!isOpen) setOpenSignal(false);
                },
                { defer: true },
            ),
        );
    }

    const onListKeyDown = (e: KeyboardEvent) => {
        if (!listEl) return;
        /* Keys typed inside a nested list belong to that list's handler. */
        const target = e.target;
        if (!(target instanceof Element) || target.closest('[role="menu"]') !== listEl) {
            return;
        }
        /* What is typed into a box in the list stays there. */
        if (e.key.length === 1 && target.matches('input, textarea, select')) return;
        const items = ownedItems(listEl);
        const outcome = menuKeyOutcome(e, {
            items: items.map(toNavItem),
            active: items.findIndex((el) => el === document.activeElement),
            direction: directionOf(listEl),
            isSubmenu: parent !== undefined,
        });
        switch (outcome.type) {
            case 'focus': {
                e.preventDefault();
                e.stopPropagation();
                const next = items[outcome.index];
                /* The focus leaves the item a submenu hangs off. */
                closeChildren();
                syncRoving(items, next);
                next?.focus();
                break;
            }
            case 'close':
                e.preventDefault();
                e.stopPropagation();
                close({ restoreFocus: true });
                break;
            case 'close-all': {
                /* No preventDefault: Tab continues from the root trigger.
                   Without one the keys are back where they were. */
                const root = controller.root();
                if (root.isFree) e.preventDefault();
                root.close({ restoreFocus: 'trigger' });
                break;
            }
            case 'pass':
                break;
        }
    };

    const onListFocusIn = (e: FocusEvent) => {
        if (!listEl || !(e.target instanceof HTMLElement)) return;
        const items = ownedItems(listEl);
        if (items.includes(e.target)) syncRoving(items, e.target);
    };

    const onTriggerKeyDown = (e: KeyboardEvent) => {
        const outcome = triggerKeyOutcome(e, {
            open: open(),
            direction: directionOf(triggerEl),
            isSubmenuTrigger: parent !== undefined,
        });
        if (outcome.type === 'open') {
            e.preventDefault();
            e.stopPropagation();
            openMenu(outcome.edge);
        } else if (outcome.type === 'close') {
            e.preventDefault();
            e.stopPropagation();
            close({ restoreFocus: true });
        }
    };

    const trigger: MenuTriggerProps = {
        ref: (el) => {
            triggerEl = el;
            if (!el.id) el.id = `${listId}-trigger`;
        },
        'aria-haspopup': 'menu',
        get 'aria-expanded'() {
            return open();
        },
        get 'aria-controls'() {
            return open() ? listId : undefined;
        },
        onClick: toggle,
        onKeyDown: onTriggerKeyDown,
    };

    const list: MenuListProps = {
        ref: (el) => {
            listEl = el;
        },
        id: listId,
        role: 'menu',
        tabIndex: -1,
        get 'aria-labelledby'() {
            return triggerEl?.id || undefined;
        },
        get 'aria-label'() {
            return free?.label();
        },
        onKeyDown: onListKeyDown,
        onFocusIn: onListFocusIn,
    };

    const controller: MenuController = {
        open,
        openMenu,
        close,
        toggle,
        trigger,
        list,
        adopt(child) {
            children.add(child);
            return () => children.delete(child);
        },
        root: () => (parent ? parent.root() : controller),
        isFree: free !== undefined,
    };

    if (parent) onCleanup(parent.adopt(controller));
    return controller;
}
