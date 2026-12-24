/* Phase 4 §8 — caret overlay.
 *
 * A blinking DOM <div> tracking the engine's caret rect. DOM-rendered, not
 * canvas-drawn, so CSS owns the blink animation and Solid repositions it via
 * the engine-store signal.
 *
 * Phase 6c — multi-canvas DOM: each `.editor-page` mounts its OWN caret
 * overlay. The overlay shows only when the caret's engine-Y falls within
 * THIS page's range; otherwise it renders nothing. CSS y from store is
 * already `engine_y_device / dpr`; the page top comes from the store's
 * engine-reported geometry (issue #26), uniform-A4 fallback pre-paint.
 *
 * Issue #557 (clean-room memo §11) — the rect is the ENGINE's: as tall as
 * the caret run's font (ascent + descent; an empty paragraph's mark), hung
 * off the line's baseline, never the line box. This overlay only converts
 * it to page-local CSS px. It is drawn in the text colour at the caret
 * (`attrs_at_caret.color`), and every caret update — an arrow press,
 * typing, a click — restarts the blink in its visible phase, so a moving
 * caret never vanishes mid-move.
 *
 * Issue #559 (memo §11) — the rect it draws is `store.overlayCaret`: the
 * newest engine caret applied ONCE per animation frame (`caret-frame.ts`),
 * except the reply to a vertical move (Up / Down / PageUp / PageDown),
 * which is applied at once, so a key repeat is one style write per frame
 * and a jump of lines never lags. */
import { Show, createEffect, on } from 'solid-js';
import type { EngineStore } from '../state/engine-store';
import { caretColorCss, restartBlink } from './caret-style';

export function CaretOverlay(props: { store: EngineStore; pageIdx?: number }) {
    const idx = () => props.pageIdx ?? 0;
    const pageTop = () => props.store.pageTopCss(idx());
    const visibleCaret = () => {
        /* Issue #554 — object selection REPLACES the caret: while a picture
           shows its resize handles there is no insertion point to draw (the
           engine's caret is where the next key will land only AFTER the
           selection is left; `input/image-keys.ts`). */
        if (props.store.selectedImage()) return null;
        /* Issue #506 — a key just left the object selection: the engine's
           caret is still the stale one until the reply to the command that
           places it lands, so it is not drawn meanwhile. */
        if (props.store.caretHeld()) return null;
        const c = props.store.overlayCaret();
        if (!c) return null;
        const top = pageTop();
        const bottom = top + props.store.pageHeightCss(idx());
        if (c.y + c.h < top || c.y > bottom) return null;
        return { x: c.x, y: c.y - top, w: c.w, h: c.h };
    };
    /* As in Word and in Google Docs, no caret blinks inside what is selected.
       It keeps its place (the moving end of the selection, which the reveal
       follows), and a selection that shows nothing, such as the end of an
       empty paragraph, keeps it as the only sign of where one is. */
    const inSelection = () => props.store.selection().rects.length > 0;
    const color = () => caretColorCss(props.store.attrsAtCaret()?.color);
    return (
        <Show when={visibleCaret()}>
            {(caret) => {
                let el: HTMLDivElement | undefined;
                /* Every applied update carries a fresh caret object, so this
                   fires once per APPLIED update (issue #559: the store's
                   frame scheduler coalesces a burst of engine replies into
                   one) - even one that leaves the caret where it was: an
                   arrow press at the end of the document still restarts the
                   blink. */
                createEffect(on(props.store.overlayCaret, () => restartBlink(el), { defer: true }));
                return (
                    <div
                        ref={el}
                        class="caret"
                        classList={{ 'caret--selecting': inSelection() }}
                        style={{
                            left: `${caret().x}px`,
                            top: `${caret().y}px`,
                            width: `${caret().w}px`,
                            height: `${caret().h}px`,
                            '--caret-color': color(),
                        }}
                    />
                );
            }}
        </Show>
    );
}
