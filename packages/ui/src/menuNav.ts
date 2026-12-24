/**
 * menuNav — the pure keyboard model behind `createMenu` (issue #682).
 *
 * Everything that DECIDES what a key does in a `role="menu"` lives here as
 * a function of plain data, so it is unit-tested without a DOM (the vitest
 * harness has none): which item a key lands on (Up / Down wrap, Home / End,
 * a letter, disabled items skipped), when a key closes the menu (Escape = this menu,
 * Tab = the whole tree), which key opens / leaves a submenu (mirrored in
 * RTL) and which key opens a menu from its trigger. `Menu.tsx` only
 * translates the outcome into focus moves and signal writes.
 */

/** What the model needs to know about one `menuitem*` element. */
export interface MenuNavItem {
    /** A disabled item is skipped by every move (it cannot take focus). */
    readonly disabled: boolean;
    /** `aria-checked="true"` — the item a menu opens on, when it has one. */
    readonly checked?: boolean;
    /** Its words: a typed letter goes to the next item that begins with it. */
    readonly label?: string;
}

export type TextDirection = 'ltr' | 'rtl';

/** The slice of a `KeyboardEvent` the model reads. */
export interface MenuKey {
    readonly key: string;
    readonly shiftKey?: boolean;
    readonly ctrlKey?: boolean;
    readonly altKey?: boolean;
    readonly metaKey?: boolean;
}

/** What a key does inside an open menu. */
export type MenuKeyOutcome =
    /** Move focus (and the roving tabindex) to `items[index]`. */
    | { readonly type: 'focus'; readonly index: number }
    /** Escape / the "back" key of a submenu: close THIS menu and return
     *  focus to its trigger. */
    | { readonly type: 'close' }
    /** Tab: close the whole tree, focus the ROOT trigger, let the browser's
     *  Tab move on from it. */
    | { readonly type: 'close-all' }
    /** Not a menu key: leave the event alone. */
    | { readonly type: 'pass' };

/** What a key does on a menu's trigger. */
export type TriggerKeyOutcome =
    | { readonly type: 'open'; readonly edge: 'first' | 'last' }
    /** Escape on a trigger whose menu is open. */
    | { readonly type: 'close' }
    | { readonly type: 'pass' };

const NONE = -1;

/** True when the key carries a modifier that makes it somebody else's
 *  shortcut (Ctrl+Down, Alt+Home, …). Shift is allowed (Shift+Tab). */
function hasShortcutModifier(k: MenuKey): boolean {
    return k.ctrlKey === true || k.altKey === true || k.metaKey === true;
}

/** The index of the first enabled item, or `-1`. */
export function firstEnabled(items: readonly MenuNavItem[]): number {
    return items.findIndex((it) => !it.disabled);
}

/** The index of the last enabled item, or `-1`. */
export function lastEnabled(items: readonly MenuNavItem[]): number {
    for (let i = items.length - 1; i >= 0; i--) {
        if (items[i]?.disabled === false) return i;
    }
    return NONE;
}

/**
 * The next enabled item from `from` in direction `step` (+1 / -1), wrapping
 * past either end. `from = -1` (nothing focused) starts at the first item
 * going down and at the last going up. `-1` when no item is enabled.
 */
export function stepEnabled(
    items: readonly MenuNavItem[],
    from: number,
    step: 1 | -1,
): number {
    const n = items.length;
    if (n === 0) return NONE;
    let i = from;
    if (i < 0 || i >= n) i = step === 1 ? n - 1 : 0;
    for (let tried = 0; tried < n; tried++) {
        i = (i + step + n) % n;
        if (items[i]?.disabled === false) return i;
    }
    return NONE;
}

/** The next enabled item behind `from`, round the end, that begins with the
 *  typed letter; `-1` when none does or `typed` is no letter. */
export function nextByLetter(
    items: readonly MenuNavItem[],
    from: number,
    typed: string,
): number {
    if ([...typed].length !== 1 || typed.trim() === '') return NONE;
    const letter = typed.toLocaleLowerCase();
    let i = from;
    for (let tried = 0; tried < items.length; tried++) {
        i = stepEnabled(items, i, 1);
        if (i < 0) return NONE;
        if (items[i]?.label?.toLocaleLowerCase().startsWith(letter)) return i;
    }
    return NONE;
}

