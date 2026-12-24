/**
 * ZoomControls — the zoom widget of the status bar, at its end. The View tab
 * has the same choices as a menu (`ZoomMenu`) and "100%" (`FullSizeButton`),
 * as in Word (issue #863).
 *
 * Issue #52 — nothing here holds a zoom of its own. The displayed value is
 * `createEditorState().zoom`, the engine's zoom read back from
 * `SELECTION_CHANGED.zoom` (the reply to every `SET_ZOOM`) and shared
 * by every control on the same engine; a crash recovery that lands on a
 * different zoom re-syncs them (#97).
 *
 * Issue #239 — this widget never took an initial-zoom prop of its own
 * (the removed `defaultScale` was a no-op since #52 — "ignored", see
 * that issue's history). A host that wants a starting zoom now has a
 * real, non-deprecated path: `EditorSurface`'s `initialZoom` prop, or
 * `cmd.openDocument(bytes, name, { initialZoom })` — both dispatch
 * `SET_ZOOM` through the engine, which queues it even before the first
 * `RenderPage` instead of dropping it, so the value reaches every
 * widget the normal way.
 *
 * Issue #280 — zoom now visibly resizes the page card, so "Fit width" is
 * meaningful: the Fit button enters a sticky mode that computes the zoom
 * from the editor viewport's content width ÷ the page's 100 % width and
 * re-fits whenever the viewport resizes. Any other zoom (a preset, a
 * step, a raw `SET_ZOOM`) leaves the mode. The mode is shared by
 * every control on the same engine, like the zoom itself.
 *
 * Issue #737 — the fit never believes the DOM. It used to take the page's
 * 100 % width as `page card width ÷ zoom`, but the card is resized by the
 * repaint (`PAINTED`) and the zoom signal by the zoom's reply: a refit
 * between the two divided a 100 %-wide card by a 128 % zoom and latched
 * 162 %, and the "already asked for it" guard then swallowed the correction.
 * The width now comes from the engine's page size
 * (`createEditorState().pageWidthAt100`, `@nge/core` `pageWidth.ts`), the
 * fit itself is the pure `fitZoomFor` and the asks in flight are a
 * `FitRequestLedger` that forgets each ask when it lands (`fitWidth.ts`,
 * unit-tested). A change of page width re-fits too, not only a window
 * resize. e2e: `zoom-sync.spec.ts` (a held `PAINTED` makes the stale window
 * as wide as you like).
 *
 * Issue #312 — every zoom this widget asks for goes through
 * `cmd.setZoom`, which a scrolling host's `createZoomAnchor` hooks: the
 * caret (or, with no caret in view, the viewport centre) stays where it
 * is on screen instead of the view jumping with the resized pages. The
 * widget itself does nothing for it.
 *
 * No shortcuts (issue #848): in Word for the web Ctrl+Plus / Ctrl+Minus /
 * Ctrl+0 are the browser's own zoom, and Ctrl+= / Ctrl+Shift+= are Word's
 * subscript / superscript (`@nge/core` `formatShortcuts.ts`).
 */
import {
    createEffect,
    createRoot,
    createSignal,
    For,
    onCleanup,
    Show,
    untrack,
    type Accessor,
    type Component,
} from 'solid-js';
import {
    createEditorCommands,
    createEditorState,
    useEngine,
    type EngineHandle,
} from '@nge/core';
import { choiceList } from './choiceList';
import { createMenu } from './createMenu';
import { fitZoomFor, FitRequestLedger } from './fitWidth';
import { Chevron, Icon, Tick } from './icons';
import { t } from './language';
import { ZoomAsks } from './zoomAsks';
import './ZoomControls.css';

const PRESETS = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0] as const;

/**
 * Issue #280 — the width the page may fill: the editor viewport's content
 * width (padding excluded, vertical scrollbar excluded via `clientWidth`).
 * `null` when the shell has no `.editor-viewport` (a host without the
 * default desk) or it has no width.
 */
