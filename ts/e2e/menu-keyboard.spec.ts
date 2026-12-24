import { test, expect, type Locator, type Page } from '@playwright/test';
import { boot, ribbonTool } from './helpers/editor';

/* Issue #682 - the shelf's menus declare `role="menu"` / `menuitem`, so a
   screen-reader or keyboard user expects the menu keyboard model. They had
   none: no arrow keys, no focus move on open, no Escape, and Styles closed
   on `mouseleave`. They now share ONE primitive (`createMenu`).

   HOW THE SPEC DRIVES THEM. Everything after the trigger holds focus is a
   real key press through `page.keyboard` (Enter, arrows, Home / End, Escape,
   Tab): the primitive's behaviour IS the keyboard path, so there is nothing
   to burst. `locator.focus()` only stands in for "the user Tabbed to the
   trigger" (walking the whole toolbar with Tab would test the toolbar order,
   not the menu). Mouse steps use real pointer events. */

/** The element that holds focus, described for an assertion message. */
async function focusedName(page: Page): Promise<string> {
    return page.evaluate(() => {
        const a = document.activeElement;
        if (!a) return '<none>';
        return `${a.tagName.toLowerCase()}[role=${a.getAttribute('role') ?? ''}] ${(a.getAttribute('aria-label') ?? a.textContent ?? '').trim().slice(0, 40)}`;
    });
}

/** The `tabindex` of every item the list OWNS (a nested list's are its own). */
async function tabIndexes(list: Locator): Promise<number[]> {
    return list.evaluate((el) =>
        Array.from(el.querySelectorAll<HTMLElement>('[role^="menuitem"]'))
            .filter((item) => item.closest('[role="menu"]') === el)
            .map((item) => item.tabIndex),
    );
}

test('#682 File menu: open with Enter, arrows rove, submenus follow the arrows, Escape returns focus', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.locator('.nge-fm__trigger');
    await expect(trigger).toHaveAttribute('aria-haspopup', 'menu');
    await expect(trigger).toHaveAttribute('aria-expanded', 'false');

    await trigger.focus();
    await page.keyboard.press('Enter');
    await expect(trigger).toHaveAttribute('aria-expanded', 'true');
    const root = page.locator('.nge-fm > .nge-fm__menu');
    await expect(root).toBeVisible();
    /* The list is named by its trigger and the trigger controls the list. */
    expect(await root.getAttribute('aria-labelledby')).toBe(await trigger.getAttribute('id'));
    expect(await trigger.getAttribute('aria-controls')).toBe(await root.getAttribute('id'));

    /* Issues #399 / #849 / #937 - Word's order: New, Open, Save, Encrypt, Print
       (and whether with its background colors), Export, Close. */
    const names = [/^New/, /^Open/, /^Save/, /^Encrypt/, /^Print…/, /^Export/, /^Close/];
    const items = names.map((name) => page.getByRole('menuitem', { name }));
    items.splice(5, 0, page.getByRole('menuitemcheckbox', { name: /^Print background/ }));
    const [first, second, exportItem, last] = [items[0]!, items[1]!, items[6]!, items[7]!];

    /* Opening moved focus into the list: the first item. */
    await expect(first, await focusedName(page)).toBeFocused();
    /* Roving tabindex: exactly one item is in the tab sequence. */
    expect(await tabIndexes(root)).toEqual([0, -1, -1, -1, -1, -1, -1, -1]);

    await page.keyboard.press('ArrowDown');
    await expect(second).toBeFocused();
    expect(await tabIndexes(root)).toEqual([-1, 0, -1, -1, -1, -1, -1, -1]);
    for (const item of items.slice(2)) {
        await page.keyboard.press('ArrowDown');
        await expect(item).toBeFocused();
    }
    /* Wraps past the last item, and back past the first. */
    await page.keyboard.press('ArrowDown');
    await expect(first).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(last).toBeFocused();
    await page.keyboard.press('Home');
    await expect(first).toBeFocused();
    await page.keyboard.press('End');
    await expect(last).toBeFocused();

    /* Right opens the Export submenu and lands on its first item. */
    await page.keyboard.press('ArrowUp');
    await expect(exportItem).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(exportItem).toHaveAttribute('aria-expanded', 'true');
    const pdf = page.getByRole('menuitem', { name: /^PDF/ });
    const html = page.getByRole('menuitem', { name: /^HTML/ });
    const plain = page.getByRole('menuitem', { name: /^Plain Text/ });
    await expect(pdf).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(html).toBeFocused();
    await page.keyboard.press('End');
    await expect(plain).toBeFocused();
    await page.keyboard.press('Home');
    await expect(pdf).toBeFocused();

    /* ... and a second level (PDF conformances). Left leaves ONE level. */
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('menuitem', { name: /PDF\/A-1b/ })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: /PDF\/A-2u/ })).toBeFocused();
    await page.keyboard.press('ArrowLeft');
    await expect(pdf).toBeFocused();
    await expect(pdf).toHaveAttribute('aria-expanded', 'false');
    await expect(page.getByRole('menuitem', { name: /PDF\/A-1b/ })).toHaveCount(0);

    /* Escape closes the innermost open menu only, focus on its trigger. */
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('menuitem', { name: /PDF\/A-1b/ })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(pdf).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(exportItem).toBeFocused();
    await expect(root).toBeVisible();
    await expect(plain).toHaveCount(0);

    /* Escape on the root list closes it and returns focus to the trigger. */
    await page.keyboard.press('Escape');
    await expect(root).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await expect(trigger).toHaveAttribute('aria-expanded', 'false');
});

