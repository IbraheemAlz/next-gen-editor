import type { Locator, Page } from '@playwright/test';

/* Shared e2e helpers (issue #310).
 *
 * WHY a synchronous burst, not `page.keyboard` / `page.mouse`:
 * every shell-mirror race (#53 click->type, #64 shift-click->type and
 * Enter, #286 Ctrl+B->type) needs the second input to reach the shell
 * BEFORE the engine's reply to the first has landed. Playwright's input
 * methods round-trip through CDP per event -- slow enough (several ms)
 * that the worker answers between two simulated events, the mirrored UI
 * state is already fresh, and a spec passes against the buggy shell
 * (the #286 real-keyboard spec did exactly that). `burst` instead
 * dispatches the whole sequence from ONE synchronous `page.evaluate`
 * task: the main thread never yields, so no engine reply (a
 * `postMessage` macrotask) can interleave, which is the deterministic
 * form of "typing speed". Every race-class spec should use it, and every
 * new race spec must be shown to FAIL against a deliberately re-introduced
 * deferral in the shell (see CLAUDE.md, e2e notes). */

/** How long an engine may take to start, in ms: six times what an answer may
 *  (`E2E_EXPECT_TIMEOUT`, `playwright.config.ts`). */
export const ENGINE_START = 6 * (Number(process.env.E2E_EXPECT_TIMEOUT) || 5_000);

/** Navigate to the interactive app and wait for the first idle paint. */
export async function boot(page: Page): Promise<void> {
    await page.goto('/');
    await page.waitForFunction(() => (window as any).__paintIdle === true, undefined, {
        timeout: ENGINE_START,
    });
}

/** The page of a host that reads from right to left, from before the start: a
 *  direction set afterwards leaves out what the start places. Call it before
 *  {@link boot}. */
export async function rightToLeftHost(page: Page): Promise<void> {
    await page.route(
        (url) => url.pathname === '/',
        async (route) => {
            const response = await route.fetch();
            const body = (await response.text()).replace('<html', '<html dir="rtl"');
            await route.fulfill({ response, body });
        },
    );
}

/** Issue #793 - fix the clock DATE / TIME fields resolve against: every
 *  command that evaluates fields is stamped with the page's `Date` when it is
 *  issued (`ts/src/engine/render-clock.ts`), so a `SET_RENDER_DATE` dispatched
 *  by hand no longer survives an F9, an `INSERT_FIELD` or a save. Only `Date`
 *  is faked - timers, frames and `performance.now()` keep running - and the
 *  time can be moved by calling it again. `month` is 1-based. */
export async function setClock(
    page: Page,
    [year, month, day]: [number, number, number],
    [hour, minute, second]: [number, number, number] = [9, 0, 0],
): Promise<void> {
    await page.clock.setFixedTime(new Date(year, month - 1, day, hour, minute, second));
}

/** The editor viewport's scroll metrics (CSS px). */
export interface ViewportScroll {
    scrollTop: number;
    scrollHeight: number;
    clientHeight: number;
}

/** The tabs of the ribbon (issue #863), named as in Word for the web. */
export type RibbonTab =
    | 'Home'
    | 'Insert'
    | 'Layout'
    | 'References'
    | 'Review'
    | 'View'
    | 'Table'
    | 'Picture'
    | 'Shape'
    | 'Header & Footer'
    | 'Equation';

/** The ribbon fits its tabs and groups into the window in the frame after a
 *  resize or a change of tab: only then is what is visible in its place. */
const ribbonFits = (page: Page): Promise<void> =>
    page.evaluate(
        () =>
            new Promise<void>((done) =>
                requestAnimationFrame(() => requestAnimationFrame(() => done())),
            ),
    );

/** Opens the ribbon tab a toolbar control lives on, before a spec clicks the
 *  control. A tab that comes with a selection ("Table") is waited for. */
export async function openTab(page: Page, name: RibbonTab): Promise<void> {
    const tab = page
        .locator('.nge-ribbon')
        .getByRole('tab', { name, exact: true, includeHidden: true });
    if ((await tab.getAttribute('aria-selected')) === 'true') return;
    await ribbonFits(page);
    if (await tab.isVisible()) {
        await tab.click();
    } else {
        /* A narrow window: the tabs that do not fit are in a menu. */
        await page.getByRole('button', { name: 'More tabs' }).click();
        await page.getByRole('menuitem', { name, exact: true }).click();
    }
}

/** A control of the ribbon, within reach: its tab is open, and so is what
 *  holds it where the window has no room for it (the "…" of its group, or the
 *  one button the group became). `name` is the whole accessible name, or a
 *  pattern. The answer still names the control when another tab is open. */