function viewportContentWidth(): number | null {
    const viewport = document.querySelector<HTMLElement>('.editor-viewport');
    if (!viewport) return null;
    const cs = getComputedStyle(viewport);
    const avail =
        viewport.clientWidth -
        (parseFloat(cs.paddingLeft) || 0) -
        (parseFloat(cs.paddingRight) || 0);
    return avail > 0 ? avail : null;
}

/** Engine-wide Fit-width mode (one per engine, like the zoom). */
interface FitWidthState {
    fit: Accessor<boolean>;
    setFit: (on: boolean) => void;
}
const fitStates = new WeakMap<EngineHandle, FitWidthState>();

function fitStateFor(
    engine: EngineHandle,
    zoom: Accessor<number>,
    pageWidth100: Accessor<number | undefined>,
    setZoom: (z: number) => Promise<unknown>,
): FitWidthState {
    const existing = fitStates.get(engine);
    if (existing) return existing;
    const state = createRoot(() => {
        const [fit, setFit] = createSignal(false);
        /* What this mode has asked the engine for (issue #737): a zoom that
           lands anywhere else came from another control -> leave the mode. */
        const ledger = new FitRequestLedger();
        const refit = (): void => {
            const avail = viewportContentWidth();
            if (avail === null) return;
            /* The page's 100 % width is the ENGINE's (issue #737), never the
               card's width over the zoom: the two update in different tasks
               and disagree right after every zoom. */
            const z = fitZoomFor(avail, untrack(pageWidth100));
            if (z === null) return;
            const req = ledger.plan(z, untrack(zoom));
            if (req === null) return;
            setZoom(z)
                .catch(() => {
                    /* Worker trapped mid-dispatch - recovery re-syncs. */
                })
                .finally(() => ledger.settle(req));
        };
        createEffect(() => {
            if (!fit()) return;
            untrack(refit);
            const viewport = document.querySelector<HTMLElement>('.editor-viewport');
            if (!viewport || typeof ResizeObserver === 'undefined') return;
            const ro = new ResizeObserver(() => refit());
            ro.observe(viewport);
            onCleanup(() => ro.disconnect());
        });
        /* A different page width (another document, a section change, the
           first paginated paint after a Fit click that fell back to A4)
           re-fits too: the viewport did not change, so the observer
           would not. */
        createEffect(() => {
            pageWidth100();
            if (untrack(fit)) untrack(refit);
        });
        createEffect(() => {
            const z = zoom();
            if (untrack(fit) && !ledger.landed(z)) {
                /* Another control's zoom: leave the mode, and forget its
                   asks - a later Fit starts from the zoom it finds. */
                ledger.reset();
                setFit(false);
            }
        });
        return {
            fit,
            setFit: (on: boolean) => {
                ledger.reset();
                setFit(on);
            },
        };
    });
    fitStates.set(engine, state);
    return state;
}

/** What the controls of one engine have asked for (issue #1366). */
const asksOf = new WeakMap<EngineHandle, ZoomAsks>();

/** What every zoom control does. */
function createZoom() {
    const cmd = createEditorCommands();
    const state = createEditorState();
    const engine = useEngine();
    const scale = state.zoom;
    const fitMode = fitStateFor(engine, scale, state.pageWidthAt100, (z) => cmd.setZoom(z));
    const asks = asksOf.get(engine) ?? new ZoomAsks((z) => cmd.setZoom(z));
    asksOf.set(engine, asks);
    /** Any explicit zoom leaves the Fit-width mode. The reply's
     *  SELECTION_CHANGED.zoom updates `scale` for every control. */
    const apply = (next: number): Promise<void> => {
        fitMode.setFit(false);
        return asks.ask(next);
    };
    return {
        scale,
        fits: fitMode.fit,
        toggleFit: () => {
            asks.drop();
            fitMode.setFit(!fitMode.fit());
        },
        apply,
        /** "+" and "-": every click is a step. */
        by: (delta: number) => apply(asks.step(scale(), delta)),
    };
}

const percent = (scale: number): string => `${Math.round(scale * 100)}%`;

