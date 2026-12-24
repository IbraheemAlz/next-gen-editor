/* Issue #682 — the menu keyboard model, as a pure function of plain data
 * (the vitest harness has no DOM). `createMenu` only turns these outcomes
 * into focus moves; every rule a menu promises is decided here. */
import { describe, expect, it } from 'vitest';
import {
    backKey,
    firstEnabled,
    forwardKey,
    initialIndex,
    lastEnabled,
    menuKeyOutcome,
    nextByLetter,
    stepEnabled,
    triggerKeyOutcome,
    type MenuKeyContext,
    type MenuNavItem,
} from './menuNav';

const on = (checked = false): MenuNavItem => ({ disabled: false, checked });
const off: MenuNavItem = { disabled: true };

const ctx = (over: Partial<MenuKeyContext> = {}): MenuKeyContext => ({
    items: [on(), on(), on()],
    active: 0,
    direction: 'ltr',
    isSubmenu: false,
    ...over,
});

describe('stepEnabled', () => {
    it('moves down and wraps past the last item', () => {
        const items = [on(), on(), on()];
        expect(stepEnabled(items, 0, 1)).toBe(1);
        expect(stepEnabled(items, 2, 1)).toBe(0);
    });

    it('moves up and wraps past the first item', () => {
        const items = [on(), on(), on()];
        expect(stepEnabled(items, 2, -1)).toBe(1);
        expect(stepEnabled(items, 0, -1)).toBe(2);
    });

    it('skips disabled items, including across the wrap', () => {
        const items = [on(), off, on(), off];
        expect(stepEnabled(items, 0, 1)).toBe(2);
        expect(stepEnabled(items, 2, 1)).toBe(0);
        expect(stepEnabled(items, 0, -1)).toBe(2);
    });

    it('with nothing focused, down starts at the first and up at the last', () => {
        const items = [off, on(), on(), off];
        expect(stepEnabled(items, -1, 1)).toBe(1);
        expect(stepEnabled(items, -1, -1)).toBe(2);
    });

    it('stays put on a lone enabled item and answers -1 for none', () => {
        expect(stepEnabled([off, on(), off], 1, 1)).toBe(1);
        expect(stepEnabled([off, off], 0, 1)).toBe(-1);
        expect(stepEnabled([], -1, 1)).toBe(-1);
    });
});

describe('first / last / initial item', () => {
    it('first and last skip disabled items', () => {
        const items = [off, on(), on(), off];
        expect(firstEnabled(items)).toBe(1);
        expect(lastEnabled(items)).toBe(2);
        expect(firstEnabled([off])).toBe(-1);
        expect(lastEnabled([off])).toBe(-1);
    });

    it('a menu opens on its checked item, else its first enabled one', () => {
        expect(initialIndex([on(), on(true), on()], 'first')).toBe(1);
        expect(initialIndex([off, on(), on()], 'first')).toBe(1);
    });

    it('a disabled checked item is not an entry point', () => {
        expect(initialIndex([on(), { disabled: true, checked: true }], 'first')).toBe(0);
    });

    it('opened from the bottom edge, the last enabled item wins over a checked one', () => {
        expect(initialIndex([on(true), on(), off], 'last')).toBe(1);
    });

    it('nothing enabled: -1, so the menu itself takes focus', () => {
        expect(initialIndex([off, off], 'first')).toBe(-1);
        expect(initialIndex([], 'last')).toBe(-1);
    });
});