export async function ribbonTool(
    page: Page,
    tab: RibbonTab,
    name: string | RegExp,
    role: 'button' | 'combobox' | 'spinbutton' | 'textbox' = 'button',
): Promise<Locator> {
    await openTab(page, tab);
    await ribbonFits(page);
    /* A folded group may be called like a control in it. */
    const control = page
        .getByRole(role, { name, exact: true, includeHidden: true })
        .and(page.locator(':not(.nge-ribbon__dots, .nge-ribbon__fold)'));
    const groups = page
        .getByRole('tabpanel', { name: tab, exact: true, includeHidden: true })
        .locator('.nge-ribbon__group');
    const tool = groups.locator(control).first();
    if (!(await tool.isVisible())) {
        await groups
            .filter({ has: control })
            .locator('.nge-ribbon__dots, .nge-ribbon__fold')
            .filter({ visible: true })
            .click();
    }
    return tool;
}

/** Read `.editor-viewport`'s scroll metrics without touching them. */
export async function viewportScroll(page: Page): Promise<ViewportScroll> {
    return page.evaluate(() => {
        const v = document.querySelector<HTMLElement>('.editor-viewport')!;
        return { scrollTop: v.scrollTop, scrollHeight: v.scrollHeight, clientHeight: v.clientHeight };
    });
}

/** Wait until the view stands still: nothing moved it while every command
 *  already posted was answered and the caret reveal or zoom anchor those
 *  answers asked for had its turn. Both act in the next frame or, where frames
 *  are paused, after 120 ms; the timers of one page fire in the order they are
 *  due, so the longer one here comes last on any machine. */
export async function viewAtRest(page: Page): Promise<void> {
    for (let before: ViewportScroll | undefined; ; ) {
        const now = await viewportScroll(page);
        if (JSON.stringify(now) === JSON.stringify(before)) return;
        before = now;
        await settle(page);
        await page.evaluate(
            () =>
                new Promise<void>((resolve) =>
                    requestAnimationFrame(() =>
                        requestAnimationFrame(() => setTimeout(resolve, 150)),
                    ),
                ),
        );
    }
}

/* Issue #473 - WHY a scroll precondition must be re-applied and checked for
 * stability, not set once.
 *
 * Two things move `.editor-viewport.scrollTop` behind a test's back:
 *
 *  1. A pending caret reveal. Every selection move (`SET_SELECTION` too)
 *     stamps `SELECTION_CHANGED.reveal_caret`; the shell scrolls the caret
 *     into view (`createCaretReveal`). It used to do so one frame later
 *     (rAF, with a 120 ms timer as the hidden-tab fallback), so a spec that
 *     dispatched `caretAt(0)` and immediately scrolled away had that reveal
 *     land AFTER its scroll and pull the viewport back to the caret
 *     (`scrollTop` 104, the caret's reveal position): the merge-gate flake
 *     read 104 for the whole 5 s poll, because nothing ever scrolls away
 *     again. Issue #486 fixed the cause (the reveal is synchronous with the
 *     event and yields to a later scroll - `caret-reveal-intent.spec.ts`);
 *     the settle window below stays as a belt for hosts whose geometry
 *     arrives late.
 *  2. Lazy layout. The document is laid out in bands (`LazyLayoutState` +
 *     `Command::ExpandLayout`) and `scrollHeight` only grows as they land,
 *     so a single `scrollTop = n` clamps to the height that exists at that
 *     instant, and nothing re-applies it.
 *
 * So the scroll is applied, given a settle window, then read back. */

/** Scroll `.editor-viewport` to `target` CSS px from the top and prove it
 *  STAYED there: each attempt writes `scrollTop`, waits two frames plus a
 *  150 ms timer (queued after the caret reveal's 120 ms fallback timer, so a
 *  pending reveal has fired by then, and after the rAF that turns the scroll
 *  event into an `EXPAND_LAYOUT`), and reads it back. A document that is
 *  still too short is waited for - the next attempt re-raises the scroll
 *  event that drives the expansion. Resolves with the achieved metrics
 *  (`scrollTop` is `target`, scrolling up as well as down); on timeout throws
 *  with the achieved `scrollHeight` / `clientHeight`, which tells a
 *  still-growing layout from a document that is too short for `target`. */