export const ZoomControls: Component = () => {
    const zoom = createZoom();
    const { scale } = zoom;
    let selectEl: HTMLSelectElement | undefined;

    const apply = async (next: number) => {
        await zoom.apply(next);
        /* A rejected / refused zoom must not leave the <select>
           showing the value the user picked but the engine refused. */
        if (selectEl) selectEl.value = scale().toString();
    };

    /* The options (incl. the off-preset one) must exist before the value
       is assigned, or the <select> silently falls back to its first
       option — so the value is pushed from an effect, after render. */
    createEffect(() => {
        const v = scale().toString();
        if (selectEl && selectEl.value !== v) selectEl.value = v;
    });

    return (
        <div class="nge-zoom" role="group" aria-label={t('Zoom')}>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Zoom out')}
                title={t('Zoom out')}
                onClick={() => void zoom.by(-0.1)}
            >
                <Icon name="minus" size={16} />
            </button>
            <select
                ref={selectEl}
                class="nge-select nge-zoom__select"
                aria-label={t('Zoom level')}
                title={t('Zoom level')}
                value={scale().toString()}
                {...choiceList((value) => void apply(parseFloat(value)))}
            >
                <For each={PRESETS}>
                    {(p) => <option value={p.toString()}>{percent(p)}</option>}
                </For>
                {/* Allow display of off-preset values without losing them. */}
                <Show when={!PRESETS.includes(scale() as (typeof PRESETS)[number])}>
                    <option value={scale().toString()}>{percent(scale())}</option>
                </Show>
            </select>
            <button
                class="nge-btn nge-btn--icon"
                type="button"
                aria-label={t('Zoom in')}
                title={t('Zoom in')}
                onClick={() => void zoom.by(0.1)}
            >
                <Icon name="plus" size={16} />
            </button>
            <button
                class="nge-btn nge-btn--icon nge-zoom__fit"
                type="button"
                aria-label={t('Fit page width')}
                aria-pressed={zoom.fits()}
                data-active={zoom.fits()}
                title={t('Fit page width to the window')}
                onClick={zoom.toggleFit}
            >
                <Icon name="fit-width" size={16} />
            </button>
        </div>
    );
};

/** View > Zoom: the same sizes, and the page as wide as the window. */
export const ZoomMenu: Component = () => {
    const zoom = createZoom();
    const menu = createMenu();
    const choose = (act: () => void) => {
        menu.close();
        act();
    };
    return (
        <div class="nge-menu-button">
            <button class="nge-btn" type="button" title={t('How large the page is')} {...menu.trigger}>
                <Icon name="zoom-in" />
                <span class="nge-btn__word">{t('Zoom')}</span>
                <Chevron />
            </button>
            <Show when={menu.open()}>
                <ul class="nge-menu" {...menu.list}>
                    <For each={PRESETS}>
                        {(p) => {
                            const on = () => !zoom.fits() && percent(zoom.scale()) === percent(p);
                            return (
                                <li role="none">
                                    <button
                                        role="menuitemradio"
                                        aria-checked={on()}
                                        class="nge-menu__item"
                                        type="button"
                                        onClick={() => choose(() => void zoom.apply(p))}
                                    >
                                        <Tick on={on()} />
                                        {percent(p)}
                                    </button>
                                </li>
                            );
                        }}
                    </For>
                    <li role="separator" class="nge-menu__separator" />
                    <li role="none">
                        <button
                            role="menuitemcheckbox"
                            aria-checked={zoom.fits()}
                            class="nge-menu__item"
                            type="button"
                            title={t('Keep the page as wide as the window')}
                            onClick={() => choose(zoom.toggleFit)}
                        >
                            <Tick on={zoom.fits()} />
                            {t('Page width')}
                        </button>
                    </li>
                </ul>
            </Show>
        </div>
    );
};

export const FullSizeButton: Component = () => {
    const zoom = createZoom();
    return (
        <button
            class="nge-btn"
            type="button"
            title={t('Zoom to 100%')}
            onClick={() => void zoom.apply(1)}
        >
            <Icon name="page-size" />
            <span class="nge-btn__word">100%</span>
        </button>
    );
};