test('#682 File menu: ArrowUp on the trigger opens on the last item; Tab closes the whole tree and moves on', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.locator('.nge-fm__trigger');
    await trigger.focus();
    await page.keyboard.press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: /^Close/ })).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: /^Export/ })).toBeFocused();

    /* Tab from inside a nested submenu closes every level. */
    await page.keyboard.press('ArrowRight');
    await expect(page.getByRole('menuitem', { name: /^PDF/ })).toBeFocused();
    await page.keyboard.press('Tab');
    await expect(page.locator('.nge-fm__menu')).toHaveCount(0);
    await expect(trigger).toHaveAttribute('aria-expanded', 'false');
    /* Tab continued from the trigger: focus is on the NEXT control, not the
       trigger and not lost to <body>. */
    await expect(trigger).not.toBeFocused();
    expect(await page.evaluate(() => document.activeElement?.tagName)).not.toBe('BODY');

    /* Shift+Tab closes too, and goes the other way. */
    await trigger.focus();
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: /^New/ })).toBeFocused();
    await page.keyboard.press('Shift+Tab');
    await expect(page.locator('.nge-fm__menu')).toHaveCount(0);
    await expect(trigger).not.toBeFocused();
});

test('#682 File menu: an item picked with Enter closes the menu and focus returns to the trigger', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.locator('.nge-fm__trigger');
    await trigger.focus();
    await page.keyboard.press('Enter');
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: /^Save/ })).toBeFocused();
    const download = page.waitForEvent('download');
    await page.keyboard.press('Enter');
    await download;
    await expect(page.locator('.nge-fm__menu')).toHaveCount(0);
    await expect(trigger).toBeFocused();
});

test('#682 Styles menu: keyboard-only, active item first, Enter applies, Escape returns focus, no mouseleave close', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.getByRole('button', { name: 'Paragraph style' });
    await expect(trigger).toBeEnabled();
    await expect(trigger).toHaveAttribute('aria-haspopup', 'menu');

    await trigger.focus();
    await page.keyboard.press('Enter');
    const menu = page.locator('.nge-styles__menu');
    await expect(menu).toBeVisible();
    await expect(trigger).toHaveAttribute('aria-expanded', 'true');
    /* Opens on the active (checked) style: Normal. */
    const normal = page.getByRole('menuitemradio', { name: 'Normal' });
    await expect(normal, await focusedName(page)).toBeFocused();
    await expect(normal).toHaveAttribute('aria-checked', 'true');

    /* Issue #658 — the seeded document defines no style: the menu offers
       Word's latent built-ins (Normal, No Spacing, Heading 1-3, Title, ...),
       and ArrowDown goes style to style. */
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitemradio', { name: 'No Spacing' })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    const h1 = page.getByRole('menuitemradio', { name: 'Heading 1' });
    await expect(h1).toBeFocused();

    /* Enter applies, closes, and hands focus back to the trigger. */
    await page.keyboard.press('Enter');
    await expect(menu).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await expect(trigger).toContainText('Heading 1');

    /* Reopening lands on the NEW active item, not the first. */
    await page.keyboard.press('ArrowDown');
    await expect(h1).toBeFocused();
    await expect(h1).toHaveAttribute('aria-checked', 'true');
    /* Escape closes without applying anything and returns focus. */
    await page.keyboard.press('ArrowDown');
    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await expect(trigger).toContainText('Heading 1');

    /* ArrowUp opens on the last item (#1298). */
    await page.keyboard.press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: 'Create a style…' })).toBeFocused();
    await page.keyboard.press('Escape');
    await expect(trigger).toBeFocused();
});