export async function scrollViewportTo(
    page: Page,
    target: number,
    opts: { timeout?: number } = {},
): Promise<ViewportScroll> {
    const deadline = Date.now() + (opts.timeout ?? 30_000);
    /* A move that is not answered yet would reveal its caret later still. */
    await settle(page);
    for (;;) {
        const got = await page.evaluate(async (y) => {
            const v = document.querySelector<HTMLElement>('.editor-viewport')!;
            v.scrollTop = y;
            await new Promise<void>((resolve) =>
                requestAnimationFrame(() => requestAnimationFrame(() => setTimeout(resolve, 150))),
            );
            return {
                scrollTop: v.scrollTop,
                scrollHeight: v.scrollHeight,
                clientHeight: v.clientHeight,
            };
        }, target);
        if (Math.abs(got.scrollTop - Math.max(0, target)) <= 1) return got;
        if (Date.now() >= deadline) {
            throw new Error(
                `could not scroll .editor-viewport to ${target}px: reached ${got.scrollTop}px ` +
                    `(scrollHeight ${got.scrollHeight}, clientHeight ${got.clientHeight}, so the ` +
                    `laid-out document allows at most ${got.scrollHeight - got.clientHeight}px) - ` +
                    'either the lazy layout never grew, a caret reveal keeps pulling the view ' +
                    'back, or the document is too short',
            );
        }
    }
}

/** The whole document as plain text (paragraphs joined by the engine). Goes
 *  through the worker queue, so it observes every command already posted. */
export async function documentText(page: Page): Promise<string> {
    return page.evaluate(async () => {
        const dispatch = (window as any).__dispatch;
        await dispatch({ type: 'SELECT_ALL' });
        const clip = await dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        return clip.type === 'CLIPBOARD_PAYLOAD' ? (clip.plain as string) : `<${clip.type}>`;
    });
}

/** Wait until every command already posted has been answered, WITHOUT
 *  touching the selection (a worker round-trip behind the queue). Unlike
 *  {@link documentText}, which SELECT_ALLs.
 *
 *  Issue #559 - and until the DOM overlays have applied those answers: the
 *  caret overlay draws the newest caret ONCE per animation frame (a vertical
 *  move applies at once), so a spec that reads `.caret` right after `settle`
 *  must wait one frame. The frame callback that applies a reply was queued
 *  while the reply was handled - before this round-trip resolved - so one
 *  more rAF callback runs after it; the second covers a reply handled in the
 *  same task as this one.
 *
 *  Issue #474 - and until the font files the text asked for are here: text
 *  just made bold is as wide as its bold letters only then. Three seconds at
 *  most: a spec may be holding such a file back. */
export async function settle(page: Page): Promise<void> {
    await page.evaluate(async () => {
        const w = window as any;
        await w.__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
        await Promise.race([
            w.__fontRegistry?.settled(),
            new Promise((resolve) => setTimeout(resolve, 3_000)),
        ]);
        await new Promise<void>((resolve) =>
            requestAnimationFrame(() => requestAnimationFrame(() => resolve())),
        );
    });
}

/** Setup: the whole document in `pt` points, the caret at its start. A text
 *  file opens in 12 pt, 50 lines to a page: at 24 pt it is 25. */
export async function sizeDocument(page: Page, pt: number): Promise<void> {
    await page.evaluate(async (font_size) => {
        const at = { path: { steps: [{ kind: 'BLOCK', idx: 0 }] }, offset: 0 };
        const replies = await Promise.all(
            [
                { type: 'SELECT_ALL' },
                { type: 'APPLY_FORMATTING', range: undefined, attrs: { font_size } },
                { type: 'SET_SELECTION', range: { start: at, end: at }, caret: at },
            ].map((command) => (window as any).__dispatch(command)),
        );
        const refused = replies.find((reply) => reply.type === 'ERROR');
        if (refused) throw new Error(refused.message);
    }, pt);
    await settle(page);
}

/** Every command posted so far is answered, its events included: enough for
 *  what the engine says. What the page draws comes a frame later, that is
 *  {@link settle}; a walk of 400 keys has no need to wait 800 frames. */
export async function answered(page: Page): Promise<void> {
    await page.evaluate(async () => {
        await (window as any).__dispatch({ type: 'GET_SELECTION_AS_CLIPBOARD' });
    });
}

