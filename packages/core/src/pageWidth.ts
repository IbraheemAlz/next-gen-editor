/**
 * Issue #737 — the page's width at 100 % zoom, derived from the ENGINE's
 * own page size instead of from whatever the DOM currently shows.
 *
 * A host that fits the page to the viewport (the Fit-width mode of
 * `@nge/ui`'s `ZoomControls`) needs "how wide is page 0 at 100 %?". It used
 * to measure the page card and divide by the zoom signal, but the card is
 * resized by the repaint's `PAINTED` and the zoom signal by the zoom's
 * `SELECTION_CHANGED` reply: two events that land in different tasks. A
 * measurement between them divides a card of one zoom by the zoom of
 * another, and a fit built on that latched 162 % instead of 128 %.
 *
 * The engine reports every page's width in device px on `PAINTED`
 * (`page_widths`), painted at `scale = min(base × zoom, max(MAX_PAINT_SCALE,
 * base))` device px per layout pt with `base = dpr × 96/72`. The width at
 * 100 % is that device width over the SAME paint's scale, so as long as the
 * zoom is the one the paint was made at the answer is one number whatever
 * the DOM is doing. Pure and DOM-free (unit-tested).
 */
import { deviceRatioFor } from './caretReveal';

/** Widths are quantised to a hundredth of a CSS px: the engine reports f32
 *  device px, and an unrounded value would differ in the last digits from
 *  paint to paint and look like a page-size change to a consumer that
 *  re-fits on one. */
const QUANTUM = 100;

/**
 * Page 0's width in CSS px at 100 % zoom — `595.3 pt × 96/72 = 793.73` for
 * A4 portrait — from its reported device-px width `deviceWidth`, the zoom
 * `zoom` and device-pixel ratio `dpr` the paint was made at. `undefined`
 * when the paint reported no width (a pre-#280 producer, a harness path)
 * or the inputs are not positive numbers.
 */
export function pageWidthAt100Css(
    deviceWidth: number | undefined,
    zoom: number,
    dpr: number,
): number | undefined {
    if (deviceWidth === undefined || !(deviceWidth > 0) || !(zoom > 0)) return undefined;
    /* `deviceRatioFor` is device px per CSS px at this zoom, after the
       paint-scale cap: card CSS width = device width ÷ ratio = A4 × zoom. */
    const ratio = deviceRatioFor(zoom, dpr);
    const css = deviceWidth / (ratio * zoom);
    return Math.round(css * QUANTUM) / QUANTUM;
}
