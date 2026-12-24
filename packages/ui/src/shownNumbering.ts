import { createEffect, createSignal, on, type Accessor } from 'solid-js';
import { createEditorCommands, type Event as EngineEvent } from '@nge/core';
import type { MenuController } from './createMenu';

export type Numbering = Extract<EngineEvent, { type: 'NUMBERING' }>;

/** The format of the caret's list and of the headings, asked when `menu` opens.
 *  The answer comes behind the rows: the one that is on then takes the focus
 *  from the first, unless the keyboard is on its way already. */
export function shownNumbering(menu: MenuController): Accessor<Numbering | undefined> {
    const cmd = createEditorCommands();
    const [shown, setShown] = createSignal<Numbering>();
    createEffect(
        on(menu.open, (open) => {
            setShown(undefined);
            if (!open) return;
            void cmd.getNumbering().then((evt) => {
                if (evt.type !== 'NUMBERING' || !menu.open()) return;
                setShown(evt);
                const at = document.activeElement;
                const items = at?.closest('[role="menu"]')?.querySelectorAll('[role^="menuitem"]');
                if (at !== null && at === items?.[0]) menu.openMenu();
            });
        }),
    );
    return shown;
}