/** One step of a {@link burst}.
 *  - `'B'`: Ctrl/Cmd+B keydown on the hidden textarea
 *  - `'BTN'`: click on the toolbar Bold button
 *  - `'ENTER'`: an `insertLineBreak` beforeinput (the Enter key)
 *  - `'CUT'`: a `cut` ClipboardEvent on the hidden textarea (what Ctrl+X
 *    fires), through the shell's real `HiddenInput` cut handler (issue #650)
 *  - `{ pointerdown }`: a primary-button `pointerdown` (optionally with
 *    Shift) on page `page`'s canvas at page-local DEVICE px `(x, y)`,
 *    through the shell's real `pointer.ts` listener; with `clicks`, the
 *    `mousedown` the browser fires right after it too, carrying that click
 *    count (`2` = the press of a double-click — issue #598)
 *  - `{ pointerup }`: releases it
 *  - `{ key }`: a keydown of `key` (a `KeyboardEvent.key`, e.g.
 *    `'ArrowDown'`, `'End'`, `'PageDown'`) on the hidden textarea, with
 *    optional Shift / Ctrl(Cmd on macOS) / Alt, the `AltGraph` modifier
 *    state (issue #678) and the physical `code` (`'Digit1'` — issue #748's
 *    Ctrl+Alt+1) — the shell's real key handler. With `types`, the
 *    `beforeinput` that inserts that text follows unless a handler cancelled
 *    the keydown - the browser's own order; so does the one that deletes, for
 *    Backspace and Delete
 *  - `{ wheel }`: a user wheel flick over `.editor-viewport` (issue #486):
 *    the real `wheel` event, then the scroll it would have performed
 *    (`scrollTop += dy`) - a synthetic wheel event has no default action
 *    of its own
 *  - `{ click }`: a `click()` on the element the CSS selector `click`
 *    matches (a toolbar button — its real handler), issue #600
 *  - `{ into, text }` / `{ into, press }`: the user's input in the text box
 *    the selector `into` matches (issue #845): `text` letter by letter (the
 *    box's value and its `input` event), or a keydown of the key `press`
 *  - `{ paste }`: a `paste` ClipboardEvent carrying that plain text on the
 *    hidden textarea (what Ctrl+V fires after its keydown), through the
 *    shell's real paste handler (issue #789)
 *  - any other string: an `insertText` beforeinput carrying that text */
export type BurstStep =
    | string
    | { pointerdown: { x: number; y: number; page?: number; shift?: boolean; clicks?: number } }
    | { pointerup: true; page?: number }
    | {
          key: string;
          code?: string;
          shift?: boolean;
          ctrl?: boolean;
          alt?: boolean;
          altGraph?: boolean;
          types?: string;
      }
    | { wheel: { dy: number } }
    | { paste: string }
    | { click: string }
    | { into: string; text: string }
    | { into: string; press: string; shift?: boolean };

/** Fire `steps` as ONE synchronous burst on the main thread (see the file
 *  header). Resolves once the burst has been POSTED; read results through
 *  a worker round-trip (e.g. {@link documentText}), which is FIFO behind
 *  every command the burst queued. */