/** Where a menu starts: at an end of its list, or (`list`) with no item yet,
 *  the way one opened by the mouse does. */
export type MenuEdge = 'first' | 'last' | 'list';

/**
 * The item a freshly opened menu focuses: from the top edge, the checked
 * (active) item when one is enabled, else the first enabled one; from the
 * bottom edge (ArrowUp on the trigger), the last enabled item. `-1` when
 * nothing can take focus — the menu element itself takes it then.
 */
export function initialIndex(items: readonly MenuNavItem[], edge: MenuEdge): number {
    if (edge === 'list') return NONE;
    if (edge === 'last') return lastEnabled(items);
    const checked = items.findIndex((it) => it.checked === true && !it.disabled);
    return checked >= 0 ? checked : firstEnabled(items);
}

/** The arrow key that opens a submenu (the one pointing away from the
 *  parent's anchor edge): Right in LTR, Left in RTL. */
export function forwardKey(direction: TextDirection): 'ArrowRight' | 'ArrowLeft' {
    return direction === 'rtl' ? 'ArrowLeft' : 'ArrowRight';
}

/** The arrow key that leaves a submenu back to its parent item. */
export function backKey(direction: TextDirection): 'ArrowRight' | 'ArrowLeft' {
    return direction === 'rtl' ? 'ArrowRight' : 'ArrowLeft';
}

export interface MenuKeyContext {
    /** The items this menu OWNS, in DOM order (a nested menu's are not in it). */
    readonly items: readonly MenuNavItem[];
    /** Index of the focused item, `-1` when focus is on the menu itself. */
    readonly active: number;
    readonly direction: TextDirection;
    /** True for a menu opened from an item of another menu. */
    readonly isSubmenu: boolean;
}

/** What `key` does while the menu described by `ctx` has focus. */
export function menuKeyOutcome(k: MenuKey, ctx: MenuKeyContext): MenuKeyOutcome {
    if (k.key === 'Tab') return { type: 'close-all' };
    if (hasShortcutModifier(k)) return { type: 'pass' };
    switch (k.key) {
        case 'ArrowDown': {
            const index = stepEnabled(ctx.items, ctx.active, 1);
            return index < 0 ? { type: 'pass' } : { type: 'focus', index };
        }
        case 'ArrowUp': {
            const index = stepEnabled(ctx.items, ctx.active, -1);
            return index < 0 ? { type: 'pass' } : { type: 'focus', index };
        }
        case 'Home': {
            const index = firstEnabled(ctx.items);
            return index < 0 ? { type: 'pass' } : { type: 'focus', index };
        }
        case 'End': {
            const index = lastEnabled(ctx.items);
            return index < 0 ? { type: 'pass' } : { type: 'focus', index };
        }
        case 'Escape':
            return { type: 'close' };
        default: {
            if (ctx.isSubmenu && k.key === backKey(ctx.direction)) {
                return { type: 'close' };
            }
            const index = nextByLetter(ctx.items, ctx.active, k.key);
            return index < 0 ? { type: 'pass' } : { type: 'focus', index };
        }
    }
}

export interface TriggerKeyContext {
    /** Is the trigger's menu open right now? */
    readonly open: boolean;
    readonly direction: TextDirection;
    /** True when the trigger is itself an item of another menu. */
    readonly isSubmenuTrigger: boolean;
}

/**
 * What `key` does on a menu's trigger. Enter / Space are NOT handled here:
 * the trigger is a native button, so they click it, and the click toggles.
 * A root trigger opens on ArrowDown (first item) / ArrowUp (last item); a
 * submenu trigger — an item of the parent menu, where Up / Down belong to
 * the parent — opens only on the forward arrow.
 */
export function triggerKeyOutcome(
    k: MenuKey,
    ctx: TriggerKeyContext,
): TriggerKeyOutcome {
    if (hasShortcutModifier(k) || k.shiftKey === true) return { type: 'pass' };
    if (ctx.isSubmenuTrigger) {
        return k.key === forwardKey(ctx.direction)
            ? { type: 'open', edge: 'first' }
            : { type: 'pass' };
    }
    switch (k.key) {
        case 'ArrowDown':
            return { type: 'open', edge: 'first' };
        case 'ArrowUp':
            return { type: 'open', edge: 'last' };
        case 'Escape':
            return ctx.open ? { type: 'close' } : { type: 'pass' };
        default:
            return { type: 'pass' };
    }
}
