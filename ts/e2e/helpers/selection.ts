import { expect, type Page } from '@playwright/test';
import { answered } from './editor';

/* The selection as the engine tells it (`SELECTION_CHANGED`), for a spec that
 * asks what a key or a click did to it (issue #699). A selection told earlier is
 * no answer: the key may never have reached the engine. So each one is read
 * once, and a step that must do nothing has a check of its own. */

/** Listen, from now on. */
export async function watchSelection(page: Page): Promise<void> {
    await page.evaluate(() => {
        const w = window as any;
        const listens = w.__told !== undefined;
        w.__told = [];
        if (listens) return;
        w.__engineClient.subscribe((e: any) => {
            if (e.type === 'SELECTION_CHANGED') w.__told.push(e);
        });
    });
}

/** The newest one told since this was asked before, everything posted so far
 *  answered. */
export async function toldSelection<T = any>(page: Page): Promise<T> {
    await answered(page);
    const told = await page.evaluate(() => (window as any).__told.splice(0).at(-1));
    expect(told, 'the engine told a selection since it was asked last').toBeTruthy();
    return told as T;
}

/** What was done since reached nobody, or was refused. */
export async function expectNoSelectionTold(page: Page, what: string): Promise<void> {
    await answered(page);
    expect(await page.evaluate(() => (window as any).__told), what).toEqual([]);
}

/** Whether the caret is drawn inside the window (the whole of it, a caret below
 *  the lower edge is none one sees). */
export async function caretVisible(page: Page): Promise<boolean> {
    return page.evaluate(() => {
        const v = document.querySelector<HTMLElement>('.editor-viewport')!.getBoundingClientRect();
        const c = document.querySelector<HTMLElement>('.caret');
        if (!c) return false;
        const r = c.getBoundingClientRect();
        return r.height > 0 && r.top >= v.top && r.bottom <= v.bottom;
    });
}
