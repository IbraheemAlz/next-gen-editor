/* Issue #1458 - a page that is painted and not shown. */
import { describe, expect, it } from 'vitest';
import type { Timers } from './checkpoint-retry';
import { untilShown, WAITS_MS, type PageView } from './page-shown';

/** A browser that shows the page `shownAfter` repaints and `late` ms. */
function browser(shownAfter: number, late = 0) {
    let now = 0;
    let since = 0;
    const seen = { looks: 0, repaints: 0, at: [] as number[], gone: false };
    let view = Promise.resolve();
    const timers: Timers = {
        set: (go, ms) => {
            now += ms;
            go();
            return 0;
        },
        clear: () => undefined,
    };
    const page: PageView = {
        shows: () => {
            seen.looks++;
            return seen.repaints >= shownAfter && now - since >= late;
        },
        repaint: async () => {
            seen.repaints++;
            seen.at.push(now);
            since = now;
        },
        inView: () => view,
        gone: () => seen.gone,
    };
    const hide = (): (() => void) => {
        let show = (): void => undefined;
        view = new Promise<void>((go) => (show = go));
        return show;
    };
    return { page, timers, seen, hide };
}

const soon = (): Promise<void> => new Promise((go) => setTimeout(go, 0));

describe('untilShown', () => {
    it('one look is enough when the page is there', async () => {
        const b = browser(0);
        expect(await untilShown(b.page, b.timers)).toBe(0);
        expect(b.seen).toMatchObject({ looks: 1, repaints: 0 });
    });

    it('a frame that comes a moment later needs no repaint', async () => {
        const b = browser(0, 200);
        expect(await untilShown(b.page, b.timers)).toBe(0);
        expect(b.seen.repaints).toBe(0);
    });

    it('a page that is not shown is painted again, once', async () => {
        const b = browser(1);
        expect(await untilShown(b.page, b.timers)).toBe(1);
        expect(b.seen.repaints).toBe(1);
        expect(b.seen.at[0]).toBeLessThan(400);
    });

    it('it tries again with longer pauses while the computer is starting', async () => {
        const b = browser(4);
        expect(await untilShown(b.page, b.timers)).toBe(4);
        const pauses = b.seen.at.map((at, i) => at - (b.seen.at[i - 1] ?? 0));
        expect(pauses).toEqual([...pauses].sort((a, c) => a - c));
        expect(new Set(pauses).size).toBe(4);
    });

    it('it gives up at last, and says so', async () => {
        const b = browser(Infinity);
        expect(await untilShown(b.page, b.timers)).toBeUndefined();
        expect(b.seen.repaints).toBe(WAITS_MS.length - 1);
    });

    it('a hidden window is not looked at: nothing shows there', async () => {
        const b = browser(0);
        const show = b.hide();
        const done = untilShown(b.page, b.timers);
        await soon();
        expect(b.seen.looks).toBe(0);
        show();
        expect(await done).toBe(0);
        expect(b.seen).toMatchObject({ looks: 1, repaints: 0 });
    });

    it('it ends with its canvases', async () => {
        const b = browser(Infinity);
        const show = b.hide();
        const done = untilShown(b.page, b.timers);
        b.seen.gone = true;
        show();
        expect(await done).toBe(0);
        expect(b.seen.repaints).toBe(0);
    });
});