describe('menuKeyOutcome', () => {
    it('ArrowDown / ArrowUp rove through the items', () => {
        expect(menuKeyOutcome({ key: 'ArrowDown' }, ctx({ active: 0 }))).toEqual({
            type: 'focus',
            index: 1,
        });
        expect(menuKeyOutcome({ key: 'ArrowUp' }, ctx({ active: 0 }))).toEqual({
            type: 'focus',
            index: 2,
        });
    });

    it('Home / End jump to the first / last enabled item', () => {
        const items = [off, on(), on(), on(), off];
        expect(menuKeyOutcome({ key: 'Home' }, ctx({ items, active: 3 }))).toEqual({
            type: 'focus',
            index: 1,
        });
        expect(menuKeyOutcome({ key: 'End' }, ctx({ items, active: 1 }))).toEqual({
            type: 'focus',
            index: 3,
        });
    });

    it('with focus on the menu itself, ArrowDown lands on the first item', () => {
        expect(menuKeyOutcome({ key: 'ArrowDown' }, ctx({ active: -1 }))).toEqual({
            type: 'focus',
            index: 0,
        });
    });

    it('a menu with nothing enabled passes every movement key', () => {
        const items = [off, off];
        for (const key of ['ArrowDown', 'ArrowUp', 'Home', 'End']) {
            expect(menuKeyOutcome({ key }, ctx({ items, active: -1 }))).toEqual({
                type: 'pass',
            });
        }
    });

    it('Escape closes this menu; Tab closes the whole tree', () => {
        expect(menuKeyOutcome({ key: 'Escape' }, ctx())).toEqual({ type: 'close' });
        expect(menuKeyOutcome({ key: 'Tab' }, ctx())).toEqual({ type: 'close-all' });
        expect(menuKeyOutcome({ key: 'Tab', shiftKey: true }, ctx())).toEqual({
            type: 'close-all',
        });
    });

    it('Enter, Space and printable keys are left to the native button', () => {
        for (const key of ['Enter', ' ', 'a', 'F2', 'PageDown']) {
            expect(menuKeyOutcome({ key }, ctx())).toEqual({ type: 'pass' });
        }
    });

    it('a key with Ctrl / Alt / Meta is somebody else\'s shortcut', () => {
        for (const mod of ['ctrlKey', 'altKey', 'metaKey'] as const) {
            expect(menuKeyOutcome({ key: 'ArrowDown', [mod]: true }, ctx())).toEqual({
                type: 'pass',
            });
        }
    });

    it('the back arrow closes a submenu and means nothing in a root menu', () => {
        expect(
            menuKeyOutcome({ key: 'ArrowLeft' }, ctx({ isSubmenu: true })),
        ).toEqual({ type: 'close' });
        expect(menuKeyOutcome({ key: 'ArrowLeft' }, ctx({ isSubmenu: false }))).toEqual({
            type: 'pass',
        });
        /* The forward arrow never closes: it opens a deeper submenu from the
           item's own trigger handler. */
        expect(
            menuKeyOutcome({ key: 'ArrowRight' }, ctx({ isSubmenu: true })),
        ).toEqual({ type: 'pass' });
    });

    it('mirrors the back arrow in RTL', () => {
        expect(
            menuKeyOutcome({ key: 'ArrowRight' }, ctx({ isSubmenu: true, direction: 'rtl' })),
        ).toEqual({ type: 'close' });
        expect(
            menuKeyOutcome({ key: 'ArrowLeft' }, ctx({ isSubmenu: true, direction: 'rtl' })),
        ).toEqual({ type: 'pass' });
    });
});

describe('forward / back keys', () => {
    it('are each other\'s mirror and flip with the direction', () => {
        expect(forwardKey('ltr')).toBe('ArrowRight');
        expect(backKey('ltr')).toBe('ArrowLeft');
        expect(forwardKey('rtl')).toBe('ArrowLeft');
        expect(backKey('rtl')).toBe('ArrowRight');
    });
});