test('#682 Styles menu: a pointer drifting off the list does not close it; a press outside does', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.getByRole('button', { name: 'Paragraph style' });
    await expect(trigger).toBeEnabled();
    await trigger.click();
    const menu = page.locator('.nge-styles__menu');
    await expect(menu).toBeVisible();
    /* A click opens it with focus inside as well. */
    await expect(page.getByRole('menuitemradio', { name: 'Normal' })).toBeFocused();

    const box = (await menu.boundingBox())!;
    await page.clock.install();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width + 120, box.y + box.height + 200, { steps: 6 });
    /* Nor a moment later. */
    await page.clock.runFor(1_000);
    await expect(menu).toBeVisible();

    /* An outside press closes it (and does not steal focus from where the
       press goes). */
    await page.locator('.editor-viewport').click({ position: { x: 4, y: 4 } });
    await expect(menu).toHaveCount(0);
    await expect(trigger).toHaveAttribute('aria-expanded', 'false');
});

test('#682 the Underline-style, Field, Columns, Breaks and Margins menus share the keyboard model', async ({
    page,
}) => {
    await boot(page);
    const cases = [
        {
            tab: 'Home',
            name: 'Underline style',
            menu: page.locator('.nge-underline__menu'),
            first: page.getByRole('menuitemradio', { name: /^Single/ }),
            second: page.getByRole('menuitemradio', { name: /^Double/ }),
            last: page.getByRole('menuitem', { name: 'Clear underline' }),
        },
        {
            tab: 'Insert',
            name: 'Field',
            menu: page.getByRole('menu', { name: 'Field' }),
            first: page.getByRole('menuitem', { name: /^Page Number/ }),
            second: page.getByRole('menuitem', { name: /^Page Count/ }),
            last: page.getByRole('menuitemcheckbox', { name: /field codes/ }),
        },
        {
            tab: 'Layout',
            name: 'Columns',
            menu: page.getByRole('menu', { name: 'Columns' }),
            first: page.getByRole('menuitemradio', { name: 'One' }),
            second: page.getByRole('menuitemradio', { name: 'Two' }),
            last: page.getByRole('menuitem', { name: 'More Columns' }),
        },
        {
            tab: 'Layout',
            name: 'Margins',
            menu: page.getByRole('menu', { name: 'Margins' }),
            first: page.getByRole('menuitemradio', { name: /^Normal/ }),
            second: page.getByRole('menuitemradio', { name: /^Narrow/ }),
            last: page.getByRole('menuitem', { name: /^Custom Margins/ }),
        },
        {
            tab: 'Layout',
            name: 'Insert break',
            menu: page.getByRole('menu', { name: 'Insert break' }),
            first: page.getByRole('menuitem', { name: /^Page Break/ }),
            second: page.getByRole('menuitem', { name: /^Column Break/ }),
            last: page.getByRole('menuitem', { name: /Section Break \(Odd Page\)/ }),
        },
    ] as const;
    for (const c of cases) {
        const trigger = await ribbonTool(page, c.tab, c.name);
        await expect(trigger).toBeEnabled();
        await expect(trigger).toHaveAttribute('aria-haspopup', 'menu');
        await trigger.focus();
        await page.keyboard.press('Enter');
        await expect(c.menu).toBeVisible();
        await expect(trigger).toHaveAttribute('aria-expanded', 'true');
        await expect(c.first, await focusedName(page)).toBeFocused();
        await page.keyboard.press('ArrowDown');
        await expect(c.second).toBeFocused();
        await page.keyboard.press('End');
        await expect(c.last).toBeFocused();
        await page.keyboard.press('ArrowDown');
        await expect(c.first).toBeFocused();
        await page.keyboard.press('Escape');
        await expect(c.menu).toHaveCount(0);
        await expect(trigger).toBeFocused();
        await expect(trigger).toHaveAttribute('aria-expanded', 'false');
    }
});