export async function burst(page: Page, steps: BurstStep[]): Promise<void> {
    await page.evaluate((steps) => {
        const ta = document.querySelector<HTMLTextAreaElement>('textarea[data-nge-hidden-input]');
        if (!ta) throw new Error('editor hidden input missing');
        const mac = /Mac|iPhone|iPad/.test(navigator.platform);
        const pointer = (
            type: 'pointerdown' | 'pointerup',
            pageIdx: number,
            x: number,
            y: number,
            shift: boolean,
            clicks?: number,
        ): void => {
            const canvas = document.querySelector<HTMLCanvasElement>(
                `.editor-page[data-page-index="${pageIdx}"] canvas`,
            );
            if (!canvas) throw new Error(`page ${pageIdx} canvas missing`);
            /* A synthetic pointerId is not an active pointer, so the real
               setPointerCapture would throw before the shell dispatches. */
            canvas.setPointerCapture = () => {};
            canvas.releasePointerCapture = () => {};
            const r = canvas.getBoundingClientRect();
            const dpr = window.devicePixelRatio || 1;
            canvas.dispatchEvent(
                new PointerEvent(type, {
                    clientX: r.left + x / dpr,
                    clientY: r.top + y / dpr,
                    button: 0,
                    buttons: type === 'pointerdown' ? 1 : 0,
                    pointerId: 1,
                    pointerType: 'mouse',
                    isPrimary: true,
                    shiftKey: shift,
                    bubbles: true,
                    cancelable: true,
                }),
            );
            if (clicks !== undefined) {
                canvas.dispatchEvent(
                    new MouseEvent('mousedown', {
                        clientX: r.left + x / dpr,
                        clientY: r.top + y / dpr,
                        button: 0,
                        buttons: 1,
                        detail: clicks,
                        shiftKey: shift,
                        bubbles: true,
                        cancelable: true,
                    }),
                );
            }
        };
        for (const s of steps) {
            if (typeof s !== 'string') {
                if ('into' in s) {
                    const el = document.querySelector<HTMLInputElement>(s.into);
                    if (!el) throw new Error(`burst text box ${s.into} missing`);
                    if ('text' in s) {
                        for (const ch of s.text) {
                            el.value += ch;
                            el.dispatchEvent(new InputEvent('input', { data: ch, bubbles: true }));
                        }
                    } else {
                        el.dispatchEvent(
                            new KeyboardEvent('keydown', {
                                key: s.press,
                                shiftKey: s.shift === true,
                                bubbles: true,
                                cancelable: true,
                            }),
                        );
                    }
                } else if ('click' in s) {
                    const el = document.querySelector<HTMLElement>(s.click);
                    if (!el) throw new Error(`burst click target ${s.click} missing`);
                    el.click();
                } else if ('paste' in s) {
                    const clipboardData = new DataTransfer();
                    clipboardData.setData('text/plain', s.paste);
                    ta.dispatchEvent(
                        new ClipboardEvent('paste', {
                            clipboardData,
                            bubbles: true,
                            cancelable: true,
                        }),
                    );
                } else if ('wheel' in s) {
                    const v = document.querySelector<HTMLElement>('.editor-viewport');
                    if (!v) throw new Error('editor viewport missing');
                    v.dispatchEvent(
                        new WheelEvent('wheel', {
                            deltaY: s.wheel.dy,
                            bubbles: true,
                            cancelable: true,
                        }),
                    );
                    v.scrollTop += s.wheel.dy;
                } else if ('key' in s) {
                    const ctrl = s.ctrl === true;
                    const typed = ta.dispatchEvent(
                        new KeyboardEvent('keydown', {
                            key: s.key,
                            code: s.code ?? '',
                            shiftKey: s.shift === true,
                            ctrlKey: ctrl && !mac,
                            metaKey: ctrl && mac,
                            altKey: s.alt === true,
                            modifierAltGraph: s.altGraph === true,
                            bubbles: true,
                            cancelable: true,
                        }),
                    );
                    const deletes = { Backspace: 'Backward', Delete: 'Forward' }[s.key];
                    if (typed && (s.types !== undefined || deletes)) {
                        ta.dispatchEvent(
                            new InputEvent('beforeinput', {
                                inputType: deletes ? `deleteContent${deletes}` : 'insertText',
                                data: s.types ?? null,
                                bubbles: true,
                                cancelable: true,
                            }),
                        );
                    }
                } else if ('pointerdown' in s) {
                    const p = s.pointerdown;
                    pointer('pointerdown', p.page ?? 0, p.x, p.y, p.shift === true, p.clicks);
                } else {
                    pointer('pointerup', s.page ?? 0, 0, 0, false);
                }
            } else if (s === 'B') {
                ta.dispatchEvent(
                    new KeyboardEvent('keydown', {
                        key: 'b',
                        code: 'KeyB',
                        ctrlKey: !mac,
                        metaKey: mac,
                        bubbles: true,
                        cancelable: true,
                    }),
                );
            } else if (s === 'BTN') {
                const btn = document.querySelector<HTMLButtonElement>('.nge-tfmt__btn--bold');
                if (!btn) throw new Error('bold button missing');
                btn.click();
            } else if (s === 'CUT') {
                ta.dispatchEvent(
                    new ClipboardEvent('cut', {
                        clipboardData: new DataTransfer(),
                        bubbles: true,
                        cancelable: true,
                    }),
                );
            } else if (s === 'ENTER') {
                ta.dispatchEvent(
                    new InputEvent('beforeinput', {
                        inputType: 'insertLineBreak',
                        bubbles: true,
                        cancelable: true,
                    }),
                );
            } else {
                ta.dispatchEvent(
                    new InputEvent('beforeinput', {
                        inputType: 'insertText',
                        data: s,
                        bubbles: true,
                        cancelable: true,
                    }),
                );
            }
        }
    }, steps);
}

/** What the row of the style `name` offers behind its "…" (issue #1299), the
 *  style menu opened for it: `Edit style…`, `Update Heading 1 to match
 *  selection`. */
export async function styleTool(page: Page, name: string, tool: string): Promise<Locator> {
    const trigger = page.locator('.nge-styles__trigger');
    if ((await trigger.getAttribute('aria-expanded')) !== 'true') await trigger.click();
    await page.getByRole('menuitem', { name: `More for ${name}`, exact: true }).click();
    return page.getByRole('menuitem', { name: tool, exact: true });
}