describe('triggerKeyOutcome', () => {
    const root = { open: false, direction: 'ltr', isSubmenuTrigger: false } as const;
    const sub = { open: false, direction: 'ltr', isSubmenuTrigger: true } as const;

    it('ArrowDown opens on the first item, ArrowUp on the last', () => {
        expect(triggerKeyOutcome({ key: 'ArrowDown' }, root)).toEqual({
            type: 'open',
            edge: 'first',
        });
        expect(triggerKeyOutcome({ key: 'ArrowUp' }, root)).toEqual({
            type: 'open',
            edge: 'last',
        });
    });

    it('Enter and Space are the native button\'s (its click toggles)', () => {
        expect(triggerKeyOutcome({ key: 'Enter' }, root)).toEqual({ type: 'pass' });
        expect(triggerKeyOutcome({ key: ' ' }, root)).toEqual({ type: 'pass' });
    });

    it('Escape closes an open menu from its trigger and passes when closed', () => {
        expect(triggerKeyOutcome({ key: 'Escape' }, { ...root, open: true })).toEqual({
            type: 'close',
        });
        expect(triggerKeyOutcome({ key: 'Escape' }, root)).toEqual({ type: 'pass' });
    });

    it('a submenu trigger opens only on the forward arrow (Up / Down are the parent\'s)', () => {
        expect(triggerKeyOutcome({ key: 'ArrowRight' }, sub)).toEqual({
            type: 'open',
            edge: 'first',
        });
        expect(triggerKeyOutcome({ key: 'ArrowDown' }, sub)).toEqual({ type: 'pass' });
        expect(triggerKeyOutcome({ key: 'ArrowLeft' }, sub)).toEqual({ type: 'pass' });
        expect(
            triggerKeyOutcome({ key: 'ArrowLeft' }, { ...sub, direction: 'rtl' }),
        ).toEqual({ type: 'open', edge: 'first' });
    });

    it('a modified arrow does not open', () => {
        expect(triggerKeyOutcome({ key: 'ArrowDown', altKey: true }, root)).toEqual({
            type: 'pass',
        });
        expect(triggerKeyOutcome({ key: 'ArrowDown', shiftKey: true }, root)).toEqual({
            type: 'pass',
        });
    });
});

describe('a typed letter (issue #1185)', () => {
    const named = (label: string, disabled = false): MenuNavItem => ({ label, disabled });
    const items = [
        named('Cut', true),
        named('Copy'),
        named('Paste'),
        named('Paste as text only'),
        named('لصق'),
    ];

    it('goes to the next item that begins with it, round the end, past the grey ones', () => {
        expect(nextByLetter(items, -1, 'c')).toBe(1);
        expect(nextByLetter(items, 1, 'C')).toBe(1);
        expect(nextByLetter(items, -1, 'p')).toBe(2);
        expect(nextByLetter(items, 2, 'p')).toBe(3);
        expect(nextByLetter(items, 3, 'p')).toBe(2);
        expect(nextByLetter(items, 0, 'ل')).toBe(4);
    });

    it('is nothing when none begins with it, and for a key that is no letter', () => {
        expect(nextByLetter(items, 0, 'x')).toBe(-1);
        expect(nextByLetter(items, 0, ' ')).toBe(-1);
        expect(nextByLetter(items, 0, 'F10')).toBe(-1);
        expect(nextByLetter([named('Cut', true)], -1, 'c')).toBe(-1);
    });

    it('moves the focus in an open menu; with Ctrl it is somebody else\'s key', () => {
        const open = ctx({ items, active: -1 });
        expect(menuKeyOutcome({ key: 'p' }, open)).toEqual({ type: 'focus', index: 2 });
        expect(menuKeyOutcome({ key: 'p', ctrlKey: true }, open)).toEqual({ type: 'pass' });
        expect(menuKeyOutcome({ key: 'x' }, open)).toEqual({ type: 'pass' });
    });
});

describe('a menu opened with the mouse', () => {
    it('starts on no item, and the arrows go on from the ends', () => {
        const items = [on(true), on(), on()];
        expect(initialIndex(items, 'list')).toBe(-1);
        const open = ctx({ items, active: -1 });
        expect(menuKeyOutcome({ key: 'ArrowDown' }, open)).toEqual({ type: 'focus', index: 0 });
        expect(menuKeyOutcome({ key: 'ArrowUp' }, open)).toEqual({ type: 'focus', index: 2 });
    });
});