test('#682 / #685 Settings menu: haspopup, menu semantics, disabled items skipped, telemetry is a menuitemcheckbox', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.getByRole('button', { name: 'Settings' });
    await expect(trigger).toHaveAttribute('aria-haspopup', 'menu');
    await trigger.focus();
    await page.keyboard.press('Enter');
    const menu = page.locator('.nge-settings__menu');
    await expect(menu).toBeVisible();
    await expect(menu).toHaveAttribute('role', 'menu');

    /* The language in force has the focus. With the Canvas2D renderer the
       "Switch to Canvas2D" item is disabled and is never a stop. */
    const english = page.getByRole('menuitemradio', { name: 'English' });
    await expect(english, await focusedName(page)).toBeFocused();
    await page.keyboard.press('Home');
    const renderer = await page.evaluate(() => (window as any).__renderer as string);
    const toVello = page.getByRole('menuitem', { name: /Switch to Vello/ });
    const toCanvas = page.getByRole('menuitem', { name: /Switch to Canvas2D/ });
    const hud = page.getByRole('menuitem', { name: /Dev HUD/ });
    const telemetry = page.getByRole('menuitemcheckbox', { name: /telemetry/i });
    if (renderer === 'canvas2d') {
        await expect(toCanvas).toBeDisabled();
        await expect(toVello, await focusedName(page)).toBeFocused();
        await page.keyboard.press('ArrowDown');
        await expect(hud).toBeFocused();
    } else {
        await expect(toVello).toBeDisabled();
        await expect(toCanvas, await focusedName(page)).toBeFocused();
        await page.keyboard.press('ArrowDown');
        await expect(hud).toBeFocused();
    }
    await page.keyboard.press('ArrowDown');
    await expect(page.getByRole('menuitem', { name: /^Keyboard shortcuts/ })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    const reading = page.getByRole('menuitemcheckbox', { name: 'Screen reader support' });
    await expect(reading).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(english).toBeFocused();
    await page.keyboard.press('End');
    await expect(telemetry).toBeFocused();
    await page.keyboard.press('ArrowUp');
    await expect(page.getByRole('menuitem', { name: /^Your name/ })).toBeFocused();
    await page.keyboard.press('ArrowDown');
    await expect(telemetry).toBeFocused();
    await expect(telemetry).toHaveAttribute('aria-checked', 'false');

    /* Space toggles the checkbox item and keeps the menu open (the user is
       setting a preference). */
    await page.keyboard.press('Space');
    await expect(telemetry).toHaveAttribute('aria-checked', 'true');
    await expect(menu).toBeVisible();
    await page.keyboard.press('Space');
    await expect(telemetry).toHaveAttribute('aria-checked', 'false');

    await page.keyboard.press('Escape');
    await expect(menu).toHaveCount(0);
    await expect(trigger).toBeFocused();
    await expect(trigger).toHaveAttribute('aria-expanded', 'false');
});

test('#682 / #685 under dir="rtl" the menus anchor to the trigger\'s start edge and the submenu arrows mirror', async ({
    page,
}) => {
    await boot(page);
    const trigger = page.locator('.nge-fm__trigger');
    const root = page.locator('.nge-fm > .nge-fm__menu');
    const edges = async () =>
        page.evaluate(() => {
            const t = document.querySelector('.nge-fm__trigger')!.getBoundingClientRect();
            const m = document.querySelector('.nge-fm > .nge-fm__menu')!.getBoundingClientRect();
            return { dl: Math.round(m.left - t.left), dr: Math.round(m.right - t.right) };
        });

    /* LTR: the list hangs from the trigger's left edge. */
    await trigger.click();
    await expect(root).toBeVisible();
    expect((await edges()).dl).toBe(0);
    await page.keyboard.press('Escape');
    await expect(root).toHaveCount(0);

    await page.evaluate(() => document.documentElement.setAttribute('dir', 'rtl'));
    await trigger.focus();
    await page.keyboard.press('Enter');
    await expect(root).toBeVisible();
    /* RTL: it hangs from the right edge (`inset-inline-start`). */
    expect((await edges()).dr).toBe(0);

    /* Forward is Left, back is Right. */
    await page.keyboard.press('End');
    await page.keyboard.press('ArrowUp');
    const exportItem = page.getByRole('menuitem', { name: /^Export/ });
    await expect(exportItem).toBeFocused();
    await page.keyboard.press('ArrowRight');
    await expect(exportItem).toHaveAttribute('aria-expanded', 'false');
    await page.keyboard.press('ArrowLeft');
    await expect(exportItem).toHaveAttribute('aria-expanded', 'true');
    await expect(page.getByRole('menuitem', { name: /^PDF/ })).toBeFocused();
    /* The submenu flies out to the START side (the left, in RTL). */
    const flies = await page.evaluate(() => {
        const sub = document.querySelector('.nge-fm__submenu')!.getBoundingClientRect();
        const parent = document.querySelector('.nge-fm > .nge-fm__menu')!.getBoundingClientRect();
        return sub.right <= parent.left + 1;
    });
    expect(flies).toBe(true);
    await page.keyboard.press('ArrowRight');
    await expect(exportItem).toBeFocused();
    await expect(exportItem).toHaveAttribute('aria-expanded', 'false');
});
